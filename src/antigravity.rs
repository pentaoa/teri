//! Antigravity local history. The summary database maps IDs to workspaces.
//! Message content comes only from the readable step log, never from a preview
//! or a native binary conversation database.
use crate::model::{mtime_ms, Arch, Client, Meta, Session};
use crate::util::*;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

fn roots() -> Vec<PathBuf> {
    if let Some(p) = std::env::var_os("TERI_ANTIGRAVITY_HOME") {
        return vec![PathBuf::from(p)];
    }
    let root = crate::gemini::gemini_home();
    ["antigravity-cli", "antigravity", "antigravity-ide"]
        .map(|name| root.join(name))
        .to_vec()
}

pub fn cli_session(s: &Session) -> bool {
    let Some(p) = s.path.as_deref() else { return false };
    if let Some(root) = std::env::var_os("TERI_ANTIGRAVITY_HOME") {
        if p.starts_with(Path::new(&root)) {
            return true;
        }
    }
    p.components().any(|part| part.as_os_str() == "antigravity-cli")
}

#[derive(Default)]
pub struct Index {
    records: HashMap<String, Entry>,
}

#[derive(Default)]
struct Entry {
    log: Option<PathBuf>,
    native: Option<PathBuf>,
    cwd: String,
    title: String,
    modified: i64,
    parent: Option<String>,
    size: u64,
}

