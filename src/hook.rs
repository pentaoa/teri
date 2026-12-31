//! `teri hook <event> --client <c>`: what the compaction hooks run.
//!
//! - pre-compact: archive the full transcript, write a handoff pack as a checkpoint and log
//!   the event. For Claude, stdout becomes the compaction instructions, so print teri's
//!   compaction prompt plus pinned messages.
//! - session-start (source = compact): re-inject pinned messages and the structured
//!   state (todos, files changed) so they survive the summary.
//!
//! A hook must never break the client: every failure is logged and the exit code is 0.
use crate::context;
use crate::model::*;
use crate::pack;
use crate::pins;
use crate::util::*;
use serde_json::{json, Value};
use std::io::{Read, Write};

pub fn run(event: &str, client: &str) -> R<()> {
    let mut input = String::new();
    let _ = std::io::stdin().take(1 << 20).read_to_string(&mut input);
    let v: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
    let c = CLIENTS
        .into_iter()
        .find(|c| c.key() == client)
        .unwrap_or(Client::Claude);
    if c.read_only() {
        return Ok(());
    }
    let res = match event {
        "pre-compact" => pre_compact(c, &v),
        "session-start" => session_start(c, &v),
        _ => Err(format!("未知钩子 {event}")),
    };
    if let Err(e) = &res {
        log(json!({"event": event, "client": c.key(), "error": e}));
    }
    Ok(())
}

fn log(mut v: Value) {
    v["ts"] = json!(now_ms());
    let p = data_dir().join("events.jsonl");
    let _ = mkdir_private(&data_dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{v}");
    }
}

fn session_of(c: Client, v: &Value) -> R<Session> {
    if c == Client::OpenCode {
        let id = v["session_id"].as_str().ok_or("钩子输入里没有 session_id")?;
        return crate::opencode::scan()
            .into_iter()
            .find(|s| s.meta.id == id)
            .ok_or_else(|| format!("OpenCode 里没有会话 {id}"));
    }
    let p = v["transcript_path"].as_str().ok_or("钩子输入里没有 transcript_path")?;
    session_at(c, &expand(p))
}

fn pre_compact(c: Client, v: &Value) -> R<()> {
    let trigger = v["trigger"].as_str().unwrap_or("");
    let extra = v["custom_instructions"].as_str().unwrap_or("").trim().to_string();
    let key = format!("{}:{}", c.key(), v["session_id"].as_str().unwrap_or(""));
    // instructions first: if anything below fails, the client still gets them.
    // Claude reads PreCompact stdout as compaction instructions; teri's OpenCode plugin adds
    // it to the summarizer's system prompt. Codex ignores it (it uses compact_prompt_file).
    if c != Client::Codex {
        let mut out = pack::prompt();
        if !extra.is_empty() {
            out.push_str(&format!("\n用户这次额外要求：{extra}\n"));
        }
        let pins = pins::for_session(&key);
        if !pins.is_empty() {
            out.push_str("\n下面是用户钉住的内容，摘要里必须原样保留：\n\n");
            out.push_str(&pins::md(&pins, c.label()));
        }
        if c == Client::OpenCode {
            // no SessionStart(compact) in OpenCode: carry the working state into the summary
            if let Ok(s) = session_of(c, v) {
                if let Ok(d) = context::load(&s) {
                    let st = context::state(&d);
                    if !st.todos.is_empty() || !st.files.is_empty() {
                        out.push_str("\n摘要里请保留下面这些工作状态（teri 从工具调用里提取）：\n\n");
                        let lean = context::State {
                            goal: vec![],
                            last_ask: None,
                            todos: st.todos,
                            files: st.files.into_iter().take(25).collect(),
                            commands: vec![],
                            errors: vec![],
                        };
                        out.push_str(&context::state_md(&lean));
                    }
                }
            }
        }
        let out: String = out.chars().take(9_500).collect();
        print!("{out}");
        let _ = std::io::stdout().flush();
    }
    let s = session_of(c, v)?;
    let mut cur = s.clone();
    cur.arch = Arch::Stale;
    let archived = archive(&cur).is_ok();
    let project = if s.meta.cwd.is_empty() {
        v["cwd"].as_str().unwrap_or(".").to_string()
    } else {
        s.meta.cwd.clone()
    };
    let d = pack::load(&s)?;
    let p = pack::build_from(&s, &project, &d, None);
    let path = pack::write(&s, &p)?;
    log(json!({
        "event": "pre-compact",
        "client": c.key(),
        "session": s.meta.id,
        "trigger": trigger,
        "ctx": d.usage.map(|u| u.ctx),
        "archived": archived,
        "pack": path.display().to_string(),
    }));
    Ok(())
}

