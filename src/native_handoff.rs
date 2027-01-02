//! Native multi-turn handoff conversion for writable targets (Codex, Claude Code, OpenCode).
//!
//! Instead of writing an intermediate Markdown file and spending a turn asking the receiving
//! agent to read it, teri converts the selected high-fidelity dialogue directly into the
//! receiving client's native session format so it opens straight into native resume.
use crate::model::*;
use crate::ops::{chrono_like, native_dst, register_codex_thread};
use crate::pack::{Pack, Turn};
use crate::util::*;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::Command;

pub struct NativeHandoff {
    pub id: String,
    pub cmd: Command,
    pub turns: usize,
    pub path: Option<std::path::PathBuf>,
}

/// Clients whose local session storage can be written natively without leaving a pack file.
pub fn supports(target: Client) -> bool {
    matches!(target, Client::Codex | Client::Claude | Client::OpenCode)
}

/// Convert `pack.turns` into a native session for `to` and return the resume command.
pub fn create(to: Client, dir: &str, title: &str, pack: &Pack) -> R<NativeHandoff> {
    if pack.turns.is_empty() {
        return Err("没有可转换的对话轮次".into());
    }
    match to {
        Client::Codex => create_codex(dir, title, &pack.turns),
        Client::Claude => create_claude(dir, title, &pack.turns),
        Client::OpenCode => create_opencode(dir, title, &pack.turns),
        Client::Antigravity | Client::Gemini => Err(format!("{} 不支持原生会话写入", to.label())),
    }
}

fn codex_model_provider() -> String {
    if let Ok(p) = std::env::var("CODEX_MODEL_PROVIDER") {
        let p = p.trim();
        if !p.is_empty() {
            return p.to_owned();
        }
    }
    if let Ok(cfg) = fs::read_to_string(codex_home().join("config.toml")) {
        for line in cfg.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                break;
            }
            if let Some(rest) = line.strip_prefix("model_provider") {
                if let Some((_, val)) = rest.split_once('=') {
                    let v = val.trim().trim_matches('"').trim_matches('\'');
                    if !v.is_empty() {
                        return v.to_owned();
                    }
                }
            }
        }
    }
    "openai".into()
}

fn create_codex(dir: &str, title: &str, turns: &[Turn]) -> R<NativeHandoff> {
    let tid = uuid_v7();
    let dst = native_dst(Client::Codex, &tid, dir)?;
    create_codex_to(dir, title, turns, tid, dst, true)
}

