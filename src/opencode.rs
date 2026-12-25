//! OpenCode keeps its sessions in SQLite (`~/.local/share/opencode/opencode.db`).
//! teri reads it strictly read-only and turns one session into a JSONL stream:
//!
//!   {"kind":"session","info":{…}}                       export-style session info
//!   {"kind":"message","message":{"id","type",…data}}    one per session_message row, by seq
//!   {"kind":"part","message_id","time","part":{…}}      one per session_part row, by ordinal
//!   {"kind":"tool_output","message_id","time","text"}   derived, for reading only
//!
//! Folding parts back into their messages gives exactly what `opencode session export`
//! prints, so an archive can be restored with `opencode session import`.
use crate::model::*;
use crate::util::*;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

pub fn db_path() -> PathBuf {
    if let Some(p) = std::env::var_os("TERI_OPENCODE_DB") {
        return PathBuf::from(p);
    }
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(x) if !x.is_empty() => PathBuf::from(x),
        _ => home().join(".local/share"),
    };
    base.join("opencode").join("opencode.db")
}

fn open() -> R<Connection> {
    let p = db_path();
    let c = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .ctx(format!("打开 {}", p.display()))?;
    c.busy_timeout(std::time::Duration::from_secs(3)).ctx("busy_timeout")?;
    Ok(c)
}

fn has_table(c: &Connection, t: &str) -> bool {
    c.query_row(
        "select 1 from sqlite_master where type='table' and name=?1",
        [t],
        |_| Ok(()),
    )
    .is_ok()
}

/// Every top-level OpenCode session (sub-agent child sessions are left out).
pub fn scan() -> Vec<Session> {
    if !db_path().exists() {
        return vec![];
    }
    scan_inner().unwrap_or_default()
}

