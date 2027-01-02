//! Things you can do with a session: read, export, compress into a handoff pack,
//! copy / move to another project, delete, and the commands that resume them.
use crate::model::*;
use crate::parse::{self, FULL};
use crate::util::*;
use regex::Regex;
use serde_json::Value;
use std::fs;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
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
    pub fn is_handoff(&self) -> bool {
        self.is_user() && self.text.starts_with(crate::codex_handoff::HISTORY_PREFIX)
    }

    pub fn is_user(&self) -> bool {
        self.kind == "message" && self.role == "user"
    }
}

fn message(c: Client, line: &[u8], tools: bool, lim: parse::Limits) -> Option<Msg> {
    let v = serde_json::from_slice::<Value>(line).ok()?;
    from_parsed(parse::parse(c.key(), &v, lim), tools)
}

fn from_parsed(p: parse::Parsed, tools: bool) -> Option<Msg> {
    let keep = match p.kind.as_str() {
        "message" | "summary" | "compaction" | "compact_mark" => true,
        "tool_call" | "tool_result" | "reasoning" => tools,
        _ => false,
    };
    (keep && !p.text.trim().is_empty()).then_some(Msg {
        role: p.role,
        kind: p.kind,
        text: p.text,
        ts: p.ts,
    })
}

fn collect(c: Client, r: Box<dyn BufRead>, tools: bool, lim: parse::Limits) -> Vec<Msg> {
    let lines = r.split(b'\n').map_while(Result::ok);
    if c == Client::Antigravity {
        // One planner step may contain both a response and several tool calls.
        return lines
            .filter_map(|line| serde_json::from_slice::<Value>(&line).ok())
            .flat_map(|v| crate::antigravity::events(&v))
            .filter_map(|ev| from_parsed(parse::opencode(&ev, lim), tools))
            .collect();
    }
    lines.filter_map(|l| message(c, &l, tools, lim)).collect()
}

pub fn messages(s: &Session, tools: bool) -> R<Vec<Msg>> {
    Ok(collect(s.client, s.reader()?, tools, FULL))
}

/// A full-text search hit: `msg` indexes `messages(s, true)`.
#[derive(Clone, Debug)]
pub struct Hit {
    pub sess: usize,
    pub key: String,
    pub client: Client,
    pub title: String,
    pub msg: usize,
    pub role: String,
    pub kind: String,
    pub ts: Option<i64>,
    pub snippet: String,
}

fn snippet(text: &str, at: usize, qlen: usize) -> String {
    let start = text[..at].char_indices().rev().nth(50).map(|(i, _)| i).unwrap_or(0);
    let end = text[at + qlen..]
        .char_indices()
        .nth(70)
        .map(|(i, _)| at + qlen + i)
        .unwrap_or(text.len());
    let mut s = one_line(&text[start..end], 400);
    if start > 0 {
        s.insert(0, '…');
    }
    if end < text.len() {
        s.push('…');
    }
    s
}

