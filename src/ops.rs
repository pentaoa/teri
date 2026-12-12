//! Things you can do with a session: read, export, compress into a handoff pack,
//! copy / move to another project, delete, and the commands that resume them.
use crate::model::*;
use crate::parse::{self, FULL};
use crate::util::*;
use regex::Regex;
use serde_json::Value;
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct Msg {
    pub role: String,
    pub kind: String,
    pub text: String,
    pub ts: Option<i64>,
}

impl Msg {
    pub fn is_user(&self) -> bool {
        self.kind == "message" && self.role == "user"
    }
}

fn collect(c: Client, r: Box<dyn BufRead>, tools: bool, lim: parse::Limits) -> Vec<Msg> {
    let mut out = vec![];
    for l in r.split(b'\n').map_while(Result::ok) {
        if l.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&l) else {
            continue;
        };
        let p = parse::parse(c.key(), &v, lim);
        let keep = match p.kind.as_str() {
            "message" | "summary" => true,
            "tool_call" | "tool_result" | "reasoning" => tools,
            _ => false,
        };
        if keep && !p.text.trim().is_empty() {
            out.push(Msg {
                role: p.role,
                kind: p.kind,
                text: p.text,
                ts: p.ts,
            });
        }
    }
    out
}

pub fn messages(s: &Session, tools: bool) -> R<Vec<Msg>> {
    Ok(collect(s.client, s.reader()?, tools, FULL))
}

/// The last few messages, read from the tail of the file only.
pub fn tail(s: &Session, n: usize) -> R<Vec<Msg>> {
    let lim = parse::Limits {
        msg: 6_000,
        tool: 300,
        args: 200,
    };
    let mut bytes = 256 * 1024;
    loop {
        let m = collect(s.client, s.tail_reader(bytes)?, false, lim);
        let whole = s.path.is_none() || bytes >= s.size;
        if m.len() >= n || whole {
            let k = m.len().saturating_sub(n);
            return Ok(m[k..].to_vec());
        }
        bytes *= 4;
    }
}

pub fn role_label(c: Client, m: &Msg) -> &'static str {
    match (m.kind.as_str(), m.role.as_str()) {
        ("tool_call", _) => "工具调用",
        ("tool_result", _) => "工具输出",
        ("reasoning", _) => "思考",
        ("summary", _) => "摘要",
        (_, "user") => "你",
        _ => c.label(),
    }
}