fn create_codex_to(
    dir: &str,
    title: &str,
    turns: &[Turn],
    tid: String,
    dst: std::path::PathBuf,
    register: bool,
) -> R<NativeHandoff> {
    if dst.exists() {
        return Err(format!("{} 已存在", dst.display()));
    }
    let start_ms = turns.first().map(|t| t.ts).filter(|&t| t > 0).unwrap_or_else(now_ms);
    let provider = codex_model_provider();
    let mut lines = Vec::with_capacity(1 + turns.len() * 6);
    let mut ord = 0u64;

    lines.push(
        json!({
            "timestamp": chrono_like(start_ms),
            "ordinal": ord,
            "type": "session_meta",
            "payload": {
                "id": tid,
                "session_id": tid,
                "timestamp": chrono_like(start_ms),
                "cwd": dir,
                "originator": "codex_cli_rs",
                "cli_version": "0.180.0",
                "source": "cli",
                "model_provider": provider
            }
        })
        .to_string(),
    );
    ord += 1;

    let mut last_ms = start_ms;
    for t in turns {
        let u_ms = if t.ts > last_ms { t.ts } else { last_ms + 1_000 };
        let a_ms = u_ms + 1_000;
        last_ms = a_ms;
        let turn_id = uuid_v7();
        let u_ts = chrono_like(u_ms);
        let a_ts = chrono_like(a_ms);

        lines.push(
            json!({
                "timestamp": u_ts,
                "ordinal": ord,
                "type": "event_msg",
                "payload": {
                    "type": "task_started",
                    "turn_id": turn_id,
                    "root_turn_id": turn_id,
                    "started_at": u_ms / 1000,
                    "model_context_window": 258_400,
                    "collaboration_mode_kind": "default"
                }
            })
            .to_string(),
        );
        ord += 1;

        lines.push(
            json!({
                "timestamp": u_ts,
                "ordinal": ord,
                "type": "event_msg",
                "payload": {
                    "type": "user_message",
                    "message": t.user,
                    "images": [],
                    "local_images": []
                }
            })
            .to_string(),
        );
        ord += 1;

        lines.push(
            json!({
                "timestamp": u_ts,
                "ordinal": ord,
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "id": format!("msg_u_{turn_id}"),
                    "role": "user",
                    "content": [{"type": "input_text", "text": t.user}]
                }
            })
            .to_string(),
        );
        ord += 1;

        if !t.assistant.trim().is_empty() {
            lines.push(
                json!({
                    "timestamp": a_ts,
                    "ordinal": ord,
                    "type": "event_msg",
                    "payload": {
                        "type": "agent_message",
                        "message": t.assistant,
                        "phase": "final_answer"
                    }
                })
                .to_string(),
            );
            ord += 1;

            lines.push(
                json!({
                    "timestamp": a_ts,
                    "ordinal": ord,
                    "type": "response_item",
                    "payload": {
                        "type": "message",
                        "status": "completed",
                        "id": format!("msg_a_{turn_id}"),
                        "role": "assistant",
                        "content": [{"type": "output_text", "text": t.assistant}],
                        "phase": "final_answer"
                    }
                })
                .to_string(),
            );
            ord += 1;

            lines.push(
                json!({
                    "timestamp": a_ts,
                    "ordinal": ord,
                    "type": "event_msg",
                    "payload": {
                        "type": "task_complete",
                        "root_turn_id": turn_id,
                        "turn_id": turn_id,
                        "last_agent_message": t.assistant
                    }
                })
                .to_string(),
            );
            ord += 1;
        }
    }

    let body = lines.join("\n") + "\n";
    atomic_write(&dst, body.as_bytes()).ctx(format!("写入 {}", dst.display()))?;
    if register {
        register_codex_thread(&tid, title);
    }

    let mut cmd = Command::new(Client::Codex.bin());
    cmd.current_dir(dir).arg("resume").arg(&tid);
    Ok(NativeHandoff {
        id: tid,
        cmd,
        turns: turns.len(),
        path: Some(dst),
    })
}

fn create_claude(dir: &str, title: &str, turns: &[Turn]) -> R<NativeHandoff> {
    let sid = uuid_v4();
    let dst = native_dst(Client::Claude, &sid, dir)?;
    create_claude_to(dir, title, turns, sid, dst)
}

fn create_claude_to(dir: &str, title: &str, turns: &[Turn], sid: String, dst: std::path::PathBuf) -> R<NativeHandoff> {
    if dst.exists() {
        return Err(format!("{} 已存在", dst.display()));
    }
    let mut lines = Vec::with_capacity(1 + turns.len() * 2);
    if !title.trim().is_empty() {
        lines.push(
            json!({
                "type": "custom-title",
                "customTitle": title.trim(),
                "sessionId": sid
            })
            .to_string(),
        );
    }

    let mut parent: Option<String> = None;
    let mut last_ms = turns.first().map(|t| t.ts).filter(|&t| t > 0).unwrap_or_else(now_ms);
    for t in turns {
        let u_ms = if t.ts > last_ms { t.ts } else { last_ms + 1_000 };
        let a_ms = u_ms + 1_000;
        last_ms = a_ms;

        let u_uuid = uuid_v4();
        lines.push(
            json!({
                "parentUuid": parent,
                "isSidechain": false,
                "userType": "external",
                "cwd": dir,
                "sessionId": sid,
                "type": "user",
                "message": {
                    "role": "user",
                    "content": t.user
                },
                "uuid": u_uuid,
                "timestamp": chrono_like(u_ms)
            })
            .to_string(),
        );
        parent = Some(u_uuid);

        if !t.assistant.trim().is_empty() {
            let a_uuid = uuid_v4();
            lines.push(
                json!({
                    "parentUuid": parent,
                    "isSidechain": false,
                    "userType": "external",
                    "cwd": dir,
                    "sessionId": sid,
                    "type": "assistant",
                    "message": {
                        "id": format!("msg_{}", rand_hex(12)),
                        "type": "message",
                        "role": "assistant",
                        "content": [{"type": "text", "text": t.assistant}],
                        "stop_reason": "end_turn"
                    },
                    "uuid": a_uuid,
                    "timestamp": chrono_like(a_ms)
                })
                .to_string(),
            );
            parent = Some(a_uuid);
        }
    }

    let body = lines.join("\n") + "\n";
    atomic_write(&dst, body.as_bytes()).ctx(format!("写入 {}", dst.display()))?;

    let mut cmd = Command::new(Client::Claude.bin());
    cmd.current_dir(dir).arg("--resume").arg(&sid);
    Ok(NativeHandoff {
        id: sid,
        cmd,
        turns: turns.len(),
        path: Some(dst),
    })
}