fn scan_inner() -> R<Vec<Session>> {
    let c = open()?;
    for t in ["session_v2", "session_message", "session_part"] {
        if !has_table(&c, t) {
            return Ok(vec![]);
        }
    }
    let db = db_path();
    let mut out: HashMap<String, Session> = HashMap::new();
    let mut st = c
        .prepare(
            "select id, directory, coalesce(title,''), time_created, time_updated, model, parent_id, agent, cost,
                    coalesce(tokens_input,0) + coalesce(tokens_cache_write,0), coalesce(tokens_cache_read,0),
                    coalesce(tokens_output,0) + coalesce(tokens_reasoning,0)
             from session_v2",
        )
        .ctx("query sessions")?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<f64>>(8)?,
                (r.get::<_, i64>(9)?, r.get::<_, i64>(10)?, r.get::<_, i64>(11)?),
            ))
        })
        .ctx("query sessions")?;
    for row in rows.flatten() {
        let (id, dir, title, created, updated, model, parent, agent, cost, (ti, tc, to)) = row;
        let model = model
            .and_then(|m| serde_json::from_str::<Value>(&m).ok())
            .and_then(|v| v["id"].as_str().map(|s| s.to_string()));
        let meta = Meta {
            id: id.clone(),
            cwd: dir,
            title,
            named: true,
            first_ts: created,
            last_ts: updated,
            model,
            agent: parent
                .as_ref()
                .map(|_| agent.clone().unwrap_or_else(|| "subagent".into())),
            parent,
            cost: cost.filter(|c| *c > 0.0),
            spent: crate::model::Spent {
                input: ti.max(0) as u64,
                cached: tc.max(0) as u64,
                output: to.max(0) as u64,
            },
            ..Default::default()
        };
        out.insert(
            id,
            Session {
                client: Client::OpenCode,
                path: Some(db.clone()),
                meta,
                size: 0,
                mtime: updated,
                arch: Arch::None,
                arch_size: 0,
            },
        );
    }
    // message counts and activity: user prompts, and assistant messages that carry text
    let mut st = c
        .prepare(
            "select m.session_id, m.type, m.time_created,
                    exists(select 1 from session_part p where p.message_id = m.id and p.type = 'text')
                    or (json_valid(m.data) and exists(select 1 from json_each(m.data, '$.content') j
                                                      where json_extract(j.value, '$.type') = 'text'))
             from session_message m where m.type in ('user','assistant')",
        )
        .ctx("query messages")?;
    let mut days: HashMap<String, HashMap<i64, u32>> = HashMap::new();
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })
        .ctx("query messages")?;
    for (sid, ty, t, has_text) in rows.flatten() {
        let Some(s) = out.get_mut(&sid) else { continue };
        if ty == "user" || has_text {
            s.meta.msgs += 1;
            *days.entry(sid.clone()).or_default().entry(local_day(t)).or_default() += 1;
        }
        if ty == "user" {
            s.meta.user_msgs += 1;
        }
    }
    let mut st = c
        .prepare("select session_id, count(*), sum(length(cast(data as blob))) from session_part group by session_id")
        .ctx("query parts")?;
    let rows = st
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })
        .ctx("query parts")?;
    for (sid, _, bytes) in rows.flatten() {
        if let Some(s) = out.get_mut(&sid) {
            s.size += bytes.max(0) as u64;
        }
    }
    let mut st = c
        .prepare("select session_id, count(*) from session_part where type = 'tool' group by session_id")
        .ctx("query tools")?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .ctx("query tools")?;
    for (sid, n) in rows.flatten() {
        if let Some(s) = out.get_mut(&sid) {
            s.meta.tools += n as u32;
        }
    }
    // imported sessions keep their parts inline in session_message.data.content
    let mut st = c
        .prepare(
            "select m.session_id, count(*) from session_message m, json_each(m.data, '$.content') j
             where json_valid(m.data) and json_extract(j.value, '$.type') = 'tool' group by m.session_id",
        )
        .ctx("query inline tools")?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .ctx("query inline tools")?;
    for (sid, n) in rows.flatten() {
        if let Some(s) = out.get_mut(&sid) {
            s.meta.tools += n as u32;
        }
    }
    let mut st = c
        .prepare("select session_id, sum(length(cast(data as blob))) from session_message group by session_id")
        .ctx("query sizes")?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .ctx("query sizes")?;
    for (sid, bytes) in rows.flatten() {
        if let Some(s) = out.get_mut(&sid) {
            s.size += bytes.max(0) as u64;
        }
    }
    // context: the latest assistant message's token usage; compactions: completed ones
    let mut st = c
        .prepare(
            "select session_id,
                    coalesce(json_extract(data,'$.tokens.input'),0) + coalesce(json_extract(data,'$.tokens.output'),0)
                  + coalesce(json_extract(data,'$.tokens.cache.read'),0) + coalesce(json_extract(data,'$.tokens.cache.write'),0)
             from session_message where type = 'assistant' and json_valid(data) order by session_id, seq",
        )
        .ctx("query usage")?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .ctx("query usage")?;
    for (sid, n) in rows.flatten() {
        if let Some(s) = out.get_mut(&sid) {
            if n > 0 {
                s.meta.ctx = n as u64;
                s.meta.max_ctx = s.meta.max_ctx.max(n as u64);
            }
        }
    }
    let mut st = c
        .prepare(
            "select session_id, count(*) from session_message
             where type = 'compaction' and json_valid(data) and json_extract(data,'$.status') = 'completed'
             group by session_id",
        )
        .ctx("query compactions")?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .ctx("query compactions")?;
    for (sid, n) in rows.flatten() {
        if let Some(s) = out.get_mut(&sid) {
            s.meta.compactions = n as u32;
        }
    }
    for (sid, d) in days {
        if let Some(s) = out.get_mut(&sid) {
            let mut v: Vec<(i64, u32)> = d.into_iter().collect();
            v.sort();
            s.meta.days = v;
        }
    }
    Ok(out.into_values().collect())
}

fn val(v: ValueRef) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        // JavaScript prints whole numbers without a fraction (cost 0, not 0.0)
        ValueRef::Real(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.0e15 => json!(f as i64),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(_) => Value::Null,
    }
}

fn parse_json_text(v: &Value) -> Value {
    v.as_str()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null)
}