/// Codex wraps shell commands in JS (`tools.exec_command({cmd:"…"})`); show just the commands.
pub fn tool_summary(text: &str) -> String {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"(?s)(?:\bcmd|"cmd")\s*:\s*(?:"((?:[^"\\]|\\.)*)"|`([^`]*)`)"#).expect("cmd regex")
    });
    if !text.contains("cmd") {
        return text.to_string();
    }
    let cmds: Vec<String> = re
        .captures_iter(text)
        .filter_map(|c| c.get(1).or(c.get(2)))
        .map(|m| {
            m.as_str()
                .replace("\\n", "\n")
                .replace("\\\"", "\"")
                .replace("\\\\", "\\")
        })
        .collect();
    if cmds.is_empty() {
        return text.to_string();
    }
    let name = if text.starts_with('[') {
        text.split(']').next().map(|s| format!("{s}] ")).unwrap_or_default()
    } else {
        String::new()
    };
    format!("{name}$ {}", cmds.join("\n$ "))
}

// ---------------------------------------------------------------- git

pub fn git_summary(dir: &str) -> Option<String> {
    let run = |args: &[&str]| -> Option<String> {
        let o = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"])?;
    let head = run(&["log", "-1", "--format=%h %s"]).unwrap_or_default();
    let dirty = run(&["status", "--porcelain"]).map(|s| s.lines().count()).unwrap_or(0);
    Some(format!(
        "分支 `{branch}`，最新提交 `{head}`，{dirty} 个文件有未提交改动"
    ))
}

// ---------------------------------------------------------------- markdown / pack

fn fence(t: &str) -> String {
    let mut f = "```".to_string();
    while t.contains(&f) {
        f.push('`');
    }
    format!("{f}\n{t}\n{f}")
}

pub fn markdown(s: &Session, tools: bool) -> R<String> {
    let msgs = messages(s, tools)?;
    let mut o = String::new();
    o.push_str(&format!("# {}\n\n", s.title()));
    o.push_str(&format!(
        "- 客户端：{}\n- 会话 ID：`{}`\n- 目录：`{}`\n- 时间：{} → {}\n- 消息：{} 条\n\n---\n\n",
        s.client.label(),
        s.meta.id,
        s.meta.cwd,
        local(s.meta.first_ts),
        local(s.meta.last_ts),
        s.meta.msgs
    ));
    for m in &msgs {
        let ts = m.ts.map(local).unwrap_or_default();
        match m.kind.as_str() {
            "tool_call" => o.push_str(&format!(
                "**⚙ {}** · {ts}\n\n{}\n\n",
                role_label(s.client, m),
                fence(&m.text)
            )),
            "tool_result" => o.push_str(&format!(
                "<details><summary>工具输出 · {ts}</summary>\n\n{}\n\n</details>\n\n",
                fence(&m.text)
            )),
            "reasoning" => o.push_str(&format!("> *思考* · {ts}\n>\n> {}\n\n", m.text.replace('\n', "\n> "))),
            _ => o.push_str(&format!(
                "### {} · {ts}\n\n{}\n\n",
                role_label(s.client, m),
                m.text.trim()
            )),
        }
    }
    Ok(o)
}

pub const PACK_BUDGET: usize = 100_000;

/// A compressed context: header, the opening request(s), then as many of the most
/// recent turns as fit in `budget` bytes. Tool output is dropped; tool calls become
/// one-liners. Secrets are redacted.
pub fn pack(s: &Session, project: &str, budget: usize) -> R<(String, usize)> {
    let msgs = messages(s, true)?;
    let entries: Vec<(bool, String)> = msgs
        .iter()
        .filter(|m| m.kind != "tool_result" && m.kind != "reasoning")
        .map(|m| {
            let ts = m.ts.map(local).unwrap_or_default();
            if m.kind == "tool_call" {
                (false, format!("- ⚙ {}\n", one_line(&tool_summary(&m.text), 200)))
            } else {
                let lim = if m.is_user() { 4000 } else { 3000 };
                (
                    m.is_user(),
                    format!(
                        "\n### {} · {ts}\n\n{}\n",
                        role_label(s.client, m),
                        trunc(m.text.trim(), lim)
                    ),
                )
            }
        })
        .collect();
    let mut head = String::new();
    head.push_str(&format!(
        "# 上下文交接 · {}\n\n",
        Path::new(project)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    head.push_str(&format!(
        "- 来源：{} 会话 `{}`（{}）\n",
        s.client.label(),
        s.meta.id,
        s.title()
    ));
    head.push_str(&format!(
        "- 时间：{} → {}，共 {} 条消息、{} 次工具调用\n",
        local(s.meta.first_ts),
        local(s.meta.last_ts),
        s.meta.msgs,
        s.meta.tools
    ));
    head.push_str(&format!("- 项目目录：`{project}`\n"));
    if let Some(g) = git_summary(project) {
        head.push_str(&format!("- Git：{g}\n"));
    }
    let src = s
        .path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| archive_file(s.client, &s.meta.id).display().to_string());
    if s.client == Client::OpenCode && s.path.is_some() {
        head.push_str(&format!(
            "- 原始会话：可用 `opencode session export {}` 查看（需要细节时）\n",
            s.meta.id
        ));
    } else {
        head.push_str(&format!("- 原始会话：`{src}`（需要细节时可以直接读取）\n"));
    }

    // always keep the first two user requests (the goal), then fill from the end
    let mut keep = vec![false; entries.len()];
    let mut used = head.len() + 400;
    let mut firsts = 0;
    for (i, (u, t)) in entries.iter().enumerate() {
        if *u && firsts < 2 && used + t.len() < budget / 3 {
            keep[i] = true;
            used += t.len();
            firsts += 1;
        }
        if firsts >= 2 {
            break;
        }
    }
    for i in (0..entries.len()).rev() {
        if keep[i] {
            continue;
        }
        if used + entries[i].1.len() > budget {
            break;
        }
        keep[i] = true;
        used += entries[i].1.len();
    }
    let dropped = keep.iter().filter(|k| !**k).count();
    let mut body = String::new();
    let mut gap = 0usize;
    for (i, (_, t)) in entries.iter().enumerate() {
        if keep[i] {
            if gap > 0 {
                body.push_str(&format!("\n> …… 省略 {gap} 条较早的记录 ……\n"));
                gap = 0;
            }
            body.push_str(t);
        } else {
            gap += 1;
        }
    }
    if gap > 0 {
        body.push_str(&format!("\n> …… 省略 {gap} 条记录 ……\n"));
    }
    head.push_str(&format!(
        "- 说明：以下对话已压缩（去掉工具输出，工具调用只保留一行{}）。\n\n## 对话\n",
        if dropped > 0 {
            format!("，省略中间 {dropped} 条")
        } else {
            String::new()
        }
    ));
    let (text, n) = redact(&(head + &body));
    Ok((text, n))
}

pub fn packs_dir() -> PathBuf {
    data_dir().join("packs")
}

pub fn write_pack(s: &Session, project: &str) -> R<(PathBuf, String, usize)> {
    let (text, n) = pack(s, project, PACK_BUDGET)?;
    let p = packs_dir().join(format!(
        "{}-{}-{}.md",
        compact_stamp(now_ms()),
        s.client.key(),
        s.short_id()
    ));
    mkdir_private(&packs_dir()).ctx("create packs dir")?;
    atomic_write(&p, text.as_bytes()).ctx("write pack")?;
    Ok((p, text, n))
}

/// First prompt for a new session seeded with a pack. Small packs go inline (no file
/// read needed); large ones are referenced by path.
pub fn seed_prompt(from: Client, to: Client, pack_path: &Path, text: &str) -> String {
    let intro = if from == to {
        format!("这是一段较长 {} 会话压缩后的上下文（teri 生成）。", from.label())
    } else {
        format!("这是从 {} 会话转过来的上下文（teri 生成）。", from.label())
    };
    let ask = "请先读完，用几句话复述目标、当前进度和下一步，然后等我确认再动手。";
    if text.len() <= 96_000 {
        format!(
            "{intro}{ask}\n\n<context file=\"{}\">\n{text}\n</context>",
            pack_path.display()
        )
    } else {
        format!("{intro}完整内容在 {}。{ask}", pack_path.display())
    }
}

// ---------------------------------------------------------------- export

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportKind {
    Chat,
    Full,
    Raw,
    Pack,
}

impl ExportKind {
    /// Label shown in the export menu for a session of `c`.
    pub fn label_for(self, c: Client) -> &'static str {
        if self == ExportKind::Raw && c == Client::OpenCode {
            "原始 JSON（可用 opencode session import 导入）"
        } else {
            self.label()
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ExportKind::Chat => "Markdown · 只含对话",
            ExportKind::Full => "Markdown · 含工具调用和输出",
            ExportKind::Raw => "原始 JSONL（可原生恢复）",
            ExportKind::Pack => "压缩交接包（给另一个模型读）",
        }
    }
}

pub fn exports_dir(project: &str) -> PathBuf {
    let name = Path::new(project)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "root".into());
    std::env::var_os("TERI_EXPORT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join("teri-exports"))
        .join(name)
}

/// Write an export; secrets are always redacted. Returns (path, redactions).
pub fn export(s: &Session, kind: ExportKind, project: &str) -> R<(PathBuf, usize)> {
    let dir = exports_dir(project);
    fs::create_dir_all(&dir).ctx(format!("create {}", dir.display()))?;
    let date = &local(s.meta.last_ts.max(s.meta.first_ts))[..10];
    let base = format!("{date}-{}-{}", s.client.key(), s.short_id());
    let (name, data, n) = match kind {
        ExportKind::Chat | ExportKind::Full => {
            let (t, n) = redact(&markdown(s, kind == ExportKind::Full)?);
            (
                format!("{base}{}.md", if kind == ExportKind::Full { "-full" } else { "" }),
                t.into_bytes(),
                n,
            )
        }
        ExportKind::Pack => {
            let (t, n) = pack(s, project, PACK_BUDGET)?;
            (format!("{base}-pack.md"), t.into_bytes(), n)
        }
        ExportKind::Raw if s.client == Client::OpenCode => {
            let v = crate::opencode::to_import(&read_all(s)?)?;
            let (t, n) = redact(&serde_json::to_string_pretty(&v).ctx("encode")?);
            (format!("{base}.json"), t.into_bytes(), n)
        }
        ExportKind::Raw => {
            let raw = read_all(s)?;
            let mut out = Vec::with_capacity(raw.len());
            let mut n = 0;
            for l in raw.split(|b| *b == b'\n') {
                if l.is_empty() {
                    continue;
                }
                let line = String::from_utf8_lossy(l);
                let (r, k) = redact(&line);
                n += k;
                out.extend_from_slice(r.as_bytes());
                out.push(b'\n');
            }
            (format!("{base}.jsonl"), out, n)
        }
    };
    let p = dir.join(name);
    atomic_write(&p, &data).ctx(format!("write {}", p.display()))?;
    Ok((p, n))
}

// ---------------------------------------------------------------- copy / move

fn rewrite_path_re(old: &str) -> Regex {
    // the old path, not followed by more path characters (so /a/p does not hit /a/p2)
    Regex::new(&format!(r"{}([/\x22\\\s:,]|$)", regex::escape(old))).expect("path regex")
}

/// Copy a session into another project so it can be resumed from there. Paths under
/// the old project are rewritten and the copy gets a fresh session id, so the original
/// stays intact and resumable. Returns (new id, new file).
pub fn copy_to(s: &Session, from_root: &str, to_root: &str) -> R<(String, PathBuf)> {
    let raw = read_all(s)?;
    let text = String::from_utf8(raw).map_err(|_| "会话文件不是合法的 UTF-8")?;
    let new_id = match s.client {
        Client::Claude => uuid_v4(),
        Client::Codex => uuid_v7(),
        Client::OpenCode => return Err("OpenCode 会话暂不支持复制或移动".into()),
    };
    let old_cwd = if s.meta.cwd.is_empty() {
        from_root.to_string()
    } else {
        s.meta.cwd.clone()
    };
    let new_cwd = if within(&old_cwd, from_root) {
        format!("{to_root}{}", &old_cwd[from_root.len()..])
    } else {
        to_root.to_string()
    };
    let re = rewrite_path_re(from_root);
    let mut out = String::with_capacity(text.len() + 1024);
    for l in text.split_inclusive('\n') {
        let l2 = re.replace_all(l, format!("{}${{1}}", to_root.replace('$', "$$")).as_str());
        out.push_str(&l2.replace(&s.meta.id, &new_id));
    }
    let dst = match s.client {
        Client::Claude => claude_dir_for(&new_cwd).join(format!("{new_id}.jsonl")),
        Client::OpenCode => unreachable!("rejected above"),
        Client::Codex => {
            let (y, m, d, h, mi, se) = local_parts(now_ms());
            codex_home()
                .join("sessions")
                .join(format!("{y:04}"))
                .join(format!("{m:02}"))
                .join(format!("{d:02}"))
                .join(format!(
                    "rollout-{y:04}-{m:02}-{d:02}T{h:02}-{mi:02}-{se:02}-{new_id}.jsonl"
                ))
        }
    };
    if dst.exists() {
        return Err(format!("{} 已存在", dst.display()));
    }
    atomic_write(&dst, out.as_bytes()).ctx(format!("写入 {}", dst.display()))?;
    Ok((new_id, dst))
}

/// Archive (so nothing is lost), then remove the native file.
pub fn delete(s: &Session) -> R<()> {
    let Some(p) = &s.path else {
        return Err("这个会话只剩归档了".into());
    };
    if s.client == Client::OpenCode {
        let mut cur = s.clone();
        cur.arch = Arch::Stale;
        archive(&cur)?;
        let idx = archive_index();
        let a = idx.get(&(s.client, s.meta.id.clone())).ok_or("归档后没找到归档记录")?;
        if a.mtime != s.mtime {
            return Err("会话还在更新，先不删".into());
        }
        return crate::opencode::delete(&s.meta.id);
    }
    // always re-archive so the archive holds exactly the bytes being deleted
    let mut cur = s.clone();
    cur.arch = Arch::Stale;
    archive(&cur)?;
    let idx = archive_index();
    let a = idx.get(&(s.client, s.meta.id.clone())).ok_or("归档后没找到归档记录")?;
    let md = fs::metadata(p).ctx("stat")?;
    if a.size != md.len() {
        return Err("会话还在写入，归档和原文件不一致，先不删".into());
    }
    fs::remove_file(p).ctx(format!("删除 {}", p.display()))?;
    Ok(())
}

// ---------------------------------------------------------------- commands

pub fn resume_cmd(s: &Session, fallback_dir: &str) -> Command {
    let dir = if !s.meta.cwd.is_empty() && Path::new(&s.meta.cwd).is_dir() {
        s.meta.cwd.clone()
    } else {
        fallback_dir.to_string()
    };
    let mut c = Command::new(s.client.bin());
    match s.client {
        Client::Claude => {
            c.arg("--resume").arg(&s.meta.id);
        }
        Client::Codex => {
            c.arg("resume").arg(&s.meta.id);
        }
        Client::OpenCode => {
            c.arg("--session").arg(&s.meta.id);
        }
    }
    c.current_dir(dir);
    c
}

pub fn new_cmd(client: Client, dir: &str, prompt: Option<&str>) -> Command {
    let mut c = Command::new(client.bin());
    if let Some(p) = prompt {
        if client == Client::OpenCode {
            c.arg("--prompt");
        }
        c.arg(p);
    }
    c.current_dir(dir);
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_rewrite_respects_boundaries() {
        let re = rewrite_path_re("/home/u/p");
        let s = r#"{"cwd":"/home/u/p","f":"/home/u/p/a.py","g":"/home/u/p2/x","h":"cd /home/u/p && ls"}"#;
        let r = re.replace_all(s, "/new/q${1}");
        assert_eq!(
            r,
            r#"{"cwd":"/new/q","f":"/new/q/a.py","g":"/home/u/p2/x","h":"cd /new/q && ls"}"#
        );
    }
    #[test]
    fn codex_tool_summary() {
        let t = r#"[exec] await Promise.allSettled([tools.exec_command({cmd:"git status --short && echo \"hi\""}), tools.exec_command({cmd:`ls -la`})])"#;
        assert_eq!(tool_summary(t), "[exec] $ git status --short && echo \"hi\"\n$ ls -la");
        assert_eq!(
            tool_summary("[Bash] {\"command\":\"ls\"}"),
            "[Bash] {\"command\":\"ls\"}"
        );
    }
    #[test]
    fn fences_escape() {
        assert!(fence("a ``` b").starts_with("````\n"));
    }
}
