//! `teri hook <event> --client <c>`: what the compaction hooks run.
//!
//! - pre-compact: archive the full transcript, write an L2 pack as a checkpoint and log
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
    let p = v["transcript_path"].as_str().ok_or("钩子输入里没有 transcript_path")?;
    session_at(c, &expand(p))
}

fn pre_compact(c: Client, v: &Value) -> R<()> {
    let trigger = v["trigger"].as_str().unwrap_or("");
    let extra = v["custom_instructions"].as_str().unwrap_or("").trim().to_string();
    let key = format!("{}:{}", c.key(), v["session_id"].as_str().unwrap_or(""));
    // instructions first: if anything below fails, the client still gets them
    if c == Client::Claude {
        let mut out = pack::prompt();
        if !extra.is_empty() {
            out.push_str(&format!("\n用户这次额外要求：{extra}\n"));
        }
        let pins = pins::for_session(&key);
        if !pins.is_empty() {
            out.push_str("\n下面是用户钉住的内容，摘要里必须原样保留：\n\n");
            out.push_str(&pins::md(&pins, c.label()));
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
    let d = context::load(&s)?;
    let p = pack::build_from(&s, &project, pack::Level::State, &d)?;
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
        o.push_str(&context::state_md(&lean, None));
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