/// Session info in the shape `opencode session export` uses.
fn info(row: &Map<String, Value>) -> Value {
    let mut o = Map::new();
    let s = |k: &str| row.get(k).cloned().unwrap_or(Value::Null);
    o.insert("id".into(), s("id"));
    if !s("parent_id").is_null() {
        o.insert("parentID".into(), s("parent_id"));
    }
    o.insert("projectID".into(), s("project_id"));
    if !s("agent").is_null() {
        o.insert("agent".into(), s("agent"));
    }
    let model = parse_json_text(&s("model"));
    if !model.is_null() {
        o.insert("model".into(), model);
    }
    o.insert("cost".into(), s("cost"));
    o.insert(
        "tokens".into(),
        json!({
            "input": s("tokens_input"),
            "output": s("tokens_output"),
            "reasoning": s("tokens_reasoning"),
            "cache": {"read": s("tokens_cache_read"), "write": s("tokens_cache_write")}
        }),
    );
    if !s("idle_outcome").is_null() {
        o.insert("outcome".into(), s("idle_outcome"));
    }
    let mut t = Map::new();
    for (k, col) in [
        ("created", "time_created"),
        ("updated", "time_updated"),
        ("busy", "time_busy"),
        ("idle", "time_idle"),
        ("compacting", "time_compacting"),
        ("archived", "time_archived"),
        ("suspended", "time_suspended"),
        ("viewed", "time_viewed"),
    ] {
        if !s(col).is_null() {
            t.insert(k.into(), s(col));
        }
    }
    o.insert("time".into(), Value::Object(t));
    if !s("title").is_null() {
        o.insert("title".into(), s("title"));
    }
    if !s("fork_session_id").is_null() {
        let mut f = Map::new();
        f.insert("sessionID".into(), s("fork_session_id"));
        let b = parse_json_text(&s("fork_boundary"));
        if !b.is_null() {
            f.insert("boundary".into(), b);
        }
        o.insert("fork".into(), Value::Object(f));
    }
    let mut loc = Map::new();
    loc.insert("directory".into(), s("directory"));
    if s("path").as_str().is_some_and(|p| !p.is_empty()) {
        loc.insert("path".into(), s("path"));
    }
    if !s("workspace_id").is_null() {
        loc.insert("workspaceID".into(), s("workspace_id"));
    }
    o.insert("location".into(), Value::Object(loc));
    Value::Object(o)
}

fn tool_output(part: &Value) -> String {
    let st = &part["state"];
    let mut out: Vec<String> = vec![];
    if let Some(a) = st["content"].as_array() {
        for b in a {
            if let Some(t) = b["text"].as_str() {
                out.push(t.to_string());
            }
        }
    }
    if out.is_empty() {
        for k in ["output", "error"] {
            if let Some(t) = st[k].as_str() {
                out.push(t.to_string());
            }
        }
    }
    out.join("\n")
}

fn m_time(m: &Map<String, Value>) -> i64 {
    m.get("time").and_then(|t| t["created"].as_i64()).unwrap_or(0)
}

/// One session as JSONL (see the module comment).
pub fn jsonl(id: &str) -> R<Vec<u8>> {
    let mut c = open()?;
    // Read the session, messages and parts from one SQLite snapshot.
    let tx = c.transaction().ctx("开始读取 OpenCode 会话")?;
    export_snapshot(&tx, id)
}

fn export_snapshot(c: &Connection, id: &str) -> R<Vec<u8>> {
    let mut buf: Vec<u8> = Vec::new();
    let mut push = |v: Value| {
        buf.extend_from_slice(v.to_string().as_bytes());
        buf.push(b'\n');
    };
    let mut st = c
        .prepare("select * from session_v2 where id = ?1")
        .ctx("query session")?;
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let row = st
        .query_row([id], |r| {
            let mut m = Map::new();
            for (i, n) in names.iter().enumerate() {
                m.insert(n.clone(), val(r.get_ref(i)?));
            }
            Ok(m)
        })
        .map_err(|_| format!("OpenCode 里没有会话 {id}"))?;
    push(json!({"kind": "session", "info": info(&row)}));

    let mut parts: HashMap<String, Vec<(i64, Value)>> = HashMap::new();
    let mut st = c
        .prepare("select message_id, time_created, data from session_part where session_id = ?1 order by message_id, ordinal")
        .ctx("query parts")?;
    let rows = st
        .query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
        })
        .ctx("query parts")?;
    for row in rows {
        let (mid, t, data) = row.ctx("读取 OpenCode 消息内容")?;
        let v: Value = serde_json::from_str(&data).ctx("解析 OpenCode 消息内容")?;
        if !v.is_object() {
            return Err(format!("OpenCode 消息 {mid} 的内容格式无效"));
        }
        parts.entry(mid).or_default().push((t, v));
    }
    let mut st = c
        .prepare("select id, type, data from session_message where session_id = ?1 order by seq")
        .ctx("query messages")?;
    let rows = st
        .query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })
        .ctx("query messages")?;
    for row in rows {
        let (mid, ty, data) = row.ctx("读取 OpenCode 消息")?;
        let d: Map<String, Value> = serde_json::from_str(&data).ctx("解析 OpenCode 消息")?;
        let mut m = Map::new();
        m.insert("id".into(), Value::String(mid.clone()));
        m.extend(d);
        m.insert("type".into(), Value::String(ty));
        let mut own = parts.remove(&mid).unwrap_or_default();
        // Imported sessions keep parts inline; emit them as part lines like the rest.
        if own.is_empty() {
            let t = m_time(&m);
            if let Some(Value::Array(inline)) = m.get_mut("content") {
                if !inline.is_empty() {
                    own = std::mem::take(inline).into_iter().map(|p| (t, p)).collect();
                }
            }
        }
        push(json!({"kind": "message", "message": Value::Object(m)}));
        for (t, p) in own {
            let is_tool = p["type"] == "tool";
            let failed = p["state"]["status"] == "error";
            let out = if is_tool { tool_output(&p) } else { String::new() };
            push(json!({"kind": "part", "message_id": mid, "time": t, "part": p}));
            if is_tool && !out.is_empty() {
                push(json!({"kind": "tool_output", "message_id": mid, "time": t, "text": out, "error": failed}));
            }
        }
    }
    if !parts.is_empty() {
        return Err("OpenCode 有未关联到消息的内容，无法完整导出".into());
    }
    Ok(buf)
}

