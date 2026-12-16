//! Handoff packs at three levels:
//!
//! - L1 精简对话: the client's own latest compaction summary (when there is one) plus the
//!   conversation after it; tool calls become one-liners, failed tool output is kept.
//! - L2 结构化: goal, todos, files changed, commands with their results, recent errors and
//!   git state, extracted without a model, plus the native summary and the last turns.
//! - L3 模型摘要: a model (the user's own `claude -p` or `codex exec`) condenses L1.
//!
//! Budgets are in estimated tokens. Pinned messages are always included.
use crate::context::{self, Doc, K};
use crate::model::*;
use crate::ops::{git_summary, tool_summary};
use crate::pins;
use crate::util::*;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Brief,
    State,
    Ai,
}

pub const LEVELS: [Level; 3] = [Level::Brief, Level::State, Level::Ai];

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Brief => "L1 精简对话",
            Level::State => "L2 结构化",
            Level::Ai => "L3 模型摘要",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Level::Brief => "原生摘要 + 之后的对话，保留报错",
            Level::State => "目标、待办、改动、命令结果、报错 + 最近几轮",
            Level::Ai => "用 claude / codex 生成交接摘要（消耗额度）",
        }
    }
    pub fn budget(self) -> u64 {
        match self {
            Level::Brief => 30_000,
            Level::State => 12_000,
            Level::Ai => 8_000,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pack {
    pub level: Level,
    pub text: String,
    pub tokens: u64,
    pub redactions: usize,
    pub native_summary: bool,
    /// tokens of the session context this pack replaces (measured or estimated)
    pub source_tokens: u64,
}

fn label(c: Client, k: K) -> String {
    match k {
        K::User => "你".into(),
        K::Compaction => "压缩摘要".into(),
        _ => c.label().into(),
    }
}

/// One rendered conversation entry and whether it is a user prompt.
fn entries(c: Client, d: &Doc, from: usize) -> Vec<(bool, String)> {
    let names = d.tool_names();
    let mut out = vec![];
    for e in d.evs.iter().skip(from) {
        let ts = e.ts.map(local).unwrap_or_default();
        match e.k {
            K::User | K::Assistant => {
                if e.text.trim().is_empty() {
                    continue;
                }
                let lim = if e.k == K::User { 4_000 } else { 3_000 };
                out.push((
                    e.k == K::User,
                    format!("\n### {} · {ts}\n\n{}\n", label(c, e.k), trunc(e.text.trim(), lim)),
                ));
            }
            K::Call => {
                let s = tool_summary(&format!("[{}] {}", e.name, e.text));
                out.push((false, format!("- ⚙ {}\n", one_line(&s, 200))));
            }
            K::Result if e.err => {
                let n = names.get(&e.id).map(|s| s.as_str()).unwrap_or("工具");
                out.push((false, format!("  - ✗ {n} 报错：{}\n", one_line(&e.text, 400))));
            }
            _ => {}
        }
    }
    out
}

/// Keep the first `firsts` user prompts, then fill from the end within `budget` tokens.
fn fit(entries: &[(bool, String)], budget: u64, firsts: usize) -> (String, usize) {
    let mut keep = vec![false; entries.len()];
    let mut used = 0u64;
    let mut n = 0;
    for (i, (u, t)) in entries.iter().enumerate() {
        if n >= firsts {
            break;
        }
        let k = est_tokens(t);
        if *u && used + k < budget / 3 {
            keep[i] = true;
            used += k;
            n += 1;
        }
    }
    for i in (0..entries.len()).rev() {
        if keep[i] {
            continue;
        }
        let k = est_tokens(&entries[i].1);
        if used + k > budget {
            break;
        }
        keep[i] = true;
        used += k;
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
    (body, dropped)
}

fn header(s: &Session, project: &str, d: &Doc, level: Level) -> String {
    let mut h = String::new();
    h.push_str(&format!(
        "# 上下文交接 · {}\n\n",
        Path::new(project)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    h.push_str(&format!(
        "- 来源：{} 会话 `{}`（{}）\n",
        s.client.label(),
        s.meta.id,
        s.title()
    ));
    h.push_str(&format!(
        "- 时间：{} → {}，共 {} 条消息、{} 次工具调用\n",
        local(s.meta.first_ts),
        local(s.meta.last_ts),
        s.meta.msgs,
        s.meta.tools
    ));
    let nc = d.compactions().count();
    if nc > 0 {
        h.push_str(&format!("- 原会话已被 {} 原生压缩 {nc} 次\n", s.client.label()));
    }
    h.push_str(&format!("- 项目目录：`{project}`\n"));
    if s.client == Client::OpenCode && s.path.is_some() {
        h.push_str(&format!(
            "- 原始会话：可用 `opencode session export {}` 查看（需要细节时）\n",
            s.meta.id
        ));
    } else {
        let src = s
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| archive_file(s.client, &s.meta.id).display().to_string());
        h.push_str(&format!("- 原始会话：`{src}`（需要细节时可以直接读取）\n"));
    }
    h.push_str(&format!("- 压缩级别：{}（teri 生成）\n\n", level.label()));
    h
}

fn native_block(c: Client, d: &Doc, max_tokens: u64) -> Option<String> {
    let e = d.last_summary()?;
    let when = e.ts.map(local).unwrap_or_default();
    let mut t = e.text.trim().to_string();
    // budget in characters, roughly: cut by bytes proportional to the estimate
    let est = est_tokens(&t).max(1);
    if est > max_tokens {
        let keep = (t.len() as u64 * max_tokens / est) as usize;
        t = trunc(&t, keep);
    }
    Some(format!("## {} 自己写的压缩摘要（{when}）\n\n{t}\n\n", c.label()))
}

pub fn source_tokens(s: &Session, d: &Doc) -> u64 {
    if s.meta.ctx > 0 {
        return s.meta.ctx;
    }
    let st = d.live_start();
    d.evs.iter().skip(st).map(|e| e.tokens).sum()
}

pub fn build(s: &Session, project: &str, level: Level) -> R<Pack> {
    let d = context::load(s)?;
    build_from(s, project, level, &d)
}

/// Token budget for `level` when the pack goes to `target`: the level's own budget, capped
/// at `TERI_PACK_PCT` (default 15) percent of the target's context window.
pub fn budget_for(level: Level, target: Option<Client>) -> u64 {
    let Some(t) = target else { return level.budget() };
    let pct: u64 = std::env::var("TERI_PACK_PCT")
        .ok()
        .and_then(|s| s.trim().trim_end_matches('%').parse().ok())
        .filter(|p| (1..=90).contains(p))
        .unwrap_or(15);
    let reported = (t == Client::Codex).then_some(258_400);
    let win = context::window_for(t, reported, 0);
    level.budget().min(win * pct / 100).max(4_000)
}

pub fn build_from(s: &Session, project: &str, level: Level, d: &Doc) -> R<Pack> {
    build_for(s, project, level, d, None)
}

pub fn build_for(s: &Session, project: &str, level: Level, d: &Doc, target: Option<Client>) -> R<Pack> {
    let budget_all = budget_for(level, target);
    let pins = pins::for_session(&s.key());
    let pin_md = pins::md(&pins, s.client.label());
    let mut o = header(s, project, d, level);
    let native = d.last_summary().is_some();
    match level {
        Level::Brief => {
            let budget = budget_all.saturating_sub(est_tokens(&pin_md) + 600);
            let (from, nb) = match native_block(s.client, d, budget * 2 / 5) {
                Some(b) => (d.live_start() + 1, b),
                None => (0, String::new()),
            };
            let rest = budget.saturating_sub(est_tokens(&nb));
            let (body, dropped) = fit(&entries(s.client, d, from), rest, if from == 0 { 2 } else { 0 });
            o.push_str(&pin_md);
            o.push_str(&nb);
            o.push_str(&format!(
                "## {}\n\n> 工具输出已去掉（报错保留），工具调用只留一行{}。\n",
                if from > 0 { "压缩之后的对话" } else { "对话" },
                if dropped > 0 {
                    format!("，省略 {dropped} 条")
                } else {
                    String::new()
                }
            ));
            o.push_str(&body);
        }
        Level::State => {
            let st = context::state(d);
            o.push_str(&pin_md);
            o.push_str("## 当前状态（teri 从工具调用里提取）\n\n");
            o.push_str(&context::state_md(&st, git_summary(project)));
            if let Some(b) = native_block(s.client, d, 4_000) {
                o.push_str(&b);
            }
            let used = est_tokens(&o);
            let rest = budget_all.saturating_sub(used).max(2_000);
            let (body, _) = fit(&entries(s.client, d, d.live_start()), rest, 0);
            o.push_str("## 最近几轮\n");
            o.push_str(&body);
        }
        Level::Ai => {
            let ai = ai_summary(s, project, d)?;
            let st = context::state(d);
            o.push_str(&pin_md);
            o.push_str(&format!("## 交接摘要（{} 生成）\n\n{}\n\n", ai.0.label(), ai.1.trim()));
            if !st.files.is_empty() || !st.todos.is_empty() {
                let lean = context::State {
                    goal: vec![],
                    last_ask: None,
                    todos: st.todos,
                    files: st.files,
                    commands: vec![],
                    errors: vec![],
                };
                o.push_str("## 附：待办与改动过的文件\n\n");
                o.push_str(&context::state_md(&lean, git_summary(project)));
            }
            let (body, _) = fit(&entries(s.client, d, d.live_start()), 2_500, 0);
            o.push_str("## 最后几轮原文\n");
            o.push_str(&body);
        }
    }
    let (text, n) = redact(&o);
    Ok(Pack {
        level,
        tokens: est_tokens(&text),
        text,
        redactions: n,
        native_summary: native,
        source_tokens: source_tokens(s, d),
    })
}

// ---------------------------------------------------------------- packs on disk

pub fn packs_dir() -> PathBuf {
    data_dir().join("packs")
}

pub fn write(s: &Session, p: &Pack) -> R<PathBuf> {
    let tag = match p.level {
        Level::Brief => "l1",
        Level::State => "l2",
        Level::Ai => "l3",
    };
    let path = packs_dir().join(format!(
        "{}-{}-{}-{tag}.md",
        compact_stamp(now_ms()),
        s.client.key(),
        s.short_id()
    ));
    mkdir_private(&packs_dir()).ctx("create packs dir")?;
    atomic_write(&path, p.text.as_bytes()).ctx("write pack")?;
    Ok(path)
}

/// One handoff pack for several sessions: each gets its structured state (L2) and its last
/// turns, oldest session first, inside one shared budget. Returns the text and its path.
pub fn build_merged(list: &[Session], project: &str, target: Option<Client>) -> R<(String, PathBuf)> {
    if list.len() < 2 {
        return Err("至少要选两个会话".into());
    }
    let mut list = list.to_vec();
    list.sort_by_key(|s| s.meta.last_ts);
    let per = (budget_for(Level::State, target) * 2 / list.len() as u64).max(3_000);
    let name = Path::new(project)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut o = format!(
        "# 多会话合并交接 · {}\n\n",
        if name.is_empty() { project } else { &name }
    );
    o.push_str(&format!(
        "- 合并了 {} 个会话（按时间先后）；每个会话的原始文件路径都在下面，需要细节时可以直接读取\n- 项目目录：`{project}`\n",
        list.len()
    ));
    if let Some(g) = git_summary(project) {
        o.push_str(&format!("- Git：{}\n", one_line(&g, 300)));
    }
    o.push('\n');
    for (i, s) in list.iter().enumerate() {
        let d = context::load(s)?;
        let pins = pins::for_session(&s.key());
        let mut part = format!(
            "## {}. {} · {}（{}）\n\n- 会话：{} `{}`，{} 条消息，最后更新 {}\n",
            i + 1,
            s.client.label(),
            one_line(&s.title(), 80),
            s.short_id(),
            s.client.label(),
            s.meta.id,
            s.meta.msgs,
            local(s.meta.last_ts)
        );
        if let Some(p) = &s.path {
            part.push_str(&format!("- 原始会话：`{}`\n", p.display()));
        }
        part.push('\n');
        part.push_str(&pins::md(&pins, s.client.label()));
        part.push_str(&context::state_md(&context::state(&d), None));
        let rest = per.saturating_sub(est_tokens(&part)).max(1_000);
        let (body, _) = fit(&entries(s.client, &d, d.live_start()), rest, 0);
        part.push_str("### 最后几轮\n");
        part.push_str(&body);
        o.push_str(&part);
        o.push('\n');
    }
    let (text, _) = redact(&o);
    let path = packs_dir().join(format!("{}-merged-{}.md", compact_stamp(now_ms()), list.len()));
    mkdir_private(&packs_dir()).ctx("create packs dir")?;
    atomic_write(&path, text.as_bytes()).ctx("write pack")?;
    Ok((text, path))
}

// ---------------------------------------------------------------- compaction prompt

pub const DEFAULT_PROMPT: &str = "\
你在为一段编程会话写交接摘要，读者是要无缝接手的另一个模型（或压缩后的你自己）。

请按下面的结构写，用 Markdown：
1. 目标与范围：用户真正要做成什么，有哪些明确的约束和偏好。
2. 已完成：做成了什么，怎么验证的。
3. 关键决定：选了什么方案、为什么，以及否掉了什么。
4. 当前状态：改过哪些文件（写全路径）、跑过哪些命令和测试，结果如何。
5. 没解决的问题：仍然存在的报错、疑点和风险，原样保留关键报错信息。
6. 下一步：接下来具体要做的事，按顺序。

要求：保留所有具体的文件路径、命令、函数名、配置项、数值和链接；用户钉住的内容必须原样保留；
不寒暄，不编造，不确定的地方注明“待确认”；控制在 1500 字以内。
";

pub fn prompt_path() -> PathBuf {
    data_dir().join("compact-prompt.md")
}

/// The user's compaction prompt (written with the default the first time).
pub fn prompt() -> String {
    let p = prompt_path();
    if let Ok(t) = fs::read_to_string(&p) {
        if !t.trim().is_empty() {
            return t;
        }
    }
    let _ = mkdir_private(&data_dir());
    let _ = atomic_write(&p, DEFAULT_PROMPT.as_bytes());
    DEFAULT_PROMPT.to_string()
}

// ---------------------------------------------------------------- model summary

fn on_path(bin: &str) -> bool {
    if bin.contains('/') {
        return Path::new(bin).exists();
    }
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

/// Which client writes model summaries: TERI_SUMMARIZER, else the session's own client
/// when it can run headless, else whichever of claude / codex is installed.
pub fn summarizer(from: Client) -> Option<Client> {
    if let Ok(v) = std::env::var("TERI_SUMMARIZER") {
        return CLIENTS.into_iter().find(|c| c.key() == v.trim());
    }
    let mut order = vec![from, Client::Claude, Client::Codex];
    order.retain(|c| *c != Client::OpenCode);
    order.into_iter().find(|c| on_path(&c.bin()))
}

fn cache_file(s: &Session) -> PathBuf {
    data_dir()
        .join("summaries")
        .join(format!("{}-{}-{}.md", s.client.key(), s.meta.id, s.size))
}

pub fn cached_ai(s: &Session) -> Option<String> {
    fs::read_to_string(cache_file(s)).ok()
}

/// Run the summarizer on an L1 view of the session (cached per session size).
pub fn ai_summary(s: &Session, project: &str, d: &Doc) -> R<(Client, String)> {
    let who = summarizer(s.client).ok_or("没找到 claude 或 codex，无法生成模型摘要")?;
    if let Some(t) = cached_ai(s) {
        return Ok((who, t));
    }
    let mut src = build_from(s, project, Level::Brief, d)?.text;
    // a richer view than L1 for the model: up to ~60k tokens
    if est_tokens(&src) < 60_000 {
        let (body, _) = fit(&entries(s.client, d, 0), 60_000, 2);
        if est_tokens(&body) > est_tokens(&src) {
            src = format!(
                "{}\n## 完整对话（压缩版）\n{body}",
                native_block(s.client, d, 20_000).unwrap_or_default()
            );
        }
    }
    let input = format!(
        "{}\n\n只输出摘要本身，不要调用任何工具。\n\n<transcript>\n{}\n</transcript>\n",
        prompt(),
        redact(&src).0
    );
    let out = ask_model(who, &input)?;
    if out.trim().len() < 40 {
        return Err(format!("{} 返回的摘要太短：{}", who.label(), one_line(&out, 120)));
    }
    let cf = cache_file(s);
    if let Some(dir) = cf.parent() {
        let _ = mkdir_private(dir);
    }
    let _ = atomic_write(&cf, out.as_bytes());
    Ok((who, out))
}

/// One headless, tool-less, unsaved call to `who` with `input` on stdin.
pub fn ask_model(who: Client, input: &str) -> R<String> {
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
            let f = work.join(format!("summary-{}.txt", std::process::id()));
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
        Client::OpenCode => return Err("OpenCode 不能用来生成摘要".into()),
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_keeps_first_and_last() {
        let e: Vec<(bool, String)> = (0..50)
            .map(|i| (i % 5 == 0, format!("\n### m{i}\n\n{}\n", "x".repeat(400))))
            .collect();
        let (b, dropped) = fit(&e, 2_000, 2);
        assert!(b.contains("### m0\n"));
        assert!(b.contains("### m5\n"));
        assert!(b.contains("### m49\n"));
        assert!(dropped > 0);
        assert!(est_tokens(&b) < 2_300);
    }
}
