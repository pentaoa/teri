//! Read-only Gemini CLI recordings. Replay the append-only log first: a rewind,
//! edit or checkpoint can replace messages already on disk, including tool output.
use crate::model::{Arch, Client, Meta, Registry, Session, Spent};
use crate::ops::{Msg, PREVIEW};
use crate::util::*;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub(crate) fn gemini_home() -> PathBuf {
    std::env::var_os("TERI_GEMINI_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("GEMINI_CLI_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(home)
                .join(".gemini")
        })
}

pub fn scan(cache: &mut HashMap<PathBuf, Cached>) -> Vec<Session> {
    scan_at(&gemini_home(), &Registry::load().unwrap_or_default(), cache)
}

fn project_hash(path: &str) -> String {
    format!("{:x}", Sha256::digest(path))
}

// Only keep metadata in the local index. Resolve the project again even
// when an unchanged recording acquires a new marker or registry entry.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Cached {
    modified: SystemTime,
    size: u64,
    hash: String,
    meta: Meta,
}

fn is_abs_workspace(p: &str) -> bool {
    let b = p.as_bytes();
    let win_drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    Path::new(p).is_absolute() || win_drive || (p.starts_with('/') && !p.starts_with("//"))
}

fn scan_at(base: &Path, reg: &Registry, cache: &mut HashMap<PathBuf, Cached>) -> Vec<Session> {
    let mut previous = std::mem::take(cache);
    let Ok(tmp) = fs::read_dir(base.join("tmp")) else {
        return vec![];
    };
    let mut roots = HashMap::new();
    for p in &reg.projects {
        roots.insert(project_hash(&p.path), p.path.clone());
    }
    if let Ok(Some(v)) = read_json::<Value>(&base.join("projects.json")) {
        if let Some(projects) = v["projects"].as_object() {
            for (path, key) in projects {
                if let Some(key) = key.as_str().filter(|_| is_abs_workspace(path)) {
                    roots.insert(key.to_string(), path.clone());
                    roots.insert(project_hash(path), path.clone());
                }
            }
        }
    }
    let mut dirs = vec![];
    for entry in tmp.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        let key = entry.file_name().to_string_lossy().into_owned();
        if let Ok(marker) = fs::read_to_string(entry.path().join(".project_root")) {
            let path = marker.trim();
            if is_abs_workspace(path) {
                roots.insert(key.clone(), path.to_string());
                roots.insert(project_hash(path), path.to_string());
            }
        }
        dirs.push((key, entry.path().join("chats")));
    }

    let mut sessions = HashMap::new();
    for (key, dir) in dirs {
        let Ok(files) = fs::read_dir(dir) else { continue };
        for file in files.flatten() {
            let path = file.path();
            let ext = path.extension().and_then(|s| s.to_str());
            if !matches!(ext, Some("jsonl" | "json")) || !file.file_name().to_string_lossy().starts_with("session-") {
                continue;
            }
            let Ok(md) = file.metadata() else { continue };
            if !md.is_file() {
                continue;
            }
            let Ok(modified) = md.modified() else { continue };
            let size = md.len();
            let cached = match previous.remove(&path) {
                Some(c) if c.modified == modified && c.size == size => c,
                _ => {
                    let Ok(chat) = Chat::load(&path) else { continue };
                    if chat.header["kind"] == "subagent" {
                        continue;
                    }
                    Cached {
                        modified,
                        size,
                        hash: chat.header["projectHash"].as_str().unwrap_or_default().to_owned(),
                        meta: chat.meta(),
                    }
                }
            };
            let mut meta = cached.meta.clone();
            meta.cwd = roots
                .get(&key)
                .or_else(|| roots.get(&cached.hash))
                .cloned()
                .unwrap_or_default();
            if path.to_str().is_some() {
                cache.insert(path.clone(), cached);
            }
            // Resuming a legacy session migrates it to JSONL under the same id.
            if ext == Some("json") && sessions.contains_key(&meta.id) {
                continue;
            }
            let mtime = crate::model::mtime_ms(&md);
            if meta.last_ts == 0 {
                meta.last_ts = mtime
            }
            if meta.first_ts == 0 {
                meta.first_ts = meta.last_ts
            }
            sessions.insert(
                meta.id.clone(),
                Session {
                    client: Client::Gemini,
                    path: Some(path),
                    size,
                    mtime,
                    meta,
                    arch: Arch::None,
                    arch_size: 0,
                },
            );
        }
    }
    sessions.into_values().collect()
}

fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

#[derive(Default)]
struct Chat {
    header: Value,
    // serde_json's preserve_order feature gives the same insertion order as JS Map.
    messages: Map<String, Value>,
    preview: bool,
}

impl Chat {
    fn load(path: &Path) -> R<Self> {
        Self::replay(path, false, &|| false)
    }

    fn replay(path: &Path, preview: bool, cancelled: &impl Fn() -> bool) -> R<Self> {
        let mut chat = Self {
            preview,
            ..Default::default()
        };
        if path.extension().is_some_and(|e| e == "json") {
            let raw = fs::read(path).ctx("读取 Gemini 会话")?;
            if cancelled() {
                return Ok(Self::default());
            }
            chat.apply(serde_json::from_slice(&raw).ctx("解析 Gemini JSON")?);
        } else {
            let mut reader = BufReader::new(fs::File::open(path).ctx("打开 Gemini 会话")?);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).ctx("读取 Gemini 会话")? != 0 {
                if cancelled() {
                    return Ok(Self::default());
                }
                // A live writer may not have completed the final record.
                if let Ok(record) = serde_json::from_slice(&line) {
                    chat.apply(record);
                }
                line.clear();
            }
        }
        if chat.header["sessionId"].as_str().is_none_or(str::is_empty) {
            return Err("Gemini 会话缺少 sessionId".into());
        }
        Ok(chat)
    }

    fn insert(&mut self, mut msg: Value) {
        let Some(id) = msg["id"].as_str().map(str::to_owned) else {
            return;
        };
        if self.preview {
            // Keep even invisible IDs as rewind anchors. Discard attachments,
            // tool output and context expansions before reading the next row.
            let text = preview_text(content(&msg));
            msg.as_object_mut()
                .unwrap()
                .retain(|k, _| matches!(k.as_str(), "type" | "timestamp"));
            msg["content"] = Value::String(text);
        }
        self.messages.insert(id, msg);
    }

    fn apply(&mut self, mut record: Value) {
        if let Some(id) = record["$rewindTo"].as_str() {
            let mut keep = self.messages.contains_key(id);
            self.messages.retain(|key, _| {
                keep &= key != id;
                keep
            });
        } else if let Some(patch) = record.get("$patch") {
            for update in std::iter::once(patch).chain(items(&patch["updates"])) {
                let Some(msg) = update["id"].as_str().and_then(|id| self.messages.get_mut(id)) else {
                    continue;
                };
                if let Some(content) = update.get("content") {
                    if self.preview {
                        msg["content"] = Value::String(preview_text(content));
                    } else {
                        msg["content"] = content.clone();
                        msg["displayContent"] = Value::Null;
                    }
                }
                if let Some(calls) = msg.get_mut("toolCalls").and_then(Value::as_array_mut) {
                    for change in items(&update["toolCalls"]) {
                        if let Some(result) = change.get("result") {
                            if let Some(call) = calls
                                .iter_mut()
                                .find(|c| c["id"].is_string() && c["id"] == change["id"])
                            {
                                // An explicit replacement (including null) overrides older copies.
                                call["result"] = result.clone();
                                call["resultPatched"] = Value::Bool(true);
                                call["resultDisplay"] = Value::Null;
                            }
                        }
                    }
                }
            }
            for id in items(&patch["removeIds"]).iter().filter_map(Value::as_str) {
                self.messages.shift_remove(id);
            }
            for id in items(&patch["orderIds"]).iter().filter_map(Value::as_str) {
                if let Some(msg) = self.messages.shift_remove(id) {
                    self.messages.insert(id.to_owned(), msg);
                }
            }
        } else if record["type"].is_string() && record["id"].is_string() {
            self.insert(record);
        } else if record["$set"].is_object() || record["sessionId"].is_string() {
            let mut header = if record["$set"].is_object() {
                record["$set"].take()
            } else {
                record
            };
            if let Value::Array(messages) = header["messages"].take() {
                self.messages.clear();
                for msg in messages {
                    self.insert(msg);
                }
            }
            for key in [
                "sessionId",
                "projectHash",
                "kind",
                "summary",
                "startTime",
                "lastUpdated",
            ] {
                if let Some(value) = header.get_mut(key) {
                    self.header[key] = value.take();
                }
            }
        }
    }

    fn meta(&self) -> Meta {
        let title = self.header["summary"].as_str().unwrap_or_default().trim();
        let mut meta = Meta {
            id: self.header["sessionId"].as_str().unwrap_or_default().to_owned(),
            title: title.to_owned(),
            named: !title.is_empty(),
            first_ts: time(&self.header["startTime"]).unwrap_or(0),
            last_ts: time(&self.header["lastUpdated"]).unwrap_or(0),
            ..Default::default()
        };
        let mut days = BTreeMap::new();
        for msg in self.messages.values() {
            let ts = time(&msg["timestamp"]);
            if let Some(ts) = ts {
                if meta.first_ts == 0 || meta.first_ts > ts {
                    meta.first_ts = ts
                }
                meta.last_ts = meta.last_ts.max(ts);
            }
            if msg["type"] == "gemini" {
                if let Some(model) = msg["model"].as_str() {
                    meta.model = Some(model.to_owned())
                }
                meta.tools += items(&msg["toolCalls"]).len() as u32;
                let tokens = &msg["tokens"];
                let spent = usage(tokens);
                meta.spent.add(&spent);
                let total = count(&tokens["total"]).max(spent.total());
                if total > 0 {
                    meta.ctx = total;
                    meta.max_ctx = meta.max_ctx.max(total);
                }
                if body(msg).trim().is_empty() {
                    continue;
                }
            } else if msg["type"] == "user" {
                let text = body(msg);
                if !is_prompt(&text) {
                    continue;
                }
                meta.user_msgs += 1;
                if meta.title.is_empty() {
                    meta.title = one_line(&text, 120);
                }
            } else {
                continue;
            }
            meta.msgs += 1;
            if let Some(ts) = ts {
                *days.entry(local_day(ts)).or_default() += 1;
            }
        }
        meta.days = days.into_iter().collect();
        meta
    }
}