/// Search the text of every message (tool calls and outputs included) in `which` sessions.
/// Case-insensitive; a quick byte scan skips sessions that cannot match.
pub fn search(all: &[Session], which: &[usize], q: &str, limit: usize) -> Vec<Hit> {
    let q = q.trim();
    if q.is_empty() {
        return vec![];
    }
    let Ok(pre) = regex::bytes::RegexBuilder::new(&regex::escape(q))
        .case_insensitive(true)
        .build()
    else {
        return vec![];
    };
    let Ok(re) = regex::RegexBuilder::new(&regex::escape(q))
        .case_insensitive(true)
        .build()
    else {
        return vec![];
    };
    let n = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .min(8);
    let chunks: Vec<Vec<usize>> = (0..n)
        .map(|k| which.iter().copied().skip(k).step_by(n).collect())
        .collect();
    let mut hits: Vec<Hit> = std::thread::scope(|sc| {
        let hs: Vec<_> = chunks
            .into_iter()
            .map(|ch| {
                let (pre, re) = (&pre, &re);
                sc.spawn(move || {
                    let mut out = vec![];
                    for i in ch {
                        let s = &all[i];
                        let Ok(raw) = read_all(s) else { continue };
                        if !pre.is_match(&raw) {
                            continue;
                        }
                        let msgs = collect(s.client, Box::new(std::io::Cursor::new(raw)), true, FULL);
                        for (mi, m) in msgs.iter().enumerate() {
                            if let Some(mt) = re.find(&m.text) {
                                out.push(Hit {
                                    sess: i,
                                    key: s.key(),
                                    client: s.client,
                                    title: s.title(),
                                    msg: mi,
                                    role: m.role.clone(),
                                    kind: m.kind.clone(),
                                    ts: m.ts,
                                    snippet: snippet(&m.text, mt.start(), mt.len()),
                                });
                            }
                        }
                    }
                    out
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    // prompts and replies before tool noise, newest first
    hits.sort_by_key(|h| (h.kind != "message", std::cmp::Reverse(h.ts.unwrap_or(0))));
    hits.truncate(limit);
    hits
}

pub(crate) const PREVIEW: parse::Limits = parse::Limits {
    msg: 6_000,
    tool: 300,
    args: 200,
};

/// Scan plain logs backwards. A line can span any number of blocks, including
/// a split UTF-8 character. Only the unfinished line is carried between reads.
fn reverse_tail(mut file: impl Read + Seek, c: Client, n: usize, cancelled: &impl Fn() -> bool) -> R<Vec<Msg>> {
    let mut end = file.seek(SeekFrom::End(0)).ctx("seek")?;
    let mut block = vec![0; 64 * 1024];
    let mut partial = Vec::new();
    let mut out = Vec::new();
    while end > 0 && out.len() < n && !cancelled() {
        let len = end.min(block.len() as u64) as usize;
        end -= len as u64;
        file.seek(SeekFrom::Start(end)).ctx("seek")?;
        file.read_exact(&mut block[..len]).ctx("read")?;
        let mut lines = block[..len].rsplit(|&b| b == b'\n').peekable();
        while let Some(line) = lines.next() {
            if end > 0 && lines.peek().is_none() {
                partial.extend(line.iter().rev().copied());
                break;
            }
            let line = if partial.is_empty() {
                line
            } else {
                partial.extend(line.iter().rev().copied());
                partial.reverse();
                &partial
            };
            if let Some(m) = message(c, line, false, PREVIEW) {
                out.push(m);
                if out.len() == n {
                    break;
                }
            }
            partial.clear();
        }
    }
    out.reverse();
    Ok(out)
}

pub fn tail(s: &Session, n: usize, cancelled: impl Fn() -> bool) -> R<Vec<Msg>> {
    if !s.has_transcript() {
        return Err("Antigravity 仅有索引，请在原客户端继续".into());
    }
    if s.client == Client::Gemini {
        return crate::gemini::tail(s.path.as_deref().ok_or("找不到 Gemini 会话文件")?, n, cancelled);
    }
    if s.client != Client::OpenCode {
        if let Some(p) = s.path.as_ref().filter(|p| !is_zst_path(p)) {
            if let Ok(f) = fs::File::open(p) {
                return reverse_tail(f, s.client, n, &cancelled);
            }
        }
    }
    // Archives, zstd and database exports are sequential. Read at most once.
    let mut r = s.reader()?;
    let mut out = std::collections::VecDeque::new();
    let mut line = Vec::new();
    while !cancelled() {
        line.clear();
        if r.read_until(b'\n', &mut line).ctx("read")? == 0 {
            break;
        }
        if let Some(m) = message(s.client, &line, false, PREVIEW) {
            out.push_back(m);
            if out.len() > n {
                out.pop_front();
            }
        }
    }
    Ok(out.into())
}

pub fn role_label(c: Client, m: &Msg) -> &'static str {
    if m.is_handoff() {
        return "历史交接资料";
    }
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
/// Also summarize encrypted subagent launches (`[spawn_agent] {"task_name":"…","message":"gAAAAAB…"}`).
pub fn tool_summary(text: &str) -> String {
    if text.contains("gAAAAAB") && text.contains("task_name") {
        static TASK_RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let re = TASK_RE.get_or_init(|| Regex::new(r#""task_name"\s*:\s*"((?:[^"\\]|\\.)*)""#).expect("task regex"));
        if let Some(t) = re.captures(text).and_then(|c| c.get(1)) {
            let name = if text.starts_with('[') {
                text.split(']').next().map(|s| format!("{s}] ")).unwrap_or_default()
            } else {
                String::new()
            };
            return format!("{name}{}", t.as_str());
        }
    }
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

// ---------------------------------------------------------------- markdown / pack

pub fn fence(t: &str) -> String {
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
                "**⚙ {}**（{ts}）\n\n{}\n\n",
                role_label(s.client, m),
                fence(&m.text)
            )),
            "tool_result" => o.push_str(&format!(
                "<details><summary>工具输出（{ts}）</summary>\n\n{}\n\n</details>\n\n",
                fence(&m.text)
            )),
            "reasoning" => o.push_str(&format!("> *思考*（{ts}）\n>\n> {}\n\n", m.text.replace('\n', "\n> "))),
            _ => o.push_str(&format!(
                "### {}（{ts}）\n\n{}\n\n",
                role_label(s.client, m),
                m.text.trim()
            )),
        }
    }
    Ok(o)
}

/// A display fallback may be a private first prompt or a compacted summary.
/// Never promote it to a persistent title (even over stdio, on a round trip).
pub fn handoff_title(s: &Session) -> String {
    if !s.meta.named {
        return String::new();
    }
    let (clean, _) = redact(&s.meta.title);
    let clean: String = clean.chars().filter(|c| !c.is_control() || c.is_whitespace()).collect();
    one_line(&clean, 120)
}

/// The pack body never goes in argv. Only resume a thread for which the
/// server returned an explicit ID, never whichever session was last active.
pub fn handoff_cmd(from: Client, to: Client, dir: &str, pack_path: &Path, title: &str) -> Command {
    let bin = to.bin();
    let mut c = Command::new(&bin);
    c.current_dir(dir);
    let ask = "请根据历史资料复述目标、关键约束、进度和下一步，标明缺失或不确定之处，等我确认再动手。";
    let source = from.label();
    if to == Client::Codex {
        if let Some(thread) = crate::codex_handoff::seed(&bin, dir, title, pack_path) {
            c.arg("resume").arg(thread.id);
            if !thread.named && !title.is_empty() {
                eprintln!("teri › Codex 未能沿用原题，可用 /rename 改名");
            }
            if thread.injected {
                c.arg(format!("继续上面 {source} 会话中的任务。{ask}"));
                return c;
            }
        }
        eprintln!("teri › Codex 未能直接载入上下文，改用交接文件");
    }
    let prompt = if to == Client::Claude {
        if !title.is_empty() {
            if title.starts_with('-') {
                c.arg(format!("--name={title}"));
            } else {
                c.arg("--name").arg(title);
            }
        }
        c.arg("--append-system-prompt-file").arg(pack_path);
        format!(
            "继续 {source} 会话中的任务。系统提示末尾附有历史资料（{}），仅供参考。{ask}",
            pack_path.display()
        )
    } else {
        if to == Client::OpenCode {
            c.arg("--prompt");
        } else if to.read_only() {
            // Only add the newly created directory containing this one pack.
            if pack_path.file_name().is_some_and(|n| n == "handoff.md") {
                if let Some(parent) = pack_path.parent() {
                    c.arg(if to == Client::Gemini {
                        "--include-directories"
                    } else {
                        "--add-dir"
                    })
                    .arg(parent);
                }
            }
            c.arg("--prompt-interactive");
        }
        format!(
            "继续 {source} 会话中的任务。请完整读取交接文件 {}，若无法读取请告知我。{ask}",
            pack_path.display()
        )
    };
    c.arg(prompt);
    c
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
            ExportKind::Chat => "Markdown（只含对话）",
            ExportKind::Full => "Markdown（含工具调用和输出）",
            ExportKind::Raw => "原始 JSONL（可原生恢复）",
            ExportKind::Pack => "交接包（给另一个模型读）",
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
            let p = crate::pack::build(s, project, None)?;
            (format!("{base}-pack.md"), p.text.into_bytes(), p.redactions)
        }
        ExportKind::Raw if s.client.read_only() => return Err("该客户端只支持导出 Markdown 或交接包".into()),
        ExportKind::Raw if s.client == Client::OpenCode => {
            let v = crate::opencode::to_import(&read_all(s)?)?;
            let (t, n) = redact(&serde_json::to_string_pretty(&v).ctx("encode")?);
            (format!("{base}.json"), t.into_bytes(), n)
        }
        ExportKind::Raw => {
            let out_name = format!("{base}.jsonl");
            let p = dir.join(out_name);
            let mut r = s.reader()?;
            let mut n = 0usize;
            atomic_write_stream(&p, |w| {
                let mut buf = Vec::with_capacity(1 << 16);
                loop {
                    buf.clear();
                    let read = r.read_until(b'\n', &mut buf)?;
                    if read == 0 {
                        break;
                    }
                    while matches!(buf.last(), Some(b'\n' | b'\r')) {
                        buf.pop();
                    }
                    if buf.is_empty() {
                        continue;
                    }
                    let line = String::from_utf8_lossy(&buf);
                    let (redacted, k) = redact(&line);
                    n += k;
                    w.write_all(redacted.as_bytes())?;
                    w.write_all(b"\n")?;
                }
                Ok(())
            })
            .ctx(format!("write {}", p.display()))?;
            return Ok((p, n));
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
    if s.client.read_only() {
        return Err(format!("{} 的原生记录为只读", s.client.label()));
    }
    let new_id = match s.client {
        Client::Claude => uuid_v4(),
        Client::Codex => uuid_v7(),
        _ => return Err(format!("{} 会话暂不支持复制或移动", s.client.label())),
    };
    let old_cwd = if s.meta.cwd.is_empty() {
        from_root.to_string()
    } else {
        clean_path_str(&s.meta.cwd)
    };
    let new_cwd = if let Some(rest) = rel_within(&old_cwd, from_root) {
        format!("{to_root}{rest}")
    } else {
        to_root.to_string()
    };
    let dst = native_dst(s.client, &new_id, &new_cwd)?;
    if dst.exists() {
        return Err(format!("{} 已存在", dst.display()));
    }
    let re = rewrite_path_re(from_root);
    let rep = format!("{}${{1}}", to_root.replace('$', "$$"));
    let esc_old = from_root
        .contains('\\')
        .then(|| rewrite_path_re(&from_root.replace('\\', r"\\")));
    let esc_rep = format!("{}${{1}}", to_root.replace('\\', r"\\").replace('$', "$$"));
    let mut r = s.reader()?;
    atomic_write_stream(&dst, |w| {
        let mut buf = Vec::with_capacity(1 << 16);
        loop {
            buf.clear();
            if r.read_until(b'\n', &mut buf)? == 0 {
                break;
            }
            let l = std::str::from_utf8(&buf)
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "会话文件不是合法的 UTF-8"))?;
            let mut cow = re.replace_all(l, rep.as_str()).into_owned();
            if let Some(re_esc) = &esc_old {
                cow = re_esc.replace_all(&cow, esc_rep.as_str()).into_owned();
            }
            let final_line = cow.replace(&s.meta.id, &new_id);
            w.write_all(final_line.as_bytes())?;
        }
        Ok(())
    })
    .ctx(format!("写入 {}", dst.display()))?;
    if s.client == Client::Codex {
        register_codex_clone(s, &new_id, None);
    }
    Ok((new_id, dst))
}

/// Fork a session so the new one keeps the first `turns` prompts (each with everything that
/// followed it). Returns the command that opens the fork and a short description.
///
/// Native first: forking at the end is `claude --resume <id> --fork-session` /
/// `codex fork <id>`; OpenCode forks at any message through its own `session.fork` API.
/// Claude and Codex cannot fork mid-way natively, so teri writes a truncated copy with a new
/// id and resumes that.
pub fn fork_at(s: &Session, turns: usize, fallback_dir: &str) -> R<(Command, String)> {
    let dir = if !s.meta.cwd.is_empty() && Path::new(&s.meta.cwd).is_dir() {
        s.meta.cwd.clone()
    } else {
        fallback_dir.to_string()
    };
    if s.client.read_only() {
        return Err(format!("{} 不支持原生分叉，请用交接包开启新会话", s.client.label()));
    }
    let all_turns = s.meta.user_msgs as usize;
    if s.client == Client::OpenCode {
        let new_id = crate::opencode::fork(&s.meta.id, turns)?;
        let mut c = Command::new(s.client.bin());
        c.arg("--session").arg(&new_id).current_dir(&dir);
        return Ok((c, format!("OpenCode 原生分叉为 {new_id}")));
    }
    if turns >= all_turns {
        let mut c = Command::new(s.client.bin());
        match s.client {
            Client::Claude => c.args(["--resume", &s.meta.id, "--fork-session"]),
            _ => c.args(["fork", &s.meta.id]),
        };
        c.current_dir(&dir);
        return Ok((c, format!("{} 原生分叉（保留全部 {all_turns} 轮）", s.client.label())));
    }
    if s.client.read_only() {
        return Err(format!("{} 的原生记录为只读", s.client.label()));
    }
    let new_id = match s.client {
        Client::Claude => uuid_v4(),
        _ => uuid_v7(),
    };
    let dst = native_dst(s.client, &new_id, &dir)?;
    if dst.exists() {
        return Err(format!("{} 已存在", dst.display()));
    }
    let mut r = s.reader()?;
    let mut seen = 0usize;
    atomic_write_stream(&dst, |w| {
        let mut buf = Vec::with_capacity(1 << 16);
        loop {
            buf.clear();
            if r.read_until(b'\n', &mut buf)? == 0 {
                break;
            }
            let l = std::str::from_utf8(&buf)
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "会话文件不是合法的 UTF-8"))?;
            if let Ok(v) = serde_json::from_str::<Value>(l.trim_end()) {
                let p = parse::parse(s.client.key(), &v, FULL);
                if p.kind == "message" && p.role == "user" && !p.text.trim().is_empty() {
                    seen += 1;
                    if seen > turns {
                        break;
                    }
                }
            }
            w.write_all(l.replace(&s.meta.id, &new_id).as_bytes())?;
        }
        Ok(())
    })
    .ctx(format!("写入 {}", dst.display()))?;
    if s.client == Client::Codex {
        register_codex_clone(s, &new_id, Some(&format!(" [前{turns}轮]")));
    }
    let mut ns = s.clone();
    ns.meta.id = new_id.clone();
    Ok((
        resume_cmd(&ns, &dir),
        format!("保留前 {turns} 轮，复制为新会话 {}", &new_id[..8]),
    ))
}

/// Where a new native session file with `id` goes.
pub(crate) fn native_dst(c: Client, id: &str, cwd: &str) -> R<PathBuf> {
    let new_id = id;
    Ok(match c {
        Client::Claude => claude_dir_for(cwd).join(format!("{new_id}.jsonl")),
        Client::OpenCode | Client::Gemini | Client::Antigravity => return Err(format!("{} 会话暂不支持", c.label())),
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
    })
}

/// Tool outputs bigger than this (estimated tokens) are replaced when slimming.
pub const SLIM_THRESHOLD: u64 = 1_500;

fn slim_note(text: &str, tokens: u64) -> String {
    format!(
        "[teri 瘦身：这里原本是约 {} token 的工具输出，已省略。需要时请重新运行对应命令或读取文件。开头：{}]",
        human_tokens(tokens),
        one_line(text, 300)
    )
}

fn is_media_block(b: &Value) -> bool {
    matches!(
        b["type"].as_str().unwrap_or(""),
        "image" | "input_image" | "audio" | "input_audio" | "document" | "input_file"
    )
}

/// Shrink one tool output in place; returns estimated tokens saved.
/// Preserves short accompanying text when stripping inline multimodal blocks (`input_audio`,
/// `input_image`, `image`), and handles Codex object/JSON-string envelopes as well.
fn slim_value(out: &mut Value, claude_blocks: bool) -> u64 {
    let block_ty = if claude_blocks { "text" } else { "input_text" };
    match out {
        Value::Array(arr) => {
            let (mc, mb, mt) = crate::context::media_stats(&Value::Array(arr.clone()));
            let text: String = arr
                .iter()
                .filter(|b| !is_media_block(b))
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n");
            let text_toks = est_tokens(&text);
            let total_toks = text_toks + mt;
            if total_toks <= SLIM_THRESHOLD && mb <= 16 * 1024 {
                return 0;
            }
            if mc > 0 && text_toks <= SLIM_THRESHOLD {
                // Keep short text results intact; replace only the heavy binary blocks.
                let media_note = format!(
                    "[teri 瘦身：已省略 {mc} 段内联音频/图片输出（原始约 {}）。需要时请重新运行对应命令。]",
                    human_size(mb)
                );
                let saved = mt.max(1).saturating_sub(est_tokens(&media_note));
                arr.retain(|b| !is_media_block(b));
                arr.push(serde_json::json!({"type": block_ty, "text": media_note}));
                return saved.max(1);
            }
            let note = if mc > 0 {
                format!(
                    "[teri 瘦身：这里原本是约 {} token 的工具输出（含 {mc} 段音频/图片，约 {}），已省略。需要时请重新运行对应命令或读取文件。开头：{}]",
                    human_tokens(total_toks),
                    human_size(mb),
                    one_line(&text, 300)
                )
            } else {
                slim_note(&text, total_toks)
            };
            let saved = total_toks.saturating_sub(est_tokens(&note)).max(1);
            *out = serde_json::json!([{"type": block_ty, "text": note}]);
            saved
        }
        Value::Object(map) => {
            for key in ["content", "output"] {
                if let Some(inner) = map.get_mut(key) {
                    let n = slim_value(inner, claude_blocks);
                    if n > 0 {
                        return n;
                    }
                }
            }
            let s = Value::Object(map.clone()).to_string();
            let t = est_tokens(&s);
            if t <= SLIM_THRESHOLD {
                return 0;
            }
            let note = slim_note(&s, t);
            let saved = t.saturating_sub(est_tokens(&note)).max(1);
            *out = Value::String(note);
            saved
        }
        Value::String(s) => {
            if s.len() > 6_000 && s.trim_start().starts_with('{') {
                if let Ok(mut inner) = serde_json::from_str::<Value>(s) {
                    let n = slim_value(&mut inner, claude_blocks);
                    if n > 0 {
                        *s = inner.to_string();
                        return n;
                    }
                }
            }
            let t = est_tokens(s);
            if t <= SLIM_THRESHOLD {
                return 0;
            }
            let note = slim_note(s, t);
            let saved = t.saturating_sub(est_tokens(&note)).max(1);
            *out = Value::String(note);
            saved
        }
        _ => 0,
    }
}

/// Strip oversized inline base64 media (`> 16 KB`) from a message's content array while
/// preserving every user/assistant text block untouched.
fn slim_message_media(content: &mut Value) -> u64 {
    let Some(arr) = content.as_array_mut() else {
        return 0;
    };
    let (mc, mb, mt) = crate::context::media_stats(&Value::Array(arr.clone()));
    if mc == 0 || mb <= 16 * 1024 {
        return 0;
    }
    let note = format!(
        "[teri 瘦身：已省略 {mc} 个历史内联图片/音频附件（原始约 {}）]",
        human_size(mb)
    );
    let saved = mt.max(1).saturating_sub(est_tokens(&note)).max(1);
    arr.retain(|b| !is_media_block(b));
    arr.push(serde_json::json!({"type": "input_text", "text": note}));
    saved
}

fn slim_codex_item(item: &mut Value) -> u64 {
    let pt = item["type"].as_str().unwrap_or("");
    if pt.ends_with("_output") {
        slim_value(&mut item["output"], false)
    } else if pt == "message" {
        slim_message_media(&mut item["content"])
    } else if pt == "Extension" {
        let len = item["result"].as_str().map_or(0, str::len);
        if len <= 16 * 1024 {
            return 0;
        }
        let saved_path = item["savedPath"].as_str().unwrap_or("");
        let note = if saved_path.is_empty() {
            format!("[teri 瘦身：已省略内联扩展结果数据（约 {}）]", human_size(len as u64))
        } else {
            format!(
                "[teri 瘦身：已省略内联扩展图像数据（约 {}），原文件：{saved_path}]",
                human_size(len as u64)
            )
        };
        item["result"] = Value::String(note);
        1_600
    } else {
        0
    }
}

pub(crate) fn register_codex_thread(new_id: &str, title: &str) {
    let title = title.trim();
    if !title.is_empty() {
        let line = serde_json::json!({
            "id": new_id,
            "thread_name": title,
            "updated_at": chrono_like(now_ms()),
        });
        let idx = codex_home().join("session_index.jsonl");
        if idx.exists() {
            let _ = append_line(&idx, &line.to_string());
        } else {
            let _ = atomic_write(&idx, format!("{line}\n").as_bytes());
        }
    }
    if !cfg!(test) && Client::Codex.installed() {
        let has_sqlite = fs::read_dir(codex_home())
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                n.starts_with("state_") && n.ends_with(".sqlite")
            });
        if has_sqlite {
            let _ = crate::codex_handoff::register(&Client::Codex.bin(), new_id, title);
        }
    }
}

