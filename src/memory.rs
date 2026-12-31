//! Project memory, native first: Codex and OpenCode read `AGENTS.md` on their own, and
//! Claude Code reads it when `CLAUDE.md` imports it with `@AGENTS.md`. teri keeps its
//! project brief in a marked block of `AGENTS.md` and leaves the rest of the file alone.
use crate::context;
use crate::model::*;
use crate::util::*;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const START: &str = "<!-- teri:brief -->";
const END: &str = "<!-- /teri:brief -->";

pub struct Status {
    pub agents: Option<PathBuf>,
    pub claude: Option<PathBuf>,
    /// CLAUDE.md pulls in AGENTS.md with an `@AGENTS.md` import
    pub linked: bool,
    /// AGENTS.md has a teri brief block
    pub brief: bool,
}

fn find(project: &str, names: &[&str]) -> Option<PathBuf> {
    names.iter().map(|n| Path::new(project).join(n)).find(|p| p.is_file())
}

pub fn status(project: &str) -> Status {
    let agents = find(project, &["AGENTS.md"]);
    let claude = find(project, &["CLAUDE.md", ".claude/CLAUDE.md"]);
    let linked = claude
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .is_some_and(|t| {
            t.lines()
                .any(|l| l.trim() == "@AGENTS.md" || l.trim() == "@./AGENTS.md")
        });
    let brief = agents
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .is_some_and(|t| t.contains(START));
    Status {
        agents,
        claude,
        linked,
        brief,
    }
}

/// Make Claude read AGENTS.md through its own import syntax.
pub fn link_claude(project: &str) -> R<PathBuf> {
    let st = status(project);
    if st.agents.is_none() {
        return Err("项目里还没有 AGENTS.md".into());
    }
    if st.linked {
        return Err("CLAUDE.md 已经引用了 AGENTS.md".into());
    }
    let p = st.claude.unwrap_or_else(|| Path::new(project).join("CLAUDE.md"));
    let old = fs::read_to_string(&p).unwrap_or_default();
    let new = if old.trim().is_empty() {
        "@AGENTS.md\n".to_string()
    } else {
        format!("{}\n\n@AGENTS.md\n", old.trim_end())
    };
    crate::policy::save(&p, new.as_bytes())?;
    Ok(p)
}

/// Ask the user's own claude / codex to distill a brief from the project's recent sessions.
pub fn brief(all: &[Session], project: &str) -> R<(Client, String)> {
    let mut list: Vec<&Session> = all
        .iter()
        .filter(|s| s.meta.parent.is_none() && s.meta.user_msgs > 0 && within(&s.meta.cwd, project))
        .collect();
    if list.is_empty() {
        return Err("这个项目下还没有会话".into());
    }
    list.sort_by_key(|s| std::cmp::Reverse(s.meta.last_ts));
    list.truncate(10);
    let who = summarizer(list[0].client).ok_or("没找到 claude 或 codex，无法生成简报")?;
    let mut src = String::new();
    for s in &list {
        let Ok(d) = context::load(s) else { continue };
        let mut part = format!(
            "## {}：{}（{}）\n\n",
            s.client.label(),
            one_line(&s.title(), 80),
            local(s.meta.last_ts)
        );
        if let Some(sum) = d.last_summary() {
            part.push_str(&format!("### 原生压缩摘要\n\n{}\n\n", trunc(&sum.text, 6_000)));
        }
        part.push_str(&context::state_md(&context::state(&d)));
        src.push_str(&trunc(&part, 14_000));
        src.push('\n');
    }
    let existing = status(project)
        .agents
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|t| strip_block(&t))
        .unwrap_or_default();
    let input = format!(
        "{BRIEF_PROMPT}\n\n<existing_agents_md>\n{}\n</existing_agents_md>\n\n<sessions>\n{}\n</sessions>\n",
        trunc(&existing, 8_000),
        redact(&src).0
    );
    let out = ask_model(who, &input)?;
    if out.trim().len() < 40 {
        return Err(format!("{} 返回的简报太短：{}", who.label(), one_line(&out, 120)));
    }
    Ok((who, out.trim().to_string()))
}