/// Text re-injected after a compaction (empty when there is nothing worth adding).
pub fn reinject(s: &Session, d: &context::Doc) -> String {
    let pins = pins::for_session(&s.key());
    let st = context::state(d);
    let mut o = String::new();
    o.push_str(&pins::md(&pins, s.client.label()));
    if !st.todos.is_empty() || !st.files.is_empty() {
        let lean = context::State {
            goal: st.goal.into_iter().take(1).map(|g| trunc(&g, 600)).collect(),
            last_ask: None,
            todos: st.todos,
            files: st.files.into_iter().take(25).collect(),
            commands: vec![],
            errors: vec![],
        };
        o.push_str("## 压缩前的工作状态（teri 提取）\n\n");
        o.push_str(&context::state_md(&lean));
    }
    if o.is_empty() {
        return o;
    }
    let o = format!("以下内容由 teri 在上下文压缩后补回，供继续工作时参考。\n\n{o}");
    o.chars().take(6_000).collect()
}

fn session_start(c: Client, v: &Value) -> R<()> {
    if v["source"].as_str() != Some("compact") {
        return Ok(());
    }
    let s = session_of(c, v)?;
    let d = context::load(&s)?;
    let text = reinject(&s, &d);
    log(json!({"event": "session-start", "client": c.key(), "session": s.meta.id, "bytes": text.len()}));
    if text.is_empty() {
        return Ok(());
    }
    let out = json!({"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": text}});
    print!("{out}");
    let _ = std::io::stdout().flush();
    Ok(())
}

/// `teri statusline`: Claude Code runs this with session JSON on stdin and shows the
/// first line of stdout under the prompt. Uses the native `context_window` fields.
pub fn statusline() -> R<()> {
    let mut input = String::new();
    let _ = std::io::stdin().take(1 << 20).read_to_string(&mut input);
    let v: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
    let cw = &v["context_window"];
    let used = cw["total_input_tokens"].as_u64().unwrap_or(0);
    let win = cw["context_window_size"].as_u64().unwrap_or(0);
    // used_percentage is measured against the auto-compact point, which is what matters here
    let pct = cw["used_percentage"]
        .as_f64()
        .map(|p| p.round() as u64)
        .or_else(|| (win > 0).then(|| used * 100 / win))
        .unwrap_or(0)
        .min(100);
    let warn: u64 = std::env::var("TERI_STATUSLINE_WARN")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(80);
    let compactions = v["transcript_path"]
        .as_str()
        .and_then(|p| std::fs::read(expand(p)).ok())
        .map(|b| count(&b, b"\"subtype\":\"compact_boundary\""))
        .unwrap_or(0);
    let color = if pct >= warn {
        "31"
    } else if pct >= 60 {
        "33"
    } else {
        "32"
    };
    let cells = 8usize;
    let full = ((pct as usize * cells) + 50) / 100;
    let bar: String = "▰".repeat(full.min(cells)) + &"▱".repeat(cells - full.min(cells));
    let mut out = format!("\x1b[{color}m{bar} {pct}%\x1b[0m");
    if win > 0 {
        out.push_str(&format!(" \x1b[2m{}/{}\x1b[0m", human_tokens(used), human_tokens(win)));
    }
    if compactions > 0 {
        out.push_str(&format!(" \x1b[35m⟳{compactions}\x1b[0m"));
    }
    if pct >= warn {
        out.push_str(" \x1b[33m快到压缩点了：可以在 teri 里按 z 交接，或 p 钉住要保留的内容\x1b[0m");
    }
    println!("{out}");
    Ok(())
}

fn count(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len()).filter(|w| *w == needle).count()
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts() {
        assert_eq!(
            super::count(b"a\"compact_boundary\"b\"compact_boundary\"", b"\"compact_boundary\""),
            2
        );
    }
}