/// Fold the JSONL back into the `opencode session import` format.
pub fn to_import(jsonl: &[u8]) -> R<Value> {
    let mut info = Value::Null;
    let mut msgs: Vec<Value> = vec![];
    let mut idx: HashMap<String, usize> = HashMap::new();
    for l in jsonl.split(|b| *b == b'\n') {
        if l.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_slice(l).ctx("archive line")?;
        match v["kind"].as_str() {
            Some("session") => info = v["info"].clone(),
            Some("message") => {
                let m = v["message"].clone();
                idx.insert(m["id"].as_str().unwrap_or("").to_string(), msgs.len());
                msgs.push(m);
            }
            Some("part") => {
                let mid = v["message_id"].as_str().unwrap_or("");
                if let Some(&i) = idx.get(mid) {
                    if !msgs[i]["content"].is_array() {
                        msgs[i]["content"] = json!([]);
                    }
                    if let Some(a) = msgs[i]["content"].as_array_mut() {
                        a.push(v["part"].clone());
                    }
                }
            }
            _ => {}
        }
    }
    if info.is_null() {
        return Err("归档里没有会话信息".into());
    }
    Ok(json!({"info": info, "messages": msgs}))
}

fn exists(id: &str) -> R<bool> {
    open()?
        .query_row("select exists(select 1 from session_v2 where id = ?1)", [id], |row| {
            row.get(0)
        })
        .ctx("检查 OpenCode 会话是否存在")
}