fn time(t: &Value) -> Option<i64> {
    t.as_str().and_then(parse_ts)
}

fn count(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default().min(u32::MAX as u64)
}

fn usage(t: &Value) -> Spent {
    let cached = count(&t["cached"]);
    Spent {
        input: count(&t["input"]).saturating_sub(cached) + count(&t["tool"]),
        cached,
        output: count(&t["output"]) + count(&t["thoughts"]),
    }
}

fn parts(v: &Value) -> &[Value] {
    v.as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(v))
}

// Text parts only. Never turn a function response, thought signature or inline
// attachment into a user instruction.
fn content(msg: &Value) -> &Value {
    msg.get("displayContent")
        .filter(|v| !v.is_null())
        .unwrap_or(&msg["content"])
}

fn text_parts(v: &Value) -> impl Iterator<Item = &str> {
    parts(v)
        .iter()
        .filter(|p| p["thought"] != true)
        .filter_map(|p| p.as_str().or_else(|| p["text"].as_str()))
}

fn body(msg: &Value) -> String {
    text_parts(content(msg)).collect::<Vec<_>>().join("\n")
}

fn preview_text(v: &Value) -> String {
    let mut parts = text_parts(v);
    let Some(first) = parts.next() else {
        return String::new();
    };
    let Some(second) = parts.next() else {
        return trunc(first, PREVIEW.msg);
    };
    let mut text = first.to_owned();
    for part in std::iter::once(second).chain(parts) {
        text.push('\n');
        text.push_str(part);
    }
    if text.len() > PREVIEW.msg {
        trunc(&text, PREVIEW.msg)
    } else {
        text
    }
}

fn is_prompt(text: &str) -> bool {
    let t = text.trim_start();
    !t.is_empty()
        && !t.starts_with("<session_context>")
        && !t.starts_with("<hook_context>")
        && !crate::parse::is_context_text(t)
}

