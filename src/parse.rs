//! Provider-specific readers that turn one native log line into a normalized event.
//! The raw line is always kept verbatim (after redaction); this only derives
//! searchable text and coarse role/kind classification.
#![allow(dead_code)]
use crate::util::{parse_ts, trunc};
use serde_json::Value;

pub struct Parsed {
    pub ts: Option<i64>,
    pub pos: Option<i64>,
    pub role: String,
    pub kind: String,
    pub text: String,
    pub uuid: Option<String>,
    pub turn: Option<String>,
    pub cwd: Option<String>,
    pub session_id: Option<String>,
    pub version: Option<String>,
    pub branch: Option<String>,
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub msg: usize,
    pub tool: usize,
    pub args: usize,
}
pub const INDEX: Limits = Limits {
    msg: 32_000,
    tool: 4_000,
    args: 2_000,
};
pub const FULL: Limits = Limits {
    msg: usize::MAX,
    tool: usize::MAX,
    args: usize::MAX,
};

fn s(v: &Value) -> Option<String> {
    v.as_str().map(|x| x.to_string())
}

fn blank(role: &str, kind: &str) -> Parsed {
    Parsed {
        ts: None,
        pos: None,
        role: role.into(),
        kind: kind.into(),
        text: String::new(),
        uuid: None,
        turn: None,
        cwd: None,
        session_id: None,
        version: None,
        branch: None,
    }
}

pub fn invalid() -> Parsed {
    blank("system", "invalid")
}