fn run(args: &[&str], cwd: Option<&str>) -> R<String> {
    let mut c = Command::new(Client::OpenCode.bin());
    c.args(args);
    if let Some(d) = cwd.filter(|d| std::path::Path::new(d).is_dir()) {
        c.current_dir(d);
    }
    let o = c.output().map_err(|e| format!("无法运行 opencode：{e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        return Err(format!(
            "opencode {} 失败：{}",
            args.first().unwrap_or(&""),
            one_line(&err, 200)
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// `opencode session import` the archived copy.
pub fn restore(id: &str, jsonl: &[u8]) -> R<()> {
    if exists(id)? {
        return Err(format!("OpenCode 里已有会话 {id}，未覆盖"));
    }
    let v = to_import(jsonl)?;
    let dir = data_dir().join("tmp");
    mkdir_private(&dir).ctx("create tmp")?;
    let f = dir.join(format!("{id}.json"));
    atomic_write(&f, v.to_string().as_bytes()).ctx("write import file")?;
    // opencode files an imported session under the directory it runs in
    let dir = v["info"]["location"]["directory"].as_str().map(|s| s.to_string());
    let r = run(&["session", "import", &f.to_string_lossy()], dir.as_deref());
    let _ = std::fs::remove_file(&f);
    r?;
    if !exists(id)? {
        return Err("opencode 导入后仍找不到这个会话".into());
    }
    Ok(())
}

pub fn check_before_delete(id: &str, expected: i64) -> R<()> {
    let c = open()?;
    let (updated, children): (i64, bool) = c
        .query_row(
            "select time_updated, exists(select 1 from session_v2 where parent_id = ?1) from session_v2 where id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ctx("检查 OpenCode 会话")?;
    if updated != expected {
        return Err("OpenCode 会话还在更新，先不删".into());
    }
    if children {
        return Err("仍有 OpenCode 子会话，避免连带删除，先跳过".into());
    }
    Ok(())
}

/// `opencode session delete` (the caller archives first).
pub fn delete(id: &str) -> R<()> {
    run(&["session", "delete", id], None)?;
    if exists(id)? {
        return Err("opencode 删除后会话仍在".into());
    }
    Ok(())
}

/// Native fork through OpenCode's own API (`session.fork`): the new session keeps the
/// first `turns` prompts. Returns the new session id.
pub fn fork(id: &str, turns: usize) -> R<String> {
    let c = open()?;
    let before: Option<String> = c
        .query_row(
            "select id from session_message where session_id = ?1 and type = 'user' order by seq limit 1 offset ?2",
            rusqlite::params![id, turns as i64],
            |r| r.get(0),
        )
        .ok();
    let dir: Option<String> = c
        .query_row("select directory from session_v2 where id = ?1", [id], |r| r.get(0))
        .ok();
    let body = match &before {
        Some(m) => json!({ "before": m }).to_string(),
        None => "{}".into(),
    };
    let path = format!("/api/session/{id}/fork");
    let out = run(&["api", "--standalone", "post", &path, "--data", &body], dir.as_deref())?;
    let v: Value =
        serde_json::from_str(out.trim()).map_err(|_| format!("opencode 返回的不是 JSON：{}", one_line(&out, 200)))?;
    v["data"]["id"]
        .as_str()
        .or(v["id"].as_str())
        .map(String::from)
        .ok_or_else(|| format!("opencode 没有返回新会话 ID：{}", one_line(&out, 200)))
}

/// Rename through OpenCode's own API (`session.update`).
pub fn rename(id: &str, title: &str) -> R<()> {
    let path = format!("/api/session/{id}");
    let body = json!({ "title": title }).to_string();
    run(&["api", "--standalone", "patch", &path, "--data", &body], None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_rejects_incomplete_sessions() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "
            create table session_v2(id);
            create table session_part(session_id, message_id, time_created, ordinal, data);
            create table session_message(session_id, id, seq, type, data);
            insert into session_v2 values ('s');
            insert into session_message values ('s', 'm', 1, 'user', '{}');
            insert into session_part values ('s', 'm', 1, 1, '{}');
        ",
        )
        .unwrap();
        assert!(export_snapshot(&db, "s").is_ok());
        for sql in [
            "update session_part set data = null",
            "update session_part set data = 'invalid'",
            "update session_part set data = '{}', message_id = 'orphan'",
            "update session_part set message_id = 'm'; update session_message set data = 'invalid'",
            "update session_message set data = null",
        ] {
            db.execute_batch(sql).unwrap();
            assert!(export_snapshot(&db, "s").is_err(), "{sql}");
        }
    }

    #[test]
    fn fold_parts_into_messages() {
        let l = concat!(
            r#"{"kind":"session","info":{"id":"ses_1","location":{"directory":"/p"}}}"#,
            "\n",
            r#"{"kind":"message","message":{"id":"msg_1","type":"user","text":"hi","time":{"created":1}}}"#,
            "\n",
            r#"{"kind":"message","message":{"id":"msg_2","type":"assistant","content":[],"time":{"created":2}}}"#,
            "\n",
            r#"{"kind":"part","message_id":"msg_2","time":2,"part":{"type":"tool","name":"bash","state":{"input":{"command":"ls"}}}}"#,
            "\n",
            r#"{"kind":"tool_output","message_id":"msg_2","time":2,"text":"a b"}"#,
            "\n",
            r#"{"kind":"part","message_id":"msg_2","time":3,"part":{"type":"text","text":"done"}}"#,
            "\n"
        );
        let v = to_import(l.as_bytes()).unwrap();
        assert_eq!(v["info"]["id"], "ses_1");
        assert_eq!(v["messages"].as_array().unwrap().len(), 2);
        assert_eq!(v["messages"][1]["content"].as_array().unwrap().len(), 2);
        assert_eq!(v["messages"][1]["content"][1]["text"], "done");
    }
}