fn result_text(v: &Value) -> String {
    parts(v)
        .iter()
        .filter_map(|p| {
            let r = &p["functionResponse"]["response"];
            p.as_str()
                .or_else(|| p["text"].as_str())
                .or_else(|| r.as_str())
                .or_else(|| r["output"].as_str())
                .or_else(|| r["error"].as_str())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Rewinds and checkpoints can invalidate any suffix. Replay once, without
/// building a second JSONL stream or serializing tool payloads for a text preview.
pub fn tail(path: &Path, n: usize, cancelled: impl Fn() -> bool) -> R<Vec<Msg>> {
    if n == 0 || cancelled() {
        return Ok(Vec::new());
    }
    let mut chat = Chat::replay(path, true, &cancelled)?;
    let mut out = Vec::new();
    for msg in chat.messages.values_mut().rev() {
        if cancelled() {
            return Ok(Vec::new());
        }
        let Value::String(text) = msg["content"].take() else {
            continue;
        };
        let role = match msg["type"].as_str() {
            Some("user") if is_prompt(&text) => "user",
            Some("gemini") if !text.trim().is_empty() => "assistant",
            _ => continue,
        };
        out.push(Msg {
            role: role.into(),
            kind: "message".into(),
            text,
            ts: time(&msg["timestamp"]),
        });
        if out.len() == n {
            break;
        }
    }
    out.reverse();
    Ok(out)
}

/// Emit the same internal records as opencode.rs, solely for reading and handoff.
pub fn jsonl(path: &Path) -> R<Vec<u8>> {
    let chat = Chat::load(path)?;
    let mut buf = Vec::new();
    let mut emit = |v: Value| -> R<()> {
        serde_json::to_writer(&mut buf, &v).ctx("转换 Gemini 会话")?;
        buf.push(b'\n');
        Ok(())
    };
    emit(
        json!({"kind":"session","info":{"id":chat.header["sessionId"],"title":chat.header["summary"],
        "time":{"created":time(&chat.header["startTime"])}}}),
    )?;

    // Some versions record function responses as parts of the next user turn,
    // others keep them on the corresponding tool call. Emit each result once.
    let responses: HashMap<_, _> = chat
        .messages
        .values()
        .filter(|m| m["type"] == "user")
        .flat_map(|m| parts(&m["content"]))
        .filter_map(|p| Some((p["functionResponse"]["id"].as_str()?, p)))
        .collect();
    for (id, msg) in &chat.messages {
        let ts = time(&msg["timestamp"]);
        let text = body(msg);
        if msg["type"] != "gemini" {
            if !text.trim().is_empty() {
                let role = if msg["type"] == "user" && is_prompt(&text) {
                    "user"
                } else {
                    "system"
                };
                emit(json!({"kind":"message","message":{"type":role,"id":id,"time":{"created":ts},"text":text}}))?;
            }
            continue;
        }
        let spent = usage(&msg["tokens"]);
        emit(
            json!({"kind":"message","message":{"type":"assistant","id":id,"time":{"created":ts},
            "tokens":{"input":spent.input,"output":spent.output,"cache":{"read":spent.cached}}}}),
        )?;
        if !text.trim().is_empty() {
            emit(json!({"kind":"part","message_id":id,"time":ts,"part":{"type":"text","text":text}}))?;
        }
        for call in items(&msg["toolCalls"]) {
            let ts = time(&call["timestamp"]).or(ts);
            emit(
                json!({"kind":"part","message_id":id,"time":ts,"part":{"type":"tool","name":call["name"],
                "id":call["id"],"state":{"input":call["args"]}}}),
            )?;
            let mut result = result_text(&call["result"]);
            if result.is_empty() && call["resultPatched"] != true {
                let value = call["id"]
                    .as_str()
                    .and_then(|id| responses.get(id).copied())
                    .unwrap_or(&call["resultDisplay"]);
                result = result_text(value);
            }
            if !result.is_empty() {
                let error = matches!(call["status"].as_str(), Some("error" | "cancelled" | "failed"));
                emit(json!({"kind":"tool_output","message_id":id,"time":ts,"text":result,"error":error}))?;
            }
        }
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{self, K};

    #[test]
    fn read_main_log_after_edits_and_rewind() {
        let base = std::env::temp_dir().join(format!("teri-gemini-{}", rand_hex(8)));
        let chats = base.join("tmp/demo/chats");
        fs::create_dir_all(&chats).unwrap();
        fs::write(chats.parent().unwrap().join(".project_root"), "/work/demo\n").unwrap();
        let path = chats.join("session-demo.jsonl");
        let log = r#"{"sessionId":"demo-1234","projectHash":"hash","startTime":"2026-04-01T09:00:00Z"}
{"id":"sys","type":"user","content":"<session_context>setup</session_context>"}
{"id":"u","type":"user","timestamp":"2026-04-01T09:01:00Z","displayContent":"检查订单","content":[{"text":"hidden expansion"}]}
{"id":"bad","type":"user","content":"obsolete"}
{"id":"bad2","type":"gemini","content":"obsolete"}
{"$rewindTo":"bad"}
{"id":"a","type":"gemini","content":"obsolete"}
{"id":"a","type":"gemini","timestamp":"2026-04-01T09:02:00Z","model":"gemini-test","content":[{"text":"检查中"},{"inlineData":{"data":"hidden blob"}}],"tokens":{"input":20,"cached":12,"output":4,"thoughts":7,"total":31},"toolCalls":[{"id":"c","name":"run_shell_command","args":{"command":"cargo test"},"status":"error","resultDisplay":"obsolete"},{"id":"d","name":"read_file","args":{"file_path":"x"}}]}
{"id":"r","type":"user","content":[{"functionResponse":{"id":"d","response":{"output":"second result"}}}]}
{"$patch":{"updates":[{"id":"a","toolCalls":[{"id":"c","result":[{"functionResponse":{"id":"c","response":{"error":"test failed"}}}]}]}]}}
{"$set":{"summary":"订单核对","lastUpdated":"2026-04-01T09:03:00Z"}}
{"id":"partial""#;
        fs::write(&path, log).unwrap();
        fs::write(
            path.with_extension("json"),
            r#"{"sessionId":"demo-1234","messages":[]}"#,
        )
        .unwrap();
        fs::write(
            chats.join("session-agent.jsonl"),
            r#"{"sessionId":"sub","kind":"subagent"}"#,
        )
        .unwrap();
        let sessions = scan_at(&base, &Registry::default(), &mut HashMap::new());
        assert_eq!(sessions.len(), 1);
        let s = &sessions[0];
        assert_eq!(s.size, log.len() as u64);
        let m = &s.meta;
        assert_eq!(m.cwd, "/work/demo");
        assert_eq!(m.title, "订单核对");
        assert!(m.named);
        assert_eq!(m.model.as_deref(), Some("gemini-test"));
        assert_eq!(m.last_ts - m.first_ts, 180_000);
        assert_eq!((m.msgs, m.user_msgs, m.tools), (2, 1, 2));
        assert_eq!((m.spent.input, m.spent.cached, m.spent.output), (8, 12, 11));
        let doc = context::load(s).unwrap();
        assert_eq!(doc.usage.unwrap().ctx, 31);
        let events = &doc.evs;
        assert_eq!(
            events.iter().map(|e| e.k).collect::<Vec<_>>(),
            [
                K::Context,
                K::User,
                K::Assistant,
                K::Call,
                K::Result,
                K::Call,
                K::Result
            ]
        );
        assert_eq!(events[1].text, "检查订单");
        assert_eq!(events[2].text, "检查中");
        assert_eq!(events[2].ts, Some(m.first_ts + 120_000));
        assert_eq!(events[3].input["command"], "cargo test");
        assert_eq!(events[4].id, "c");
        assert!(events[4].err);
        assert_eq!(events[4].text, "test failed");
        assert_eq!(events[6].text, "second result");
        let preview = tail(&path, 14, || false).unwrap();
        assert_eq!(preview.len(), 2);
        assert_eq!(preview[0].text, "检查订单");
        assert_eq!(preview[1].text, "检查中");
        assert_eq!(preview[1].ts, events[2].ts);
        assert_eq!(fs::read_to_string(&path).unwrap(), log);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn legacy_json_with_registry_short_id_and_hash() {
        let base = std::env::temp_dir().join(format!("teri-gemini-{}", rand_hex(8)));
        let mut reg = Registry::default();
        reg.add("/work/legacy");
        for (id, dir) in [("old", project_hash("/work/legacy")), ("new", "short-id".into())] {
            let chats = base.join("tmp").join(dir).join("chats");
            fs::create_dir_all(&chats).unwrap();
            let data = json!({"sessionId":id, "projectHash":"hash","messages":[
                {"id":"u","type":"user","content":[{"text":"Fix checkout"}]},
                {"id":"a","type":"gemini","content":"Done"}]});
            fs::write(
                chats.join("session-demo.json"),
                serde_json::to_vec_pretty(&data).unwrap(),
            )
            .unwrap();
        }
        fs::write(
            base.join("projects.json"),
            r#"{"projects":{"/work/project":"short-id"}}"#,
        )
        .unwrap();
        let mut cache = HashMap::new();
        let sessions = scan_at(&base, &reg, &mut cache);
        assert_eq!(sessions.len(), 2);
        for s in &sessions {
            assert_eq!(
                s.meta.cwd,
                if s.meta.id == "old" {
                    "/work/legacy"
                } else {
                    "/work/project"
                }
            );
            assert_eq!(s.meta.title, "Fix checkout");
            assert!(!s.meta.named);
            assert_eq!(context::load(s).unwrap().evs[1].text, "Done");
            assert_eq!(tail(s.path.as_deref().unwrap(), 1, || false).unwrap()[0].text, "Done");
        }
        fs::write(base.join("tmp/short-id/.project_root"), "/new/location").unwrap();
        let refreshed = scan_at(&base, &reg, &mut cache);
        assert!(refreshed
            .iter()
            .any(|s| s.meta.id == "new" && s.meta.cwd == "/new/location"));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn preview_replays_before_taking_tail_and_cancels_during_read() {
        let path = std::env::temp_dir().join(format!("teri-preview-{}.jsonl", rand_hex(8)));
        let long = "多".repeat(PREVIEW.msg);
        let rows = [
            json!({"sessionId":"test"}),
            json!({"id":"gone","type":"user","content":"before checkpoint"}),
            json!({"$set":{"messages":[
                {"id":"first","type":"user","content":"original"},
                {"id":"a","type":"gemini","content":long},
                {"id":"u","type":"user","displayContent":"old"}]}}),
            json!({"$patch":{"id":"u","content":[{"text":"修正"},{"text":"订单"}],"orderIds":["a"]}}),
            json!({"id":"tool","type":"gemini","toolCalls":[{"id":"t","result":long}]}),
            json!({"id":"bad","type":"user","content":"incorrect"}),
            json!({"$rewindTo":"tool"}),
            json!({"id":"ctx","type":"user","content":"<hook_context>injected"}),
        ];
        fs::write(&path, rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")).unwrap();
        let result = tail(&path, 2, || false).unwrap();
        assert_eq!(result.len(), 2);
        assert!(result[0].is_user());
        assert_eq!(result[0].text, "修正\n订单");
        assert_eq!(result[1].role, "assistant");
        assert_eq!(result[1].text, trunc(&long, PREVIEW.msg));
        let calls = std::cell::Cell::new(0);
        assert!(tail(&path, 2, || {
            calls.set(calls.get() + 1);
            calls.get() == 3
        })
        .unwrap()
        .is_empty());
        assert_eq!(calls.get(), 3);
        fs::remove_file(&path).unwrap();
        assert!(tail(&path, 0, || false).unwrap().is_empty());
    }

    #[test]
    fn cleared_tool_result_does_not_reappear_from_a_duplicate_response() {
        let path = std::env::temp_dir().join(format!("teri-patch-{}.jsonl", rand_hex(8)));
        fs::write(
            &path,
            r#"{"sessionId":"test"}
{"id":"a","type":"gemini","toolCalls":[{"id":"t","name":"read_file","resultDisplay":"obsolete"}]}
{"id":"r","type":"user","content":[{"functionResponse":{"id":"t","response":{"output":"obsolete"}}}]}
{"$patch":{"id":"a","toolCalls":[{"id":"t","result":null}]}}"#,
        )
        .unwrap();
        let normalized = String::from_utf8(jsonl(&path).unwrap()).unwrap();
        assert!(normalized.contains("read_file"));
        assert!(!normalized.contains("obsolete"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn checkpoints_replace_history_and_patches_reorder_survivors() {
        let mut c = Chat::default();
        c.apply(json!({"id":"before","type":"user","content":"obsolete"}));
        c.apply(json!({"$set":{"messages":[
            {"id":"b","type":"gemini","content":"ok"},
            {"id":"a","type":"user","content":"old","displayContent":"stale"},
            {"id":"c","type":"user","content":"remove me"}]}}));
        c.apply(json!({"$patch":{"id":"a","content":"new","removeIds":["c"],"orderIds":["b"]}}));
        assert_eq!(c.messages.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(c.meta().title, "new");
        c.apply(json!({"$rewindTo":"absent"}));
        assert!(c.messages.is_empty());
    }
}