fn oc_id(prefix: &str) -> String {
    // OpenCode IDs use a prefix plus 26 lowercase alphanumeric characters.
    let mut s = format!("{prefix}_{}", rand_hex(13));
    s.truncate(prefix.len() + 1 + 26);
    s
}

fn build_opencode_payload(sid: &str, dir: &str, title: &str, turns: &[Turn]) -> serde_json::Value {
    let start_ms = turns.first().map(|t| t.ts).filter(|&t| t > 0).unwrap_or_else(now_ms);
    let mut last_ms = start_ms;
    let mut msgs = Vec::with_capacity(turns.len() * 2);
    let zero_tokens = json!({
        "input": 0,
        "output": 0,
        "reasoning": 0,
        "cache": {"read": 0, "write": 0}
    });

    for t in turns {
        let u_ms = if t.ts > last_ms { t.ts } else { last_ms + 1_000 };
        let a_ms = u_ms + 1_000;
        last_ms = a_ms;
        let u_id = oc_id("msg");
        msgs.push(json!({
            "id": u_id,
            "type": "user",
            "text": t.user,
            "time": {"created": u_ms}
        }));
        if !t.assistant.trim().is_empty() {
            let a_id = oc_id("msg");
            msgs.push(json!({
                "id": a_id,
                "type": "assistant",
                "parentID": u_id,
                "agent": "build",
                "model": {"providerID": "openai", "id": "imported"},
                "content": [{"type": "text", "text": t.assistant}],
                "cost": 0,
                "tokens": zero_tokens,
                "time": {"created": a_ms, "completed": a_ms + 100}
            }));
        }
    }

    let mut info = serde_json::Map::new();
    info.insert("id".into(), json!(sid));
    info.insert("projectID".into(), json!("global"));
    if !title.trim().is_empty() {
        info.insert("title".into(), json!(title.trim()));
    }
    info.insert("cost".into(), json!(0));
    info.insert("tokens".into(), zero_tokens);
    info.insert("time".into(), json!({"created": start_ms, "updated": last_ms}));
    info.insert("location".into(), json!({"directory": dir}));

    json!({
        "info": info,
        "messages": msgs
    })
}