fn on_path(bin: &str) -> bool {
    if bin.contains('/') {
        return Path::new(bin).exists();
    }
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

/// Which client writes project briefs: TERI_SUMMARIZER, else the session's own client
/// when it can run headless, else whichever of claude / codex is installed.
pub fn summarizer(from: Client) -> Option<Client> {
    if let Ok(v) = std::env::var("TERI_SUMMARIZER") {
        return [Client::Claude, Client::Codex]
            .into_iter()
            .find(|c| c.key() == v.trim());
    }
    let mut order = vec![from, Client::Claude, Client::Codex];
    order.retain(|c| matches!(c, Client::Claude | Client::Codex));
    order.into_iter().find(|c| on_path(&c.bin()))
}

/// One headless, tool-less, unsaved call to `who` with `input` on stdin.
fn ask_model(who: Client, input: &str) -> R<String> {
    let work = data_dir().join("work");
    mkdir_private(&work).ctx("create work dir")?;
    let input = input.to_string();
    let out = match who {
        Client::Claude => {
            let mut c = Command::new(who.bin());
            c.args(["-p", "--no-session-persistence", "--tools", ""]);
            let r = run_stdin(c, &work, &input);
            // claude still creates an (empty) project folder for the working directory
            remove_if_empty(&claude_dir_for(&work.display().to_string()));
            r?
        }
        Client::Codex => {
            let f = work.join(format!("summary-{}.txt", rand_hex(8)));
            let mut c = Command::new(who.bin());
            c.args([
                "exec",
                "--ephemeral",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "-o",
            ])
            .arg(&f)
            .arg("-");
            run_stdin(c, &work, &input)?;
            let t = fs::read_to_string(&f).ctx("read summary")?;
            let _ = fs::remove_file(&f);
            t
        }
        _ => return Err(format!("{} 不能用来生成项目简报", who.label())),
    };
    Ok(out)
}

/// Remove a directory tree only if it holds no files at all.
fn remove_if_empty(p: &Path) {
    fn has_files(p: &Path) -> bool {
        match fs::read_dir(p) {
            Ok(rd) => rd.flatten().any(|e| match e.file_type() {
                Ok(t) if t.is_dir() => has_files(&e.path()),
                _ => true,
            }),
            Err(_) => true,
        }
    }
    if p.is_dir() && !has_files(p) {
        let _ = fs::remove_dir_all(p);
    }
}

fn run_stdin(mut c: Command, cwd: &Path, input: &str) -> R<String> {
    c.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut ch = c.spawn().map_err(|e| format!("无法启动 {:?}：{e}", c.get_program()))?;
    let mut stdin = ch.stdin.take().ok_or("stdin")?;
    let data = input.as_bytes().to_vec();
    let w = std::thread::spawn(move || {
        let _ = stdin.write_all(&data);
    });
    let o = ch.wait_with_output().ctx("wait")?;
    let _ = w.join();
    if !o.status.success() {
        return Err(format!(
            "{:?} 失败：{}",
            c.get_program(),
            one_line(&String::from_utf8_lossy(&o.stderr), 200)
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

const BRIEF_PROMPT: &str = "\
你在为一个代码项目写「项目简报」，它会放进 AGENTS.md，以后每个编程助手（Claude Code、Codex、OpenCode）开新会话都会先读它。
下面是这个项目最近几次会话的结构化记录，以及 AGENTS.md 里已有的内容（不要重复它已经写了的）。

只写对以后所有会话都长期有用的东西：
- 这个项目是什么、主要目录和入口
- 约定：代码风格、语言、提交和发布方式、常用命令（构建、测试、部署）
- 做过的关键决定和理由
- 踩过的坑、要避免的操作
不写：某一次任务的进度、待办、临时文件、密钥、个人信息。不确定的不写。
用简洁的 Markdown 列表，按上面的小标题分组，总共不超过 60 行。只输出简报本身，不要调用任何工具。";

fn strip_block(t: &str) -> String {
    match (t.find(START), t.find(END)) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &t[..a], &t[b + END.len()..]),
        _ => t.to_string(),
    }
}

/// Put `brief` into AGENTS.md between teri's markers (replacing an older block).
pub fn write_brief(project: &str, brief: &str) -> R<PathBuf> {
    let p = Path::new(project).join("AGENTS.md");
    let old = fs::read_to_string(&p).unwrap_or_default();
    let block = format!(
        "{START}\n## 项目简报（teri 从最近的会话里提炼，{}）\n\n{}\n{END}",
        local(now_ms()),
        brief.trim()
    );
    let new = match (old.find(START), old.find(END)) {
        (Some(a), Some(b)) if b > a => format!("{}{block}{}", &old[..a], &old[b + END.len()..]),
        _ if old.trim().is_empty() => format!("{block}\n"),
        _ => format!("{}\n\n{block}\n", old.trim_end()),
    };
    crate::policy::save(&p, new.as_bytes())?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brief_block_replaces_itself_and_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("teri-mem-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let d = dir.display().to_string();
        fs::write(dir.join("AGENTS.md"), "# Mine\n\nkeep me\n").unwrap();
        write_brief(&d, "- one").unwrap();
        write_brief(&d, "- two").unwrap();
        let t = fs::read_to_string(dir.join("AGENTS.md")).unwrap();
        assert!(t.starts_with("# Mine\n\nkeep me\n"));
        assert!(t.contains("- two") && !t.contains("- one"));
        assert_eq!(t.matches(START).count(), 1);
        assert!(!status(&d).linked);
        link_claude(&d).unwrap();
        assert!(status(&d).linked && status(&d).brief);
        let _ = fs::remove_dir_all(&dir);
    }
}