fn register_codex_clone(s: &Session, new_id: &str, suffix: Option<&str>) {
    let mut registered_title = String::new();
    if s.meta.named && !s.meta.title.trim().is_empty() {
        let base = handoff_title(s);
        if !base.is_empty() {
            registered_title = match suffix {
                Some(sfx) => format!("{base}{sfx}"),
                None => base,
            };
        }
    }
    register_codex_thread(new_id, &registered_title);
}

/// A copy of the session, resumable natively, with large tool outputs and inline
/// multimodal blobs (`input_audio`, `input_image`, including those retained inside
/// Codex `compacted` snapshots) replaced by a one-line note. Streams line-by-line
/// so multi-GB sessions require minimal RAM. The original stays untouched.
/// Returns (new id, file, tokens saved).
pub fn slim_copy(s: &Session) -> R<(String, PathBuf, u64)> {
    if s.client.read_only() {
        return Err(format!("{} 的原生记录为只读", s.client.label()));
    }
    let new_id = match s.client {
        Client::Claude => uuid_v4(),
        Client::Codex => uuid_v7(),
        _ => return Err(format!("{} 会话暂不支持瘦身", s.client.label())),
    };
    let cwd = if s.meta.cwd.is_empty() { "." } else { &s.meta.cwd };
    let dst = native_dst(s.client, &new_id, cwd)?;
    if dst.exists() {
        return Err(format!("{} 已存在", dst.display()));
    }
    let mut r = s.reader()?;
    let mut total_saved = 0u64;
    let mut live_saved = 0u64;
    let mut any_changed = false;

    atomic_write_stream(&dst, |w| {
        let mut buf = Vec::with_capacity(1 << 16);
        loop {
            buf.clear();
            if r.read_until(b'\n', &mut buf)? == 0 {
                break;
            }
            let l = std::str::from_utf8(&buf)
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "会话文件不是合法的 UTF-8"))?;
            let body = l.trim_end_matches(['\n', '\r']);
            let mut changed = false;
            let may_need_slim = match s.client {
                Client::Claude => body.contains("tool_result"),
                Client::Codex => {
                    body.contains("_output")
                        || body.contains("\"compacted\"")
                        || body.contains("input_audio")
                        || body.contains("input_image")
                        || body.contains("\"Extension\"")
                }
                _ => false,
            };
            if may_need_slim {
                if let Ok(mut v) = serde_json::from_str::<Value>(body) {
                    match s.client {
                        Client::Claude => {
                            if let Some(blocks) = v["message"]["content"].as_array_mut() {
                                for b in blocks.iter_mut().filter(|b| b["type"] == "tool_result") {
                                    let n = slim_value(&mut b["content"], true);
                                    if n > 0 {
                                        total_saved += n;
                                        live_saved += n;
                                        changed = true;
                                    }
                                }
                            }
                            if changed {
                                // the readable copy Claude keeps next to the API content
                                if let Some(o) = v.as_object_mut() {
                                    o.remove("toolUseResult");
                                }
                            }
                        }
                        Client::Codex => match v["type"].as_str().unwrap_or("") {
                            "response_item" => {
                                let n = slim_codex_item(&mut v["payload"]);
                                if n > 0 {
                                    total_saved += n;
                                    live_saved += n;
                                    changed = true;
                                }
                            }
                            "event_msg" if v["payload"]["type"] == "item_completed" => {
                                if slim_codex_item(&mut v["payload"]["item"]) > 0 {
                                    changed = true;
                                }
                            }
                            "compacted" => {
                                let mut snap_saved = 0u64;
                                if let Some(rh) = v["payload"]["replacement_history"].as_array_mut() {
                                    for item in rh {
                                        let n = slim_codex_item(item);
                                        if n > 0 {
                                            snap_saved += n;
                                            changed = true;
                                        }
                                    }
                                }
                                // A compaction snapshot supersedes earlier live items.
                                live_saved = snap_saved;
                                total_saved += snap_saved;
                            }
                            _ => {}
                        },
                        Client::OpenCode | Client::Gemini | Client::Antigravity => {}
                    }
                    if changed {
                        any_changed = true;
                        let serialized = v.to_string().replace(&s.meta.id, &new_id);
                        w.write_all(serialized.as_bytes())?;
                        w.write_all(b"\n")?;
                        continue;
                    }
                }
            }
            w.write_all(l.replace(&s.meta.id, &new_id).as_bytes())?;
        }
        if !any_changed {
            return Err(std::io::Error::other(
                "没有超过 1.5k token 的工具输出或大段内联媒体，不需要瘦身",
            ));
        }
        Ok(())
    })
    .map_err(|e| {
        if e.kind() == std::io::ErrorKind::Other {
            e.to_string()
        } else {
            format!("写入 {}：{e}", dst.display())
        }
    })?;

    if s.client == Client::Codex {
        register_codex_clone(s, &new_id, Some(" [瘦身]"));
    }
    let saved = if live_saved > 0 { live_saved } else { total_saved };
    Ok((new_id, dst, saved))
}