fn safe_id(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn is_abs_workspace(p: &str) -> bool {
    let b = p.as_bytes();
    let win_drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    Path::new(p).is_absolute() || win_drive || (p.starts_with('/') && !p.starts_with("//"))
}

fn workspace(uri: &str) -> Option<String> {
    let mut path = if let Some(uri) = uri.strip_prefix("file://") {
        // URI path segments do not use '+' for spaces.
        urldec(&uri.replace('+', "%2B"))
    } else {
        uri.to_owned()
    };
    // `file:///C:/dir` decodes to `/C:/dir`; strip the leading slash before a drive letter.
    let b = path.as_bytes();
    if b.len() >= 4 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' && matches!(b[3], b'/' | b'\\') {
        path.remove(0);
        #[cfg(windows)]
        {
            path = path.replace('/', r"\");
        }
    }
    let path = if let Some(relative) = path.strip_prefix("~/").or_else(|| path.strip_prefix(r"~\")) {
        home().join(relative).to_string_lossy().into_owned()
    } else {
        clean_path_str(&path)
    };
    (is_abs_workspace(&path) && !path.contains('\0')).then_some(path)
}

fn workspace_list(s: &str) -> Option<String> {
    if let Ok(paths) = serde_json::from_str::<Vec<String>>(s) {
        return paths.iter().find_map(|p| workspace(p));
    }
    workspace(s)
}

fn timestamp(v: &Value) -> Option<i64> {
    if let Some(s) = v.as_str() {
        if let Some(ms) = parse_ts(s) {
            return (ms > 0).then_some(ms);
        }
    }
    let t = v.as_i64().or_else(|| v.as_str()?.parse().ok())?;
    match t {
        1..=9_999_999_999 => Some(t * 1000),
        10_000_000_000..=9_999_999_999_999 => Some(t),
        _ => None,
    }
}

impl Index {
    pub fn discover() -> Self {
        let mut index = Self::default();
        for root in roots() {
            if root.is_dir() {
                index.add_root(&root);
            }
        }
        index
    }

    pub fn transcripts(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.records.values().filter_map(|e| e.log.clone())
    }

    fn add_root(&mut self, root: &Path) {
        let mut local = Self::default();
        if let Ok(rd) = fs::read_dir(root.join("brain")) {
            for dir in rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
                let id = dir.file_name().to_string_lossy().into_owned();
                if !safe_id(&id) {
                    continue;
                }
                let logs = dir.path().join(".system_generated/logs");
                // The duplicate full transcript contains unabridged tool output.
                // Prefer it at equal freshness, but don't hide a newer active tail.
                let log = ["transcript.jsonl", "transcript_full.jsonl"]
                    .into_iter()
                    .map(|name| logs.join(name))
                    .filter_map(|p| {
                        let md = p.symlink_metadata().ok()?;
                        (md.is_file() && md.len() > 0).then(|| (mtime_ms(&md), p))
                    })
                    .max_by_key(|(mt, _)| *mt);
                if let Some((_, p)) = log {
                    local.records.entry(id).or_default().log = Some(p);
                }
            }
        }
        if let Ok(rd) = fs::read_dir(root.join("conversations")) {
            for f in rd.flatten() {
                let name = f.file_name();
                let Some((id, ext)) = name.to_str().and_then(|s| s.rsplit_once('.')) else {
                    continue;
                };
                if !safe_id(id) || !matches!(ext, "db" | "pb" | "db-wal" | "db-shm") {
                    continue;
                }
                let Ok(md) = f.metadata() else { continue };
                if !f.file_type().is_ok_and(|t| t.is_file()) {
                    continue;
                }
                let e = local.records.entry(id.to_owned()).or_default();
                e.size = e.size.saturating_add(md.len());
                if matches!(ext, "db" | "pb") {
                    e.native = Some(f.path());
                    e.modified = e.modified.max(mtime_ms(&md));
                }
            }
        }
        let _ = local.read_summaries(root);
        // Older CLI builds cache metadata separately. Use only missing fields
        // for known conversations, never treat a preview as a message.
        if local.records.values().any(|e| e.cwd.is_empty() || e.title.is_empty()) {
            if let Ok(Some(data)) = read_json::<Value>(&root.join("cache/conversation_metadata.json")) {
                let rows = data.get("Conversations").unwrap_or(&data);
                if let Some(list) = rows.as_array() {
                    for row in list {
                        local.fill_cache_row(row, None);
                    }
                } else if let Some(map) = rows.as_object() {
                    for (key, row) in map {
                        local.fill_cache_row(row, Some(key));
                    }
                }
            }
        }
        if let Ok(Some(v)) = read_json::<Value>(&root.join("cache/last_conversations.json")) {
            let map = v
                .get("last_conversations")
                .or_else(|| v.get("lastConversations"))
                .unwrap_or(&v);
            if let Some(map) = map.as_object() {
                for (dir, id) in map {
                    if let (Some(cwd), Some(e)) = (workspace(dir), id.as_str().and_then(|id| local.records.get_mut(id)))
                    {
                        if e.cwd.is_empty() {
                            e.cwd = cwd;
                        }
                    }
                }
            }
        }
        // Older CLI conversations can outlive the last-used workspace map.
        if local.records.values().any(|e| e.cwd.is_empty()) {
            if let Ok(f) = fs::File::open(root.join("history.jsonl")) {
                for line in BufReader::new(f).split(b'\n').map_while(Result::ok) {
                    let Ok(v) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    if let (Some(e), Some(cwd)) = (
                        v["conversationId"].as_str().and_then(|id| local.records.get_mut(id)),
                        v["workspace"].as_str().and_then(workspace),
                    ) {
                        if e.cwd.is_empty() {
                            e.cwd = cwd;
                        }
                    }
                }
            }
        }
        // The desktop applications can mirror CLI IDs in their own indexes.
        for (id, row) in local.records {
            if row.log.is_none() && row.native.is_none() {
                continue;
            }
            let slot = self.records.entry(id).or_default();
            if slot.log.is_none() && (slot.native.is_none() || row.log.is_some()) {
                *slot = row;
            }
        }
    }

    fn fill_cache_row(&mut self, row: &Value, key: Option<&str>) {
        let Some(e) = row["ID"].as_str().or(key).and_then(|id| self.records.get_mut(id)) else {
            return;
        };
        if e.cwd.is_empty() {
            e.cwd = row["WorkspaceURIs"]
                .as_array()
                .and_then(|uris| uris.iter().find_map(|v| workspace(v.as_str()?)))
                .unwrap_or_default();
        }
        if e.title.is_empty() {
            e.title = row["Title"].as_str().unwrap_or_default().to_owned();
        }
        if e.modified == 0 {
            e.modified = timestamp(&row["UpdatedAt"]).unwrap_or(0);
        }
    }

    fn read_summaries(&mut self, root: &Path) -> rusqlite::Result<()> {
        let path = root.join("conversation_summaries.db");
        if !path.is_file() {
            return Ok(());
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        // SQLite may create sidecars even on a read-only WAL connection. Read
        // an idle index as a snapshot. Use existing sidecars on a live index.
        let db = if path.with_extension("db-wal").is_file() && path.with_extension("db-shm").is_file() {
            Connection::open_with_flags(&path, flags)?
        } else {
            let absolute = canonical_clean(&path).map_err(|_| rusqlite::Error::InvalidPath(path.clone()))?;
            let mut file = absolute
                .to_str()
                .ok_or_else(|| rusqlite::Error::InvalidPath(path.clone()))?
                .replace('\\', "/")
                .replace('%', "%25")
                .replace('?', "%3F")
                .replace('#', "%23");
            if !file.starts_with('/') {
                file.insert(0, '/');
            }
            Connection::open_with_flags(format!("file:{file}?immutable=1"), flags | OpenFlags::SQLITE_OPEN_URI)?
        };
        db.busy_timeout(std::time::Duration::ZERO)?;
        // Index schemas differ across releases. Don't load preview text or
        // serialized conversation data into memory just to get a title.
        let columns = {
            let schema = db.prepare("SELECT * FROM conversation_summaries LIMIT 0")?;
            let names = schema.column_names();
            [
                "conversation_id",
                "app_data_dir",
                "title",
                "workspace_uris",
                "parent_conversation_id",
                "last_modified_time",
            ]
            .into_iter()
            .filter(|name| names.contains(name))
            .collect::<Vec<_>>()
            .join(",")
        };
        if columns.is_empty() {
            return Ok(());
        }
        let mut q = db.prepare(&format!("SELECT {columns} FROM conversation_summaries"))?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let Ok(id) = r.get::<_, String>("conversation_id") else {
                continue;
            };
            if !safe_id(&id) {
                continue;
            }
            let owner = r.get::<_, String>("app_data_dir").unwrap_or_default();
            if !owner.is_empty() && Path::new(&owner).file_name() != root.file_name() && !self.records.contains_key(&id)
            {
                continue;
            }
            let e = self.records.entry(id.clone()).or_default();
            if e.native.is_none() && e.log.is_none() {
                e.native = Some(path.clone());
            }
            e.title = r.get("title").unwrap_or_default();
            e.cwd = r
                .get::<_, String>("workspace_uris")
                .ok()
                .and_then(|s| workspace_list(&s))
                .unwrap_or_default();
            e.parent = r
                .get::<_, String>("parent_conversation_id")
                .ok()
                .filter(|s| safe_id(s) && s != &id);
            if let Ok(date) = r.get::<_, String>("last_modified_time") {
                e.modified = timestamp(&Value::String(date)).unwrap_or(e.modified);
            }
        }
        Ok(())
    }

    pub fn enrich(mut self, sessions: &mut Vec<Session>) {
        for s in sessions.iter_mut().filter(|s| s.client == Client::Antigravity) {
            if let Some(row) = self.records.remove(&s.meta.id) {
                if !row.cwd.is_empty() {
                    s.meta.cwd = row.cwd;
                }
                if !row.title.trim().is_empty() {
                    s.meta.title = row.title;
                    s.meta.named = true;
                }
                s.meta.parent = row.parent;
                if s.meta.last_ts == 0 {
                    s.meta.last_ts = s.mtime;
                }
                if s.meta.first_ts == 0 {
                    s.meta.first_ts = s.meta.last_ts;
                }
                s.size = s.size.saturating_add(row.size);
            }
        }
        for (id, e) in self.records {
            let Some(path) = e.native else { continue };
            let named = !e.title.trim().is_empty();
            sessions.push(Session {
                client: Client::Antigravity,
                path: Some(path),
                arch: Arch::None,
                arch_size: 0,
                mtime: e.modified,
                size: e.size,
                meta: Meta {
                    id,
                    cwd: e.cwd,
                    title: e.title,
                    named,
                    parent: e.parent,
                    last_ts: e.modified,
                    ..Meta::default()
                },
            });
        }
    }
}

fn user_text(text: &str) -> &str {
    if let Some((_, rest)) = text.split_once("<USER_REQUEST>") {
        if let Some((prompt, _)) = rest.split_once("</USER_REQUEST>") {
            return prompt.trim();
        }
    }
    text.trim()
}

pub fn meta(path: &Path) -> R<Meta> {
    let id = path
        .ancestors()
        .nth(3)
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .filter(|s| safe_id(s))
        .ok_or("无效的 Antigravity 日志路径")?;
    let mut meta = Meta {
        id: id.to_owned(),
        ..Meta::default()
    };
    let mut days = BTreeMap::new();
    let reader = BufReader::new(fs::File::open(path).ctx("读取 Antigravity 对话")?);
    for line in reader.split(b'\n') {
        let Ok(v) = serde_json::from_slice::<Value>(&line.ctx("读取对话记录")?) else {
            continue;
        };
        let ts = timestamp(&v["created_at"]);
        if let Some(ts) = ts {
            if meta.first_ts == 0 || meta.first_ts > ts {
                meta.first_ts = ts;
            }
            meta.last_ts = meta.last_ts.max(ts);
        }
        if meta.cwd.is_empty() {
            meta.cwd = ["cwd", "workspace", "workspace_uri"]
                .iter()
                .find_map(|k| v[*k].as_str().and_then(workspace))
                .unwrap_or_default();
        }
        let text = v["content"].as_str().unwrap_or_default();
        match v["type"].as_str() {
            Some("USER_INPUT") if !user_text(text).is_empty() => {
                meta.user_msgs += 1;
                if meta.title.is_empty() {
                    meta.title = one_line(user_text(text), 120);
                }
            }
            Some("PLANNER_RESPONSE") => {
                if let Some(name) = v["model"].as_str() {
                    meta.model = Some(name.to_owned());
                }
                meta.tools += v["tool_calls"].as_array().map_or(0, |a| a.len() as u32);
                let input = v["input_tokens"].as_u64().unwrap_or(0);
                let cached = v["cache_read_tokens"].as_u64().unwrap_or(0);
                meta.spent.input += input.saturating_sub(cached);
                meta.spent.cached += cached;
                meta.spent.output += v["output_tokens"].as_u64().unwrap_or(0);
                if text.trim().is_empty() {
                    continue;
                }
            }
            _ => continue,
        }
        meta.msgs += 1;
        if let Some(ts) = ts {
            *days.entry(local_day(ts)).or_default() += 1;
        }
    }
    meta.days = days.into_iter().collect();
    Ok(meta)
}

/// Normalize visible steps to the same message, part and output events that
/// teri already uses for structured client transcripts. Omit system metadata.
pub fn events(v: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let ts = timestamp(&v["created_at"]);
    let text = v["content"].as_str().unwrap_or_default();
    match v["type"].as_str().unwrap_or("") {
        "USER_INPUT" => {
            let text = user_text(text);
            if !text.is_empty() {
                out.push(json!({"kind":"message","message":{"type":"user","text":text,"time":{"created":ts}}}));
            }
        }
        "PLANNER_RESPONSE" => {
            if !text.trim().is_empty() {
                out.push(json!({"kind":"part","time":ts,"part":{"type":"text","text":text}}));
            }
            if let Some(calls) = v["tool_calls"].as_array() {
                for (i, call) in calls.iter().enumerate() {
                    let mut input = call["args"].clone();
                    if let Some(s) = input.as_str() {
                        input = serde_json::from_str(s).unwrap_or(input);
                    }
                    if let Some(map) = input.as_object_mut() {
                        for value in map.values_mut() {
                            if let Some(inner) = value.as_str().and_then(|s| serde_json::from_str::<String>(s).ok()) {
                                *value = Value::String(inner);
                            }
                        }
                        if let Some(cmd) = map.remove("CommandLine") {
                            map.insert("command".into(), cmd);
                        }
                    }
                    let id = call["id"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("{}-{i}", v["step_index"]));
                    out.push(json!({"kind":"part","time":ts,"part":{"type":"tool","name":call["name"],"id":id,"state":{"input":input}}}));
                }
            }
        }
        "SYSTEM_MESSAGE" | "CHECKPOINT" | "CONVERSATION_HISTORY" | "" => {}
        kind if matches!(
            kind,
            "ERROR_MESSAGE"
                | "RUN_COMMAND"
                | "COMMAND_STATUS"
                | "VIEW_FILE"
                | "GREP_SEARCH"
                | "FIND_BY_NAME"
                | "LIST_DIR"
                | "WRITE_TO_FILE"
                | "REPLACE_FILE_CONTENT"
                | "MULTI_REPLACE_FILE_CONTENT"
                | "TOOL_RESULT"
                | "MCP_TOOL"
                | "GENERIC"
        ) || v["tool_call_id"].is_string()
            || v["source"] == "TOOL" =>
        {
            let error = kind == "ERROR_MESSAGE" || matches!(v["status"].as_str(), Some("ERROR" | "FAILED"));
            let text = v["error"].as_str().filter(|s| !s.is_empty()).unwrap_or(text);
            if !text.is_empty() {
                out.push(json!({"kind":"tool_output","time":ts,"error":error,"text":text,"call_id":v["tool_call_id"]}));
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{from_reader, K};

    #[test]
    fn parallel_results_follow_explicit_ids_and_omit_thinking() {
        let steps = [
            json!({"type":"USER_INPUT","content":"<USER_REQUEST>保留验证集</USER_REQUEST>private-metadata"}),
            json!({"type":"PLANNER_RESPONSE","content":"开始测试","thinking":"private-thought",
                "tool_calls":[{"id":"a","name":"run_command","args":{"CommandLine":"cargo test"}},
                              {"id":"b","name":"run_command","args":{"CommandLine":"git status"}}]}),
            json!({"type":"GENERIC","content":"unknown result"}),
            json!({"type":"ERROR_MESSAGE","tool_call_id":"a","source":"SYSTEM","error":"test failed"}),
            json!({"type":"GENERIC","content":"clean"}),
            json!({"type":"SYSTEM_MESSAGE","content":"private-system"}),
        ];
        let lines = steps.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
        let doc = from_reader(Client::Antigravity, Box::new(std::io::Cursor::new(lines))).unwrap();
        let events = &doc.evs;
        assert_eq!(events.len(), 7);
        assert_eq!(events[0].text, "保留验证集");
        assert_eq!(events[1].text, "开始测试");
        assert_eq!(events[2].input["command"], "cargo test");
        assert_eq!(events[4].k, K::Result);
        assert!(events[4].id.is_empty());
        assert!(events[5].err);
        assert_eq!(events[5].id, "a");
        assert_eq!(events[6].id, "b");
        assert!(events.iter().all(|e| !e.text.contains("private-")));
    }

    #[test]
    fn workspace_and_time_normalization() {
        assert_eq!(workspace("file:///tmp/A+B%20C").as_deref(), Some("/tmp/A+B C"));
        let win = workspace("file:///C:/Users/alice/My%20Proj").unwrap();
        assert!(win == r"C:\Users\alice\My Proj" || win == "C:/Users/alice/My Proj");
        assert_eq!(workspace("https://example.org/not-a-workspace"), None);
        assert_eq!(
            timestamp(&json!("2026-12-08 11:05:21.054860331+00:00")),
            parse_ts("2026-12-08T11:05:21.054Z")
        );
        assert_eq!(timestamp(&json!(1_780_000_000)), Some(1_780_000_000_000));
    }
}