fn content_text(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(|t| t.as_str()).or_else(|| b.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub fn is_context_text(t: &str) -> bool {
    let t = t.trim_start();
    [
        "<environment_context>",
        "<user_instructions>",
        "# AGENTS.md",
        "<permissions",
        "<INSTRUCTIONS>",
        "<system-reminder>",
        "<command-name>",
        "<local-command-stdout>",
        "<local-command-caveat>",
        "<developer",
        "<turn_aborted>",
        "<user_shell_command>",
        "<command-message>",
        "Caveat:",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

/// "自动压缩，压缩前 352k tokens"
pub fn compact_mark_text(trigger: Option<&str>, pre: Option<u64>) -> String {
    let t = match trigger {
        Some("manual") => "手动压缩",
        Some("auto") => "自动压缩",
        Some(x) if !x.is_empty() => x,
        _ => "压缩",
    };
    match pre {
        Some(n) => format!("{t}，压缩前 {} tokens", crate::util::human_tokens(n)),
        None => t.to_string(),
    }
}

pub fn parse(client: &str, v: &Value, lim: Limits) -> Parsed {
    match client {
        "claude" => claude(v, lim),
        "opencode" | "gemini" => opencode(v, lim),
        "antigravity" => crate::antigravity::events(v)
            .iter()
            .map(|ev| opencode(ev, lim))
            .find(|p| !p.text.trim().is_empty())
            .unwrap_or_else(|| blank("system", "meta")),
        _ => codex(v, lim),
    }
}

pub fn claude(v: &Value, lim: Limits) -> Parsed {
    let t = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let mut p = match t {
        "user" if v["isCompactSummary"].as_bool() == Some(true) => {
            let mut p = blank("system", "compaction");
            p.text = content_text(&v["message"]["content"]);
            p
        }
        "system" if v["subtype"] == "compact_boundary" => {
            let m = &v["compactMetadata"];
            let mut p = blank("system", "compact_mark");
            p.text = compact_mark_text(m["trigger"].as_str(), m["preTokens"].as_u64());
            p
        }
        "user" | "assistant" => {
            let msg = &v["message"];
            let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or(t).to_string();
            let mut texts: Vec<String> = vec![];
            let (mut tr, mut tu, mut tx, mut th) = (false, false, false, false);
            match &msg["content"] {
                Value::String(x) => {
                    texts.push(x.clone());
                    tx = true;
                }
                Value::Array(blocks) => {
                    for b in blocks {
                        match b.get("type").and_then(|x| x.as_str()).unwrap_or("") {
                            "text" => {
                                if let Some(x) = b["text"].as_str() {
                                    texts.push(x.to_string());
                                    tx = true;
                                }
                            }
                            "tool_use" => {
                                tu = true;
                                let name = b["name"].as_str().unwrap_or("tool");
                                texts.push(format!(
                                    "[tool_use {name}] {}",
                                    trunc(&b["input"].to_string(), lim.args)
                                ));
                            }
                            "tool_result" => {
                                tr = true;
                                texts.push(trunc(&content_text(&b["content"]), lim.tool));
                            }
                            "thinking" => {
                                th = true;
                                if let Some(x) = b["thinking"].as_str() {
                                    texts.push(trunc(x, lim.tool));
                                }
                            }
                            "image" => texts.push("[image attachment]".into()),
                            "document" => texts.push("[document attachment]".into()),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            let mut kind = if tr {
                "tool_result"
            } else if tu {
                "tool_call"
            } else if tx {
                "message"
            } else if th {
                "reasoning"
            } else {
                "meta"
            };
            let mut text = texts.join("\n");
            if kind == "message" && (v.get("isMeta").and_then(|x| x.as_bool()) == Some(true) || is_context_text(&text))
            {
                kind = "context";
            }
            if v.get("isSidechain").and_then(|x| x.as_bool()) == Some(true) && kind == "message" {
                kind = "sidechain";
            }
            if kind == "message" {
                text = trunc(&text, lim.msg);
            }
            let role = if kind == "tool_result" {
                "tool".to_string()
            } else {
                role
            };
            let mut p = blank(&role, kind);
            p.text = text;
            p
        }
        "summary" => {
            let mut p = blank("system", "summary");
            p.text = v["summary"].as_str().unwrap_or("").to_string();
            p
        }
        _ => blank("system", "meta"),
    };
    p.ts = v.get("timestamp").and_then(|x| x.as_str()).and_then(parse_ts);
    p.uuid = s(&v["uuid"]);
    p.cwd = s(&v["cwd"]);
    p.session_id = s(&v["sessionId"]);
    p.version = s(&v["version"]);
    p.branch = s(&v["gitBranch"]);
    p.turn = s(&v["promptId"]);
    p
}

pub fn codex(v: &Value, lim: Limits) -> Parsed {
    let t = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let pl = &v["payload"];
    let pt = pl.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let mut p = match t {
        "session_meta" => {
            let mut p = blank("system", "meta");
            p.cwd = s(&pl["cwd"]);
            p.session_id = s(&pl["id"]);
            p.version = s(&pl["cli_version"]);
            p.branch = s(&pl["git"]["branch"]);
            p
        }
        "turn_context" => {
            let mut p = blank("system", "meta");
            p.cwd = s(&pl["cwd"]);
            p
        }
        "response_item" => match pt {
            "message" => {
                let role = pl["role"].as_str().unwrap_or("assistant").to_string();
                let text = content_text(&pl["content"]);
                let ctx = role == "developer" || role == "system" || is_context_text(&text);
                let mut p = blank(&role, if ctx { "context" } else { "message" });
                p.text = trunc(&text, if ctx { lim.tool } else { lim.msg });
                p
            }
            "reasoning" => {
                let mut p = blank("assistant", "reasoning");
                p.text = trunc(&content_text(&pl["summary"]), lim.tool);
                p
            }
            x if x.ends_with("_output") => {
                let o = &pl["output"];
                let txt = match o {
                    Value::String(s) => s.clone(),
                    Value::Array(_) => content_text(o),
                    Value::Object(_) => o.get("content").map(content_text).unwrap_or_else(|| o.to_string()),
                    _ => String::new(),
                };
                let mut p = blank("tool", "tool_result");
                p.text = trunc(&txt, lim.tool);
                p
            }
            x if x.ends_with("_call") => {
                let name = pl["name"].as_str().unwrap_or(x);
                let args = pl
                    .get("arguments")
                    .or_else(|| pl.get("input"))
                    .or_else(|| pl.get("action"))
                    .map(|a| a.as_str().map(|s| s.to_string()).unwrap_or_else(|| a.to_string()))
                    .unwrap_or_default();
                let mut p = blank("assistant", "tool_call");
                p.text = format!("[{name}] {}", trunc(&args, lim.args));
                p
            }
            _ => blank("system", "meta"),
        },
        "compacted" => {
            let mut p = blank("system", "compaction");
            p.text = pl["message"].as_str().unwrap_or("").to_string();
            if p.text.trim().is_empty() {
                p.text = "（Codex 远端压缩：摘要已加密，这里没有可读的文字）".into();
            }
            p
        }
        "event_msg" => {
            if pt.contains("goal") {
                let mut p = blank("system", "provider_state");
                p.text = trunc(&pl.to_string(), lim.tool);
                p
            } else {
                blank("system", "event")
            }
        }
        _ => blank("system", "meta"),
    };
    p.ts = v.get("timestamp").and_then(|x| x.as_str()).and_then(parse_ts);
    p.pos = v.get("ordinal").and_then(|x| x.as_i64());
    p.turn = s(&pl["turn_id"]);
    p
}

/// One line of teri's OpenCode JSONL (see `opencode.rs`).
pub fn opencode(v: &Value, lim: Limits) -> Parsed {
    match v["kind"].as_str().unwrap_or("") {
        "session" => {
            let mut p = blank("system", "meta");
            p.session_id = s(&v["info"]["id"]);
            p.cwd = s(&v["info"]["location"]["directory"]);
            p.ts = v["info"]["time"]["created"].as_i64();
            p
        }
        "message" => {
            let m = &v["message"];
            let ty = m["type"].as_str().unwrap_or("");
            let text = m["text"].as_str().unwrap_or("").to_string();
            let mut p = match ty {
                "user" if !is_context_text(&text) => {
                    let mut p = blank("user", "message");
                    p.text = trunc(&text, lim.msg);
                    p
                }
                "compaction" if m["status"] == "completed" => {
                    let mut p = blank("system", "compaction");
                    p.text = m["summary"].as_str().unwrap_or("").to_string();
                    p
                }
                "user" | "synthetic" | "system" => {
                    let mut p = blank(if ty == "user" { "user" } else { "system" }, "context");
                    p.text = trunc(&text, lim.tool);
                    p
                }
                _ => blank("system", "meta"),
            };
            p.uuid = s(&m["id"]);
            p.ts = m["time"]["created"].as_i64();
            p
        }
        "part" => {
            let pt = &v["part"];
            let mut p = match pt["type"].as_str().unwrap_or("") {
                "text" => {
                    let mut p = blank("assistant", "message");
                    p.text = trunc(pt["text"].as_str().unwrap_or(""), lim.msg);
                    p
                }
                "reasoning" => {
                    let mut p = blank("assistant", "reasoning");
                    p.text = trunc(pt["text"].as_str().unwrap_or(""), lim.tool);
                    p
                }
                "tool" => {
                    let name = pt["name"].as_str().unwrap_or("tool");
                    let input = &pt["state"]["input"];
                    let mut p = blank("assistant", "tool_call");
                    p.text = match input["command"].as_str() {
                        Some(c) => format!("[{name}] $ {}", trunc(c, lim.args)),
                        None => format!("[{name}] {}", trunc(&input.to_string(), lim.args)),
                    };
                    p
                }
                _ => blank("system", "meta"),
            };
            p.ts = v["time"].as_i64();
            p
        }
        "tool_output" => {
            let mut p = blank("tool", "tool_result");
            p.text = trunc(v["text"].as_str().unwrap_or(""), lim.tool);
            p.ts = v["time"].as_i64();
            p
        }
        _ => blank("system", "meta"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codex_message() {
        let v: Value = serde_json::from_str(r#"{"timestamp":"2026-12-02T08:17:00.000Z","ordinal":7,"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"跑一下 CASA 基准测试"}]}}"#).unwrap();
        let p = codex(&v, INDEX);
        assert_eq!((p.role.as_str(), p.kind.as_str(), p.pos), ("user", "message", Some(7)));
        assert!(p.text.contains("CASA"));
    }
    #[test]
    fn opencode_lines() {
        let v: Value =
            serde_json::from_str(r#"{"kind":"part","message_id":"m","time":5,"part":{"type":"text","text":"好了"}}"#)
                .unwrap();
        let p = opencode(&v, INDEX);
        assert_eq!(
            (p.role.as_str(), p.kind.as_str(), p.ts),
            ("assistant", "message", Some(5))
        );
        let v: Value = serde_json::from_str(
            r#"{"kind":"message","message":{"id":"m","type":"user","text":"修一下","time":{"created":3}}}"#,
        )
        .unwrap();
        let p = opencode(&v, INDEX);
        assert_eq!(
            (p.role.as_str(), p.kind.as_str(), p.text.as_str()),
            ("user", "message", "修一下")
        );
    }
    #[test]
    fn claude_tool_result() {
        let v: Value = serde_json::from_str(r#"{"type":"user","uuid":"u1","cwd":"/p","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t","content":"ok"}]}}"#).unwrap();
        let p = claude(&v, INDEX);
        assert_eq!((p.role.as_str(), p.kind.as_str()), ("tool", "tool_result"));
        assert_eq!(p.cwd.as_deref(), Some("/p"));
    }
}