/// Archive (so nothing is lost), then remove the native file.
pub fn delete(s: &Session) -> R<()> {
    let Some(p) = &s.path else {
        return Err("这个会话只剩归档了".into());
    };
    let _guard = archive_for_delete(s)?;
    if s.client == Client::OpenCode {
        return crate::opencode::delete(&s.meta.id);
    }
    fs::remove_file(p).ctx(format!("删除 {}", p.display()))?;
    Ok(())
}

/// Rename a session the way the client itself does, so the new title shows up there too:
/// Claude reads the last `custom-title` record in the transcript (what `/rename` appends),
/// Codex the last `thread_name` for the id in `session_index.jsonl`, OpenCode its
/// `session.update` API.
pub fn rename(s: &Session, title: &str) -> R<()> {
    let title = title.trim();
    if title.is_empty() {
        return Err("标题不能为空".into());
    }
    match s.client {
        Client::Claude => {
            let p = s.path.as_ref().ok_or("这个会话只剩归档了，先恢复")?;
            let line = serde_json::json!({"type": "custom-title", "customTitle": title, "sessionId": s.meta.id});
            append_line(p, &line.to_string())
        }
        Client::Codex => {
            let ts = chrono_like(now_ms());
            let line = serde_json::json!({"id": s.meta.id, "thread_name": title, "updated_at": ts});
            append_line(&codex_home().join("session_index.jsonl"), &line.to_string())
        }
        Client::OpenCode => crate::opencode::rename(&s.meta.id, title),
        Client::Gemini | Client::Antigravity => Err(format!("请在 {} 中改名", s.client.label())),
    }
}