fn create_opencode(dir: &str, title: &str, turns: &[Turn]) -> R<NativeHandoff> {
    let sid = oc_id("ses");
    let payload = build_opencode_payload(&sid, dir, title, turns);
    let tmp_dir = data_dir().join("tmp");
    mkdir_private(&tmp_dir).ctx("create tmp")?;
    let tmp = tmp_dir.join(format!("{sid}.json"));
    atomic_write(&tmp, payload.to_string().as_bytes()).ctx("write opencode import")?;

    let mut import = Command::new(Client::OpenCode.bin());
    import
        .args(["--standalone", "session", "import"])
        .stdin(std::process::Stdio::null());
    if Path::new(dir).is_dir() {
        import.arg("--directory").arg(dir).current_dir(dir);
    }
    import.arg(&tmp);
    let out = import.output();
    let _ = fs::remove_file(&tmp);

    let out = out.map_err(|e| format!("无法运行 opencode：{e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("opencode 导入失败：{}", one_line(&err, 200)));
    }

    let mut cmd = Command::new(Client::OpenCode.bin());
    cmd.current_dir(dir).arg("--session").arg(&sid);
    Ok(NativeHandoff {
        id: sid,
        cmd,
        turns: turns.len(),
        path: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{from_reader, K};

    #[test]
    fn native_codex_and_claude_roundtrip_multi_turn_dialogue() {
        let tmp = std::env::temp_dir().join(format!("teri-native-handoff-{}", rand_hex(8)));
        let proj = tmp.join("proj");
        fs::create_dir_all(&proj).unwrap();

        let turns = vec![
            Turn {
                ts: 1_798_883_401_000,
                user: "Keep metric macro-F1 and split by subject.".into(),
                assistant: "Locked in macro-F1 and subject split.\n[⚙ 执行 3 次工具调用（涉及 eval.py）]".into(),
            },
            Turn {
                ts: 1_798_883_420_000,
                user: "Run ablation B next.".into(),
                assistant: "Ready to run ablation B.".into(),
            },
        ];
        let proj_str = proj.to_string_lossy().into_owned();

        let cx_id = uuid_v7();
        let cx_dst = tmp.join(format!("rollout-2027-01-02T00-00-00-{cx_id}.jsonl"));
        let cx = create_codex_to(&proj_str, "EEG Study", &turns, cx_id, cx_dst, false).unwrap();
        let cx_path = cx.path.as_ref().unwrap();
        let cx_doc = from_reader(
            Client::Codex,
            Box::new(std::io::BufReader::new(fs::File::open(cx_path).unwrap())),
        )
        .unwrap();
        let cx_users: Vec<_> = cx_doc
            .evs
            .iter()
            .filter(|e| e.k == K::User)
            .map(|e| e.text.as_str())
            .collect();
        let cx_assts: Vec<_> = cx_doc
            .evs
            .iter()
            .filter(|e| e.k == K::Assistant)
            .map(|e| e.text.as_str())
            .collect();
        assert_eq!(
            cx_users,
            ["Keep metric macro-F1 and split by subject.", "Run ablation B next."]
        );
        assert_eq!(cx_assts.len(), 2);
        assert!(cx_assts[0].contains("eval.py"));

        let cl_id = uuid_v4();
        let cl_dst = tmp.join(format!("{cl_id}.jsonl"));
        let cl = create_claude_to(&proj_str, "EEG Study", &turns, cl_id, cl_dst).unwrap();
        let cl_path = cl.path.as_ref().unwrap();
        let cl_doc = from_reader(
            Client::Claude,
            Box::new(std::io::BufReader::new(fs::File::open(cl_path).unwrap())),
        )
        .unwrap();
        let cl_users: Vec<_> = cl_doc
            .evs
            .iter()
            .filter(|e| e.k == K::User)
            .map(|e| e.text.as_str())
            .collect();
        let cl_assts: Vec<_> = cl_doc
            .evs
            .iter()
            .filter(|e| e.k == K::Assistant)
            .map(|e| e.text.as_str())
            .collect();
        assert_eq!(
            cl_users,
            ["Keep metric macro-F1 and split by subject.", "Run ablation B next."]
        );
        assert_eq!(cl_assts.len(), 2);
        let cl_raw = fs::read_to_string(cl_path).unwrap();
        assert!(cl_raw.contains(r#""customTitle":"EEG Study""#));

        let oc = build_opencode_payload("ses_0123456789abcdef0123456789", &proj_str, "EEG Study", &turns);
        assert_eq!(oc["info"]["title"], "EEG Study");
        assert_eq!(oc["messages"].as_array().unwrap().len(), 4);
        assert_eq!(oc["messages"][1]["agent"], "build");

        let _ = fs::remove_dir_all(&tmp);
    }
}