/// RFC 3339 UTC timestamp, the form Codex writes.
pub(crate) fn chrono_like(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        ms.rem_euclid(1000)
    )
}

pub(crate) fn append_line(p: &Path, line: &str) -> R<()> {
    use std::io::Write;
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(p)
        .ctx(format!("打开 {}", p.display()))?;
    // keep the file line-delimited even if its last line had no newline
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = String::new();
    if len > 0 {
        let mut last = [0u8; 1];
        use std::io::{Read, Seek, SeekFrom};
        let mut r = fs::File::open(p).ctx("open")?;
        r.seek(SeekFrom::Start(len - 1)).ctx("seek")?;
        r.read_exact(&mut last).ctx("read")?;
        if last[0] != b'\n' {
            buf.push('\n');
        }
    }
    buf.push_str(line);
    buf.push('\n');
    f.write_all(buf.as_bytes()).ctx(format!("写入 {}", p.display()))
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
        Client::Antigravity => {
            c.arg("--conversation").arg(&s.meta.id);
        }
        Client::Claude | Client::Gemini => {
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

/// Bring a session back into the client's own list before resuming it, using the client's
/// own command (Codex: `codex unarchive`).
pub fn prepare_resume(s: &Session) -> R<()> {
    if s.client.read_only() && !s.can_resume() {
        return Err("请在原客户端继续该会话".into());
    }
    if s.native_archived() {
        let out = Command::new(s.client.bin())
            .args(["unarchive", &s.meta.id])
            .stdin(std::process::Stdio::null())
            .output()
            .ctx("codex unarchive")?;
        if !out.status.success() {
            return Err(format!(
                "codex unarchive 失败：{}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }
    Ok(())
}

pub fn new_cmd(client: Client, dir: &str, prompt: Option<&str>) -> Command {
    let mut c = Command::new(client.bin());
    if let Some(p) = prompt {
        if client == Client::OpenCode {
            c.arg("--prompt");
        } else if client.read_only() {
            c.arg("--prompt-interactive");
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
    fn google_clients_use_interactive_prompts_and_exact_resume_ids() {
        let dir = "/work space";
        let pack = Path::new("/private folder/one/handoff.md");
        for (client, resume, include) in [
            (Client::Gemini, "--resume", "--include-directories"),
            (Client::Antigravity, "--conversation", "--add-dir"),
        ] {
            let s = Session {
                client,
                path: Some("/.gemini/antigravity-cli/brain/test".into()),
                size: 0,
                mtime: 0,
                arch: Arch::None,
                arch_size: 0,
                meta: Meta {
                    id: "one-id".into(),
                    ..Meta::default()
                },
            };
            let c = resume_cmd(&s, dir);
            assert_eq!(c.get_current_dir(), Some(Path::new(dir)));
            assert_eq!(c.get_args().collect::<Vec<_>>(), [resume, "one-id"]);
            let c = new_cmd(client, dir, Some("hello"));
            assert_eq!(c.get_args().collect::<Vec<_>>(), ["--prompt-interactive", "hello"]);
            assert_eq!(new_cmd(client, dir, None).get_args().len(), 0);
            let c = handoff_cmd(Client::Claude, client, dir, pack, "secret title");
            let args: Vec<_> = c.get_args().collect();
            assert_eq!(args[..3], [include, "/private folder/one", "--prompt-interactive"]);
            assert_eq!(args.len(), 4);
            let prompt = args[3].to_string_lossy();
            assert!(prompt.contains(pack.to_str().unwrap()));
            assert!(!prompt.contains("secret title"));
        }
    }

    #[test]
    fn claude_gets_native_title_but_never_first_message_in_argv() {
        let mut s = Session {
            client: Client::Codex,
            path: None,
            size: 0,
            mtime: 0,
            arch: Arch::None,
            arch_size: 0,
            meta: Meta {
                title: "private prompt".into(),
                ..Meta::default()
            },
        };
        let title = handoff_title(&s);
        assert!(title.is_empty());
        s.meta.named = true;
        s.meta.title = "研究多模态\n脑电基模".into();
        let title = handoff_title(&s);
        let cmd = handoff_cmd(s.client, Client::Claude, "/project", Path::new("/pack file.md"), &title);
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args[0], "--name");
        assert_eq!(args[1], "研究多模态 脑电基模");
        assert_eq!(args[2], "--append-system-prompt-file");
        assert_eq!(args[3], "/pack file.md");
        s.meta.title = "password=1234567890123456".into();
        assert!(!handoff_title(&s).contains("1234567890123456"));
    }

    #[test]
    fn tail_keeps_order_across_blocks_and_ignores_tools_and_partial_json() {
        let line = |text: &str| serde_json::json!({"type":"user","message":{"content":text}}).to_string();
        let big = serde_json::json!({"type":"assistant","padding":"测".repeat(60_000),
            "message":{"content":"答案"}})
        .to_string();
        let data = [
            line("old"),
            line("first"),
            big,
            r#"{"type":"progress"}"#.into(),
            line("last"),
            "{".into(),
        ]
        .join("\n");
        let r = std::io::Cursor::new(data.as_bytes());
        let out = reverse_tail(r, Client::Claude, 3, &|| false).unwrap();
        assert_eq!(
            out.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            ["first", "答案", "last"]
        );
        let r = std::io::Cursor::new(data.as_bytes());
        assert!(reverse_tail(r, Client::Claude, 3, &|| true).unwrap().is_empty());
    }

    #[test]
    fn tail_stops_before_unnecessary_blocks() {
        let data = format!(
            "{}\n{}",
            " ".repeat(130_000),
            r#"{"type":"user","message":{"content":"last"}}"#
        );
        let reads = std::cell::Cell::new(0);
        let out = reverse_tail(std::io::Cursor::new(data), Client::Claude, 1, &|| {
            reads.set(reads.get() + 1);
            false
        })
        .unwrap();
        assert_eq!(reads.get(), 1);
        assert_eq!(out[0].text, "last");
    }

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
    fn rfc3339() {
        assert_eq!(chrono_like(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(chrono_like(1_797_400_000_123), "2026-12-16T05:46:40.123Z");
    }
    #[test]
    fn fences_escape() {
        assert!(fence("a ``` b").starts_with("````\n"));
    }

    #[test]
    fn codex_slim_strips_audio_images_and_compacted_replacement_history() {
        let home = std::env::temp_dir().join(format!("teri-slim-{}", rand_hex(8)));
        fs::create_dir_all(home.join("sessions/2026/12/31")).unwrap();
        std::env::set_var("CODEX_HOME", &home);
        let old_id = "01900000-0000-7000-8000-000000000001";
        let src = home.join(format!(
            "sessions/2026/12/31/rollout-2026-12-31T00-00-00-{old_id}.jsonl"
        ));
        let blob = "A".repeat(40_000);
        let lines = [
            serde_json::json!({
                "type": "session_meta",
                "payload": {"id": old_id, "cwd": "/proj"}
            }),
            serde_json::json!({
                "type": "compacted",
                "payload": {
                    "message": "",
                    "replacement_history": [
                        {
                            "type": "message",
                            "role": "user",
                            "content": [
                                {"type": "input_text", "text": "保留用户原话"},
                                {"type": "input_image", "image_url": format!("data:image/png;base64,{blob}")}
                            ]
                        },
                        {
                            "type": "custom_tool_call_output",
                            "call_id": "c1",
                            "output": [
                                {"type": "input_text", "text": "Script completed"},
                                {"type": "input_audio", "audio_url": format!("data:audio/wav;base64,{blob}")}
                            ]
                        },
                        {
                            "type": "compaction",
                            "encrypted_content": "gAAAAAB_keep_me"
                        }
                    ],
                    "replacement_history_metadata": [{}, {}, {}]
                }
            }),
            serde_json::json!({
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call_output",
                    "call_id": "c2",
                    "output": [
                        {"type": "input_text", "text": "Wall time 0.3s"},
                        {"type": "input_audio", "audio_url": format!("data:audio/wav;base64,{blob}")}
                    ]
                }
            }),
        ];
        let raw = lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n") + "\n";
        fs::write(&src, &raw).unwrap();
        let s = Session {
            client: Client::Codex,
            path: Some(src.clone()),
            size: raw.len() as u64,
            mtime: 0,
            arch: Arch::None,
            arch_size: 0,
            meta: Meta {
                id: old_id.into(),
                cwd: "/proj".into(),
                title: "多模态会话".into(),
                named: true,
                ..Meta::default()
            },
        };
        let (new_id, dst, saved) = slim_copy(&s).unwrap();
        assert_ne!(new_id, old_id);
        assert!(saved > 1_000);
        let slimmed = fs::read_to_string(&dst).unwrap();
        assert!(slimmed.len() < raw.len() / 5);
        assert!(!slimmed.contains(&blob));
        assert!(slimmed.contains("保留用户原话"));
        assert!(slimmed.contains("Script completed"));
        assert!(slimmed.contains("Wall time 0.3s"));
        assert!(slimmed.contains("gAAAAAB_keep_me"));
        let rows: Vec<Value> = slimmed.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(rows[0]["payload"]["id"], new_id);
        assert_eq!(
            rows[1]["payload"]["replacement_history"].as_array().unwrap().len(),
            rows[1]["payload"]["replacement_history_metadata"]
                .as_array()
                .unwrap()
                .len()
        );
        let idx = fs::read_to_string(home.join("session_index.jsonl")).unwrap();
        assert!(idx.contains(&new_id) && idx.contains("多模态会话 [瘦身]"));
        std::env::remove_var("CODEX_HOME");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn subagent_tool_summary_hides_ciphertext() {
        let raw = r#"[spawn_agent] {"task_name":"vol5_comparison","message":"gAAAAABrNQ9qw7GDz0Vl8QgwFTBbf8Ds"}"#;
        assert_eq!(tool_summary(raw), "[spawn_agent] vol5_comparison");
    }
}
