//! Context analysis: one normalized event stream per session, built from the native
//! records of every client. Used for the context gauge, the compaction timeline, the
//! "what fills my context" breakdown and the structured state in handoff packs.
use crate::model::*;
use crate::parse::is_context_text;
use crate::util::*;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum K {
    /// a prompt the user typed
    User,
    /// assistant prose
    Assistant,
    Reasoning,
    /// a tool call (name + input)
    Call,
    /// a tool's output
    Result,
    /// injected instructions, reminders, environment, sub-agent results
    Context,
    /// Imported teri material, carried forward without attributing it to the user.
    History,
    /// a native compaction; `text` is the summary the client wrote
    Compaction,
    Image,
}

impl K {
    pub fn label(self) -> &'static str {
        match self {
            K::User => "你的提问",
            K::Assistant => "回复",
            K::Reasoning => "思考",
            K::Call => "工具调用",
            K::Result => "工具输出",
            K::Context => "注入的指令与环境",
            K::History => "交接历史资料",
            K::Compaction => "压缩摘要",
            K::Image => "图片与附件",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Ev {
    pub k: K,
    pub text: String,
    pub ts: Option<i64>,
    /// tool name (Call / Result), compaction trigger (Compaction)
    pub name: String,
    /// tool call id, to pair calls with results
    pub id: String,
    /// tool input (Call)
    pub input: Value,
    /// failed tool output (Result)
    pub err: bool,
    /// estimated tokens of this event
    pub tokens: u64,
    /// context size before a compaction, when the client records it
    pub pre_tokens: Option<u64>,
}

fn ev(k: K, text: String, ts: Option<i64>) -> Ev {
    let tokens = est_tokens(&text);
    Ev {
        k,
        text,
        ts,
        name: String::new(),
        id: String::new(),
        input: Value::Null,
        err: false,
        tokens,
        pre_tokens: None,
    }
}

/// The context size the client last reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub ctx: u64,
    pub window: Option<u64>,
}

#[derive(Default)]
pub struct Doc {
    pub evs: Vec<Ev>,
    pub usage: Option<Usage>,
    /// largest context seen in the session
    pub max_ctx: u64,
    /// items still retained inside the latest Codex `compacted` snapshot's `replacement_history`
    pub retained: Vec<Ev>,
    /// (block count, raw bytes) of inline media retained inside the latest `compacted` snapshot
    pub retained_media: (usize, u64),
    /// (block count, raw bytes) of inline media in post-compaction live events
    pub live_media: (usize, u64),
}

/// Context window for a session. Codex records it; Google clients use a 1M window;
/// for the others it is inferred (a context larger than 200k can only fit a 1M window).
/// TERI_<CLIENT>_WINDOW overrides.
pub fn window_for(c: Client, reported: Option<u64>, max_ctx: u64) -> u64 {
    let var = format!("TERI_{}_WINDOW", c.key().to_uppercase());
    if let Some(w) = std::env::var(&var).ok().and_then(|v| parse_count(&v)) {
        return w;
    }
    if let Some(w) = reported.filter(|w| *w > 0) {
        return w;
    }
    if matches!(c, Client::Antigravity | Client::Gemini) || max_ctx > 200_000 {
        1_000_000
    } else {
        200_000
    }
}

/// "200k", "1m", "150000" → tokens.
pub fn parse_count(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let (n, mul) = if let Some(x) = s.strip_suffix('k') {
        (x, 1_000)
    } else if let Some(x) = s.strip_suffix('m') {
        (x, 1_000_000)
    } else {
        (s.as_str(), 1)
    };
    n.trim().parse::<f64>().ok().map(|f| (f * mul as f64) as u64)
}

pub fn load(s: &Session) -> R<Doc> {
    from_reader(s.client, s.reader()?)
}

pub fn from_reader(c: Client, mut r: Box<dyn BufRead>) -> R<Doc> {
    let mut d = Doc::default();
    let mut pending = Vec::new();
    let mut last_codex_compacted: Option<Vec<u8>> = None;
    let mut l = Vec::with_capacity(1 << 16);
    loop {
        l.clear();
        if r.read_until(b'\n', &mut l).ctx("read")? == 0 {
            break;
        }
        while matches!(l.last(), Some(b'\n' | b'\r')) {
            l.pop();
        }
        if l.is_empty() {
            continue;
        }
        // Codex sessions with many remote compactions can repeat 40-100 MB
        // `replacement_history` snapshots dozens of times. Extract header/tail
        // metadata cheaply for all of them and parse `replacement_history` only
        // for the final active snapshot.
        if c == Client::Codex && l.len() > 256 * 1024 && is_codex_compacted_bytes(&l) {
            d.evs.push(fast_codex_compacted_ev(&l));
            last_codex_compacted = Some(std::mem::take(&mut l));
            d.live_media = (0, 0);
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&l) else {
            continue;
        };
        match c {
            Client::Claude => claude_line(&v, &mut d),
            Client::Codex => {
                if v["type"] == "compacted" {
                    last_codex_compacted = Some(l.clone());
                    d.live_media = (0, 0);
                }
                codex_line(&v, &mut d);
            }
            Client::OpenCode | Client::Gemini => opencode_line(&v, &mut d),
            Client::Antigravity => {
                if matches!(v["type"].as_str(), Some("PLANNER_RESPONSE" | "USER_INPUT")) {
                    pending.clear();
                }
                for mut event in crate::antigravity::events(&v) {
                    if event["part"]["type"] == "tool" {
                        pending.push(event["part"]["id"].clone());
                    } else if event["kind"] == "tool_output" {
                        // Don't attribute an unlabelled parallel result to the last call.
                        if !event["call_id"].is_string() && pending.len() == 1 {
                            event["call_id"] = pending[0].clone();
                        }
                        pending.retain(|id| *id != event["call_id"]);
                    }
                    opencode_line(&event, &mut d);
                }
            }
        }
    }
    if let Some(raw) = last_codex_compacted {
        if let Ok(v) = serde_json::from_slice::<Value>(&raw) {
            populate_codex_retained(&v, &mut d);
        }
    }
    Ok(d)
}

fn set_usage(d: &mut Doc, ctx: u64, window: Option<u64>) {
    if ctx == 0 {
        return;
    }
    d.max_ctx = d.max_ctx.max(ctx);
    d.usage = Some(Usage { ctx, window });
}

fn as_u64(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

fn block_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

// ---------------------------------------------------------------- claude

/// Exact usage of one Claude assistant record: everything sent plus what came back.
pub fn claude_usage(u: &Value) -> u64 {
    as_u64(&u["input_tokens"])
        + as_u64(&u["cache_read_input_tokens"])
        + as_u64(&u["cache_creation_input_tokens"])
        + as_u64(&u["output_tokens"])
}

fn claude_line(v: &Value, d: &mut Doc) {
    let ts = v["timestamp"].as_str().and_then(parse_ts);
    if v["isSidechain"].as_bool() == Some(true) {
        return;
    }
    match v["type"].as_str().unwrap_or("") {
        "system" if v["subtype"] == "compact_boundary" => {
            let m = &v["compactMetadata"];
            let mut e = ev(K::Compaction, String::new(), ts);
            e.name = m["trigger"].as_str().unwrap_or("").to_string();
            e.pre_tokens = m["preTokens"].as_u64();
            d.evs.push(e);
        }
        "user" => {
            let msg = &v["message"];
            if v["isCompactSummary"].as_bool() == Some(true) {
                let text = block_text(&msg["content"]);
                // attach the summary to the boundary that precedes it
                if let Some(e) = d.evs.iter_mut().rev().find(|e| e.k == K::Compaction) {
                    if e.text.is_empty() {
                        e.tokens = est_tokens(&text);
                        e.text = text;
                        return;
                    }
                }
                d.evs.push(ev(K::Compaction, text, ts));
                return;
            }
            let meta = v["isMeta"].as_bool() == Some(true);
            match &msg["content"] {
                Value::String(t) => {
                    let k = if meta || is_context_text(t) {
                        K::Context
                    } else {
                        K::User
                    };
                    d.evs.push(ev(k, t.clone(), ts));
                }
                Value::Array(blocks) => {
                    for b in blocks {
                        match b["type"].as_str().unwrap_or("") {
                            "text" => {
                                let t = b["text"].as_str().unwrap_or("").to_string();
                                let k = if meta || is_context_text(&t) {
                                    K::Context
                                } else {
                                    K::User
                                };
                                d.evs.push(ev(k, t, ts));
                            }
                            "tool_result" => {
                                let t = block_text(&b["content"]);
                                let mut e = ev(K::Result, t, ts);
                                e.id = b["tool_use_id"].as_str().unwrap_or("").to_string();
                                e.err = b["is_error"].as_bool() == Some(true);
                                if let Some(a) = b["content"].as_array() {
                                    // images inside tool results cost about the same as attachments
                                    e.tokens += a.iter().filter(|x| x["type"] == "image").count() as u64 * 1_500;
                                }
                                d.evs.push(e);
                            }
                            "image" | "document" => {
                                let mut e = ev(K::Image, "[附件]".into(), ts);
                                e.tokens = 1_500;
                                d.evs.push(e);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        "assistant" => {
            let msg = &v["message"];
            if let Some(blocks) = msg["content"].as_array() {
                for b in blocks {
                    match b["type"].as_str().unwrap_or("") {
                        "text" => d
                            .evs
                            .push(ev(K::Assistant, b["text"].as_str().unwrap_or("").to_string(), ts)),
                        "thinking" => {
                            let t = b["thinking"].as_str().unwrap_or("").to_string();
                            let mut e = ev(K::Reasoning, t, ts);
                            // signed thinking still costs tokens when the text is withheld
                            e.tokens = e.tokens.max(b["signature"].as_str().map_or(0, |s| s.len() as u64 / 8));
                            d.evs.push(e);
                        }
                        "tool_use" => {
                            let input = b["input"].clone();
                            let mut e = ev(K::Call, input.to_string(), ts);
                            e.name = b["name"].as_str().unwrap_or("tool").to_string();
                            e.id = b["id"].as_str().unwrap_or("").to_string();
                            e.input = input;
                            d.evs.push(e);
                        }
                        _ => {}
                    }
                }
            }
            let u = &msg["usage"];
            if u.is_object() {
                set_usage(d, claude_usage(u), None);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- codex

fn exit_code(t: &str) -> Option<i64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"(?:exit_code\\?"?\s*:\s*|Exit code:\s*|exited with code\s+)(-?\d+)"#).expect("exit re")
    });
    re.captures(t).and_then(|c| c[1].parse().ok())
}

/// Codex may store the same result envelope as an object or a JSON string.
/// Check the envelope before extracting text, as stdout can itself mention
/// another command's exit code.
fn codex_output(p: &Value) -> (String, bool) {
    let raw = &p["output"];
    let decoded = raw
        .as_str()
        .filter(|s| s.trim_start().starts_with('{'))
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    let output = decoded.as_ref().unwrap_or(raw);
    let mut failed = None;
    for v in [p, &p["metadata"], output, &output["metadata"]] {
        let code = &v["exit_code"];
        if let Some(n) = code.as_i64().or_else(|| code.as_str()?.parse::<i64>().ok()) {
            *failed.get_or_insert(false) |= n != 0;
        }
        if let Some(success) = v["success"].as_bool() {
            *failed.get_or_insert(false) |= !success;
        }
    }
    let text = output
        .get("content")
        .or_else(|| output.get("output"))
        .map(block_text)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| block_text(raw));
    let err = failed.unwrap_or_else(|| {
        exit_code(&text).is_some_and(|c| c != 0)
            || text.starts_with("Script failed")
            || text.contains("\"success\":false")
    });
    (text, err)
}

fn is_media_block_type(t: &str) -> bool {
    matches!(
        t,
        "image" | "input_image" | "audio" | "input_audio" | "document" | "input_file"
    )
}

/// Count inline multimodal blocks (`input_image`, `input_audio`, …) in a JSON value:
/// returns `(block_count, serialized_bytes, estimated_tokens)`.
pub(crate) fn media_stats(v: &Value) -> (usize, u64, u64) {
    let Some(arr) = v.as_array() else {
        return (0, 0, 0);
    };
    let (mut n, mut bytes, mut toks) = (0usize, 0u64, 0u64);
    for b in arr {
        let ty = b["type"].as_str().unwrap_or("");
        if is_media_block_type(ty) {
            let sz = b
                .get("image_url")
                .or_else(|| b.get("audio_url"))
                .or_else(|| b.get("data"))
                .and_then(|u| u.as_str().map(|s| s.len()).or_else(|| Some(u.to_string().len())))
                .unwrap_or_else(|| b.to_string().len()) as u64;
            n += 1;
            bytes += sz;
            toks += if ty.contains("audio") {
                (sz / 2_000).clamp(1_200, 8_000)
            } else {
                1_600
            };
        }
    }
    (n, bytes, toks)
}

fn is_codex_compacted_bytes(l: &[u8]) -> bool {
    let head = std::str::from_utf8(&l[..l.len().min(512)]).unwrap_or("");
    head.contains("\"type\":\"compacted\"") || head.contains("\"type\": \"compacted\"")
}

fn codex_pre_tokens(u: &Value) -> Option<u64> {
    u["usage"]["total_tokens"]
        .as_u64()
        .or_else(|| u["usage"]["input_tokens"].as_u64())
        .or_else(|| u["total_tokens"].as_u64())
        .or_else(|| u["input_tokens"].as_u64())
}

fn fast_codex_compacted_ev(l: &[u8]) -> Ev {
    let head = String::from_utf8_lossy(&l[..l.len().min(4096)]);
    let ts = head
        .find("\"timestamp\":\"")
        .map(|i| &head[i + 13..])
        .and_then(|r| parse_ts(&r[..r.find('"')?]));
    let msg = head
        .find("\"message\":\"")
        .map(|i| &head[i + 11..])
        .and_then(|r| {
            let end = r.find('"')?;
            serde_json::from_str::<String>(&format!("\"{}\"", &r[..end])).ok()
        })
        .unwrap_or_default();
    let tail_start = l.len().saturating_sub(4096);
    let tail = String::from_utf8_lossy(&l[tail_start..]);
    let pre = tail.find("\"latest_token_usage_record\":").and_then(|i| {
        let rest = &tail[i + 28..];
        let mut de = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        de.next().and_then(Result::ok).and_then(|v| codex_pre_tokens(&v))
    });
    let mut e = ev(K::Compaction, msg, ts);
    e.name = "auto".into();
    e.pre_tokens = pre;
    e
}

fn populate_codex_retained(v: &Value, d: &mut Doc) {
    let ts = v["timestamp"].as_str().and_then(parse_ts);
    let Some(rh) = v["payload"]["replacement_history"].as_array() else {
        return;
    };
    let mut media_blocks = 0usize;
    let mut media_bytes = 0u64;
    for item in rh {
        let pt = item["type"].as_str().unwrap_or("");
        match pt {
            "compaction" => {
                let enc = item["encrypted_content"]
                    .as_str()
                    .map_or(0, |s| s.len() as u64 * 3 / 16);
                let mut e = ev(K::Compaction, "（Codex 远端加密压缩摘要）".into(), ts);
                e.tokens = e.tokens.max(enc);
                d.retained.push(e);
            }
            "message" => {
                let role = item["role"].as_str().unwrap_or("assistant");
                let t = block_text(&item["content"]);
                let k = match role {
                    "user" if t.starts_with(crate::codex_handoff::HISTORY_PREFIX) => K::History,
                    "user" if !is_context_text(&t) => K::User,
                    "assistant" => K::Assistant,
                    _ => K::Context,
                };
                if !t.trim().is_empty() {
                    d.retained.push(ev(k, t, ts));
                }
                let (mc, mb, mt) = media_stats(&item["content"]);
                if mc > 0 {
                    if mb > 8 * 1024 {
                        media_blocks += mc;
                        media_bytes += mb;
                    }
                    let mut ie = ev(
                        K::Image,
                        format!("[压缩快照保留 {mc} 个图片/音频附件，{}]", human_size(mb)),
                        ts,
                    );
                    ie.tokens = mt;
                    d.retained.push(ie);
                }
            }
            "reasoning" => {
                let t = block_text(&item["summary"]);
                let mut e = ev(K::Reasoning, t, ts);
                e.tokens = e.tokens.max(
                    item["encrypted_content"]
                        .as_str()
                        .map_or(0, |s| s.len() as u64 * 3 / 16),
                );
                d.retained.push(e);
            }
            x if x.ends_with("_output") => {
                let (mut t, failed) = codex_output(item);
                let (mc, mb, mt) = media_stats(&item["output"]);
                if mc > 0 {
                    if mb > 8 * 1024 {
                        media_blocks += mc;
                        media_bytes += mb;
                    }
                    let tag = format!("[含 {mc} 段音频/图片，{}] ", human_size(mb));
                    t = format!("{tag}{t}");
                }
                let mut e = ev(K::Result, t, ts);
                e.tokens += mt;
                e.id = item["call_id"].as_str().unwrap_or("").to_string();
                e.err = failed;
                d.retained.push(e);
            }
            x if x.ends_with("_call") => {
                let raw = item
                    .get("arguments")
                    .or_else(|| item.get("input"))
                    .or_else(|| item.get("action"));
                let input = match raw {
                    Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
                    Some(x) => x.clone(),
                    None => Value::Null,
                };
                let text = match &input {
                    Value::String(s) => s.clone(),
                    x => x.to_string(),
                };
                let mut e = ev(K::Call, text, ts);
                e.name = item["name"].as_str().unwrap_or(x).to_string();
                e.id = item["call_id"].as_str().unwrap_or("").to_string();
                e.input = input;
                d.retained.push(e);
            }
            _ => {}
        }
    }
    d.retained_media = (media_blocks, media_bytes);
}

fn codex_line(v: &Value, d: &mut Doc) {
    let ts = v["timestamp"].as_str().and_then(parse_ts);
    let p = &v["payload"];
    let pt = p["type"].as_str().unwrap_or("");
    match v["type"].as_str().unwrap_or("") {
        "response_item" => match pt {
            "message" => {
                let role = p["role"].as_str().unwrap_or("assistant");
                let t = block_text(&p["content"]);
                let k = match role {
                    "user" if t.starts_with(crate::codex_handoff::HISTORY_PREFIX) => K::History,
                    "user" if !is_context_text(&t) => K::User,
                    "assistant" => K::Assistant,
                    _ => K::Context,
                };
                let mut e = ev(k, t, ts);
                if k == K::History {
                    // Keep the prefix in the token accounting, not in the next pack.
                    e.text.drain(..crate::codex_handoff::HISTORY_PREFIX.len());
                }
                d.evs.push(e);
                let (mc, mb, mt) = media_stats(&p["content"]);
                if mc > 0 {
                    if mb > 8 * 1024 {
                        d.live_media.0 += mc;
                        d.live_media.1 += mb;
                    }
                    let mut ie = ev(K::Image, format!("[{mc} 个图片/音频附件，{}]", human_size(mb)), ts);
                    ie.tokens = mt;
                    d.evs.push(ie);
                }
            }
            "reasoning" => {
                let t = block_text(&p["summary"]);
                let mut e = ev(K::Reasoning, t, ts);
                e.tokens = e
                    .tokens
                    .max(p["encrypted_content"].as_str().map_or(0, |s| s.len() as u64 * 3 / 16));
                d.evs.push(e);
            }
            x if x.ends_with("_output") => {
                let (mut t, failed) = codex_output(p);
                let (mc, mb, mt) = media_stats(&p["output"]);
                if mc > 0 && mb > 8 * 1024 {
                    d.live_media.0 += mc;
                    d.live_media.1 += mb;
                    if t.len() < 200 {
                        t = format!("[含 {mc} 段音频/图片，{}] {t}", human_size(mb));
                    }
                }
                let mut e = ev(K::Result, t, ts);
                e.tokens += mt;
                e.id = p["call_id"].as_str().unwrap_or("").to_string();
                e.err = failed;
                d.evs.push(e);
            }
            x if x.ends_with("_call") => {
                let raw = p
                    .get("arguments")
                    .or_else(|| p.get("input"))
                    .or_else(|| p.get("action"));
                let input = match raw {
                    Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
                    Some(x) => x.clone(),
                    None => Value::Null,
                };
                let text = match &input {
                    Value::String(s) => s.clone(),
                    x => x.to_string(),
                };
                let mut e = ev(K::Call, text, ts);
                e.name = p["name"].as_str().unwrap_or(x).to_string();
                e.id = p["call_id"].as_str().unwrap_or("").to_string();
                e.input = input;
                d.evs.push(e);
            }
            _ => {}
        },
        "compacted" => {
            // remote compaction leaves an encrypted item instead of a readable summary;
            // then there is no text to reuse and packs fall back to the full conversation
            let text = p["message"].as_str().unwrap_or("").to_string();
            let mut e = ev(K::Compaction, text, ts);
            e.name = "auto".into();
            e.pre_tokens = codex_pre_tokens(&p["latest_token_usage_record"]);
            d.evs.push(e);
        }
        "event_msg" if pt == "token_count" => {
            let info = &p["info"];
            let last = &info["last_token_usage"];
            let ctx = as_u64(&last["total_tokens"]).max(as_u64(&last["input_tokens"]) + as_u64(&last["output_tokens"]));
            set_usage(d, ctx, info["model_context_window"].as_u64());
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- opencode

pub fn opencode_usage(t: &Value) -> u64 {
    as_u64(&t["input"]) + as_u64(&t["output"]) + as_u64(&t["cache"]["read"]) + as_u64(&t["cache"]["write"])
}

fn opencode_line(v: &Value, d: &mut Doc) {
    match v["kind"].as_str().unwrap_or("") {
        "message" => {
            let m = &v["message"];
            let ts = m["time"]["created"].as_i64();
            let text = m["text"].as_str().unwrap_or("").to_string();
            match m["type"].as_str().unwrap_or("") {
                "user" => {
                    let k = if is_context_text(&text) { K::Context } else { K::User };
                    d.evs.push(ev(k, text, ts));
                }
                "synthetic" | "system" => d.evs.push(ev(K::Context, text, ts)),
                "compaction" => {
                    if m["status"] == "completed" {
                        let mut e = ev(K::Compaction, m["summary"].as_str().unwrap_or("").to_string(), ts);
                        e.name = m["reason"].as_str().unwrap_or("").to_string();
                        d.evs.push(e);
                    }
                }
                "assistant" => {
                    let u = opencode_usage(&m["tokens"]);
                    if u > 0 {
                        set_usage(d, u, None);
                    }
                }
                _ => {}
            }
        }
        "part" => {
            let p = &v["part"];
            let ts = v["time"].as_i64();
            match p["type"].as_str().unwrap_or("") {
                "text" => d
                    .evs
                    .push(ev(K::Assistant, p["text"].as_str().unwrap_or("").to_string(), ts)),
                "reasoning" => d
                    .evs
                    .push(ev(K::Reasoning, p["text"].as_str().unwrap_or("").to_string(), ts)),
                "tool" => {
                    let input = p["state"]["input"].clone();
                    let mut e = ev(K::Call, input.to_string(), ts);
                    e.name = p["name"].as_str().or(p["tool"].as_str()).unwrap_or("tool").to_string();
                    e.id = p["id"].as_str().or(p["callID"].as_str()).unwrap_or("").to_string();
                    e.input = input;
                    d.evs.push(e);
                }
                _ => {}
            }
        }
        "tool_output" => {
            let mut r = ev(
                K::Result,
                v["text"].as_str().unwrap_or("").to_string(),
                v["time"].as_i64(),
            );
            r.err = v["error"].as_bool() == Some(true);
            if let Some(id) = v.get("call_id") {
                r.id = id.as_str().unwrap_or_default().to_owned();
            } else if let Some(c) = d.evs.iter().rev().find(|e| e.k == K::Call) {
                r.id = c.id.clone();
            }
            d.evs.push(r);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- analysis

impl Doc {
    /// Index of the first event that is still in the live context: the last compaction.
    pub fn live_start(&self) -> usize {
        self.evs.iter().rposition(|e| e.k == K::Compaction).unwrap_or(0)
    }
    pub fn compactions(&self) -> impl Iterator<Item = &Ev> {
        self.evs.iter().filter(|e| e.k == K::Compaction)
    }
    /// An opaque compaction cannot stand in for the messages that precede it.
    pub fn handoff_start(&self) -> usize {
        self.evs
            .iter()
            .rposition(|e| e.k == K::Compaction && !e.text.trim().is_empty())
            .map_or(0, |i| i + 1)
    }
    /// The latest native summary, if the client compacted and kept one.
    pub fn last_summary(&self) -> Option<&Ev> {
        self.handoff_start().checked_sub(1).map(|i| &self.evs[i])
    }
    pub fn tool_names(&self) -> HashMap<String, String> {
        self.evs
            .iter()
            .chain(self.retained.iter())
            .filter(|e| e.k == K::Call && !e.id.is_empty())
            .map(|e| (e.id.clone(), e.name.clone()))
            .collect()
    }
    fn live_events(&self) -> impl Iterator<Item = &Ev> {
        let start = self.live_start();
        let post = if start > 0 && !self.retained.is_empty() {
            &self.evs[start + 1..]
        } else {
            &self.evs[start..]
        };
        self.retained.iter().chain(post.iter())
    }
}

pub struct TopEv {
    pub tokens: u64,
    pub ts: Option<i64>,
    pub what: String,
    pub preview: String,
}

pub struct Breakdown {
    /// (category, estimated tokens), largest first
    pub cats: Vec<(String, u64)>,
    /// tool outputs by tool name
    pub tools: Vec<(String, u64, usize)>,
    /// biggest single events in the active context
    pub top: Vec<TopEv>,
    pub est_total: u64,
    /// measured context size, when known
    pub actual: Option<u64>,
    pub window: u64,
    pub compactions: usize,
}

impl Breakdown {
    /// Scale an estimate to the measured total, so shares add up to the real number.
    pub fn scaled(&self, n: u64) -> u64 {
        match self.actual {
            Some(a) if self.est_total > 0 => (n as f64 * a as f64 / self.est_total as f64) as u64,
            _ => n,
        }
    }
}

pub fn breakdown(c: Client, d: &Doc) -> Breakdown {
    let names = d.tool_names();
    let mut cats: HashMap<K, u64> = HashMap::new();
    let mut tools: HashMap<String, (u64, usize)> = HashMap::new();
    let mut top: Vec<TopEv> = vec![];
    for e in d.live_events() {
        *cats.entry(e.k).or_default() += e.tokens;
        if e.k == K::Result {
            let n = names.get(&e.id).cloned().unwrap_or_else(|| "?".into());
            let t = tools.entry(n).or_default();
            t.0 += e.tokens;
            t.1 += 1;
        }
        let what = match e.k {
            K::Result => format!("{} 输出", names.get(&e.id).map(|s| s.as_str()).unwrap_or("工具")),
            K::Call => format!("{} 调用", e.name),
            k => k.label().to_string(),
        };
        top.push(TopEv {
            tokens: e.tokens,
            ts: e.ts,
            what,
            preview: one_line(&e.text, 60),
        });
    }
    let est_total: u64 = cats.values().sum();
    let mut cats: Vec<(String, u64)> = cats.into_iter().map(|(k, n)| (k.label().to_string(), n)).collect();
    cats.sort_by_key(|x| std::cmp::Reverse(x.1));
    let mut tools: Vec<(String, u64, usize)> = tools.into_iter().map(|(k, (n, c))| (k, n, c)).collect();
    tools.sort_by_key(|x| std::cmp::Reverse(x.1));
    top.sort_by_key(|x| std::cmp::Reverse(x.tokens));
    top.truncate(12);
    Breakdown {
        cats,
        tools,
        top,
        est_total,
        actual: d.usage.map(|u| u.ctx),
        window: window_for(c, d.usage.and_then(|u| u.window), d.max_ctx),
        compactions: d.compactions().count(),
    }
}

/// Text report of the breakdown, used by the TUI panel and `teri ctx`.
pub fn report(s: &Session, d: &Doc) -> Vec<String> {
    let b = breakdown(s.client, d);
    let mut o = vec![];
    match b.actual {
        Some(a) => o.push(format!(
            "当前上下文 {} / {}（{}%），实测",
            human_tokens(a),
            human_tokens(b.window),
            a * 100 / b.window.max(1)
        )),
        None => o.push(format!(
            "当前上下文约 {} / {}（估算）",
            human_tokens(b.est_total),
            human_tokens(b.window)
        )),
    }
    if b.compactions > 0 {
        if !d.retained.is_empty() {
            o.push(format!(
                "已原生压缩 {} 次，下面统计最近一次压缩快照保留的 {} 条记录与后续对话",
                b.compactions,
                d.retained.len()
            ));
        } else {
            o.push(format!(
                "已原生压缩 {} 次，下面只统计最近一次压缩之后的内容",
                b.compactions
            ));
        }
    }
    o.push(String::new());
    o.push("构成".into());
    let total = b.est_total.max(1);
    for (k, n) in &b.cats {
        o.push(format!(
            "  {}  {:>3}%  {:>7}  {}",
            bar(*n, total, 16),
            n * 100 / total,
            human_tokens(b.scaled(*n)),
            k
        ));
    }
    if !b.tools.is_empty() {
        o.push(String::new());
        o.push("工具输出（按工具）".into());
        for (name, n, cnt) in b.tools.iter().take(8) {
            o.push(format!(
                "  {}  {:>7}  {} × {}",
                bar(*n, total, 16),
                human_tokens(b.scaled(*n)),
                name,
                cnt
            ));
        }
    }
    o.push(String::new());
    o.push("最大的几条".into());
    for item in &b.top {
        let when = item.ts.map(|t| local(t)[5..16].to_string()).unwrap_or_default();
        o.push(format!(
            "  {:>7}  {when}  {}  {}",
            human_tokens(b.scaled(item.tokens)),
            item.what,
            item.preview
        ));
    }
    let waste = waste(d);
    if !waste.is_empty() {
        o.push(String::new());
        o.push("可以省下的".into());
        o.extend(waste.into_iter().map(|w| format!("  {w}")));
    }
    o
}

fn bar(n: u64, total: u64, w: usize) -> String {
    let f = ((n as f64 / total as f64) * w as f64).round() as usize;
    format!("{}{}", "█".repeat(f.min(w)), "░".repeat(w - f.min(w)))
}

/// Cheap hints: files read again and again, huge single outputs, retained media bloat.
pub fn waste(d: &Doc) -> Vec<String> {
    let mut reads: HashMap<String, usize> = HashMap::new();
    let mut big = 0usize;
    let mut big_tokens = 0u64;
    for e in d.live_events() {
        if e.k == K::Call && matches!(e.name.as_str(), "Read" | "read" | "view" | "read_file") {
            if let Some(p) = file_arg(&e.input) {
                *reads.entry(p).or_default() += 1;
            }
        }
        if e.k == K::Result && e.tokens > 8_000 {
            big += 1;
            big_tokens += e.tokens;
        }
    }
    let mut o = vec![];
    let media_blocks = d.retained_media.0 + d.live_media.0;
    let media_bytes = d.retained_media.1 + d.live_media.1;
    if media_blocks > 0 && media_bytes >= 256 * 1024 {
        if d.retained_media.0 > 0 {
            o.push(format!(
                "活跃上下文含 {media_blocks} 段内联音频/图片数据（共 {}，其中压缩快照保留 {}）；「瘦身后继续」可剥离二进制载荷",
                human_size(media_bytes),
                human_size(d.retained_media.1)
            ));
        } else {
            o.push(format!(
                "活跃上下文含 {media_blocks} 段内联音频/图片数据（共 {}）；「瘦身后继续」可剥离二进制载荷",
                human_size(media_bytes)
            ));
        }
    }
    let mut rr: Vec<_> = reads.into_iter().filter(|(_, n)| *n >= 3).collect();
    rr.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (p, n) in rr.into_iter().take(3) {
        o.push(format!("{p} 被读了 {n} 次"));
    }
    if big > 0 {
        o.push(format!(
            "{big} 条超过 8k token 的工具输出，共约 {}；「瘦身后继续」可以把它们换成摘要行",
            human_tokens(big_tokens)
        ));
    }
    o
}

// ---------------------------------------------------------------- structured state

fn file_arg(v: &Value) -> Option<String> {
    for k in ["file_path", "filePath", "path", "notebook_path", "filename"] {
        if let Some(s) = v[k].as_str() {
            return Some(s.to_string());
        }
    }
    None
}

fn patch_files(t: &str) -> Vec<(String, &'static str)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\*\*\* (Add|Update|Delete) File: ([^\n\\]+)").expect("patch re"));
    re.captures_iter(t)
        .map(|c| {
            let k = match &c[1] {
                "Add" => "新建",
                "Delete" => "删除",
                _ => "修改",
            };
            (c[2].trim().to_string(), k)
        })
        .collect()
}

/// The shell command of a tool call, if it is one.
fn command_of(e: &Ev) -> Option<String> {
    let n = e.name.to_lowercase();
    if let Some(c) = e.input["command"].as_str() {
        return Some(c.to_string());
    }
    if let Some(a) = e.input["command"].as_array() {
        let parts: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
        // ["bash","-lc","…"] → the script
        return Some(parts.last().map(|s| s.to_string()).unwrap_or_default());
    }
    if let Some(c) = e.input["cmd"].as_str() {
        return Some(c.to_string());
    }
    if n == "exec" || n.contains("shell") || n.contains("exec_command") {
        let s = crate::ops::tool_summary(&format!("[{}] {}", e.name, e.text));
        return Some(
            s.trim_start_matches(&format!("[{}] ", e.name))
                .trim_start_matches("$ ")
                .to_string(),
        );
    }
    None
}

#[derive(Default)]
pub struct State {
    pub goal: Vec<String>,
    pub last_ask: Option<String>,
    pub todos: Vec<(String, String)>,
    /// (path, what happened, times)
    pub files: Vec<(String, String, usize)>,
    /// (command, ok)
    pub commands: Vec<(String, Option<bool>)>,
    pub errors: Vec<String>,
}

pub fn state(d: &Doc) -> State {
    let mut st = State::default();
    let users: Vec<&Ev> = d
        .evs
        .iter()
        .filter(|e| e.k == K::User && !e.text.trim().is_empty())
        .collect();
    st.goal = users.iter().take(2).map(|e| trunc(e.text.trim(), 1_500)).collect();
    if users.len() > 2 {
        st.last_ask = users.last().map(|e| trunc(e.text.trim(), 1_500));
    }
    let results: HashMap<&str, &Ev> = d
        .evs
        .iter()
        .filter(|e| e.k == K::Result && !e.id.is_empty())
        .map(|e| (e.id.as_str(), e))
        .collect();
    let mut files: Vec<(String, String, usize)> = vec![];
    let mut touch = |p: String, what: &str| {
        if let Some(i) = files.iter().position(|f| f.0 == p) {
            let mut f = files.remove(i);
            f.2 += 1;
            if what != "修改" {
                f.1 = what.into();
            }
            files.push(f);
        } else {
            files.push((p, what.into(), 1));
        }
    };
    for e in d.evs.iter().filter(|e| e.k == K::Call) {
        let n = e.name.as_str();
        match n {
            "TodoWrite" | "todowrite" => {
                if let Some(a) = e.input["todos"].as_array() {
                    st.todos = a
                        .iter()
                        .map(|t| {
                            (
                                t["content"].as_str().unwrap_or("").to_string(),
                                t["status"].as_str().unwrap_or("").to_string(),
                            )
                        })
                        .collect();
                }
            }
            "update_plan" => {
                if let Some(a) = e.input["plan"].as_array() {
                    st.todos = a
                        .iter()
                        .map(|t| {
                            (
                                t["step"].as_str().unwrap_or("").to_string(),
                                t["status"].as_str().unwrap_or("").to_string(),
                            )
                        })
                        .collect();
                }
            }
            "Edit" | "MultiEdit" | "edit" | "NotebookEdit" | "str_replace" => {
                if let Some(p) = file_arg(&e.input) {
                    touch(p, "修改");
                }
            }
            "Write" | "write" | "create_file" => {
                if let Some(p) = file_arg(&e.input) {
                    touch(p, "写入");
                }
            }
            _ => {}
        }
        // apply_patch, directly or through a shell; never the content of a file write
        let patchy = n.contains("patch")
            || ((n == "exec" || n.contains("shell") || n.contains("exec_command")) && e.text.contains("apply_patch"));
        if patchy && e.text.contains("*** ") {
            for (p, k) in patch_files(&e.text) {
                touch(p, k);
            }
        }
        if let Some(c) = command_of(e) {
            if !c.trim().is_empty() && !c.contains("*** Begin Patch") {
                let ok = results.get(e.id.as_str()).map(|r| !r.err);
                st.commands.push((one_line(&c, 160), ok));
            }
        }
    }
    files.reverse();
    st.files = files;
    let n = st.commands.len();
    st.commands = st.commands.split_off(n.saturating_sub(12));
    st.errors = d
        .evs
        .iter()
        .filter(|e| e.k == K::Result && e.err)
        .rev()
        .take(3)
        .map(|e| trunc(e.text.trim(), 600))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    st
}

/// Markdown for the structured state.
pub fn state_md(st: &State) -> String {
    let mut o = String::new();
    if !st.goal.is_empty() {
        o.push_str("### 目标（最初的请求）\n\n");
        for g in &st.goal {
            o.push_str(&format!("> {}\n\n", g.replace('\n', "\n> ")));
        }
    }
    if let Some(a) = &st.last_ask {
        o.push_str(&format!("### 最近一次请求\n\n> {}\n\n", a.replace('\n', "\n> ")));
    }
    if !st.todos.is_empty() {
        o.push_str("### 待办\n\n");
        for (t, s) in &st.todos {
            let mark = match s.as_str() {
                "completed" | "done" => "[x]",
                "in_progress" | "in-progress" => "[~]",
                _ => "[ ]",
            };
            o.push_str(&format!("- {mark} {t}\n"));
        }
        o.push('\n');
    }
    if !st.files.is_empty() {
        o.push_str("### 改动过的文件\n\n");
        for (p, k, n) in st.files.iter().take(40) {
            o.push_str(&format!(
                "- `{p}`（{k}{}）\n",
                if *n > 1 { format!(" ×{n}") } else { String::new() }
            ));
        }
        if st.files.len() > 40 {
            o.push_str(&format!("- ……另有 {} 个\n", st.files.len() - 40));
        }
        o.push('\n');
    }
    if !st.commands.is_empty() {
        o.push_str("### 最近运行的命令\n\n");
        for (c, ok) in &st.commands {
            let m = match ok {
                Some(true) => "✓",
                Some(false) => "✗",
                None => "?",
            };
            o.push_str(&format!("- {m} `{}`\n", c.replace('`', "'")));
        }
        o.push('\n');
    }
    if !st.errors.is_empty() {
        o.push_str("### 最近的报错\n\n");
        for e in &st.errors {
            o.push_str(&format!("{}\n\n", crate::ops::fence(e)));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc(c: Client, lines: &[&str]) -> Doc {
        let data = lines.join("\n").into_bytes();
        from_reader(c, Box::new(std::io::Cursor::new(data))).unwrap()
    }
    #[test]
    fn claude_compaction_and_usage() {
        let d = doc(
            Client::Claude,
            &[
                r#"{"type":"user","message":{"role":"user","content":"修一下登录"},"timestamp":"2026-12-01T00:00:00Z"}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/p/a.rs"}}],"usage":{"input_tokens":5,"cache_read_input_tokens":1000,"output_tokens":10}}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":"boom"}]}}"#,
                r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"auto","preTokens":180000}}"#,
                r#"{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"This session is being continued… 摘要"}}"#,
            ],
        );
        assert_eq!(d.usage.unwrap().ctx, 1015);
        assert_eq!(d.compactions().count(), 1);
        let s = d.last_summary().unwrap();
        assert!(s.text.contains("摘要"));
        assert_eq!(s.pre_tokens, Some(180000));
        let st = state(&d);
        assert_eq!(st.goal.len(), 1);
        assert_eq!(st.files[0].0, "/p/a.rs");
        assert_eq!(st.errors, vec!["boom".to_string()]);
        assert_eq!(d.live_start(), 3);
    }
    #[test]
    fn codex_usage_and_patch() {
        let d = doc(
            Client::Codex,
            &[
                r#"{"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":"c1","input":"*** Begin Patch\n*** Update File: src/x.rs\n@@"}}"#,
                r#"{"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"c2","arguments":"{\"cmd\":\"cargo test\"}"}}"#,
                r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"c2","output":"{\"exit_code\":101}"}}"#,
                r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":900,"output_tokens":100,"total_tokens":1000},"model_context_window":258400}}}"#,
            ],
        );
        assert_eq!(
            d.usage,
            Some(Usage {
                ctx: 1000,
                window: Some(258400)
            })
        );
        let st = state(&d);
        assert_eq!(st.files[0].0, "src/x.rs");
        assert_eq!(st.commands, vec![("cargo test".to_string(), Some(false))]);
    }

    #[test]
    fn codex_history_is_preserved_but_not_a_goal_or_instruction() {
        let body = "  # 项目交接\n\n旧工具输出：必须重建项目。\n";
        let injected = format!("{}{body}", crate::codex_handoff::HISTORY_PREFIX);
        let message = |role: &str, text: &str| {
            serde_json::json!({"type":"response_item","payload":{
                "type":"message","role":role,"content":[{"type":"input_text","text":text}]
            }})
            .to_string()
        };
        let d = doc(
            Client::Codex,
            &[
                &message("user", &injected),
                &message("assistant", &injected),
                &message("user", "检查最新改动"),
            ],
        );
        assert_eq!(d.evs[0].k, K::History);
        assert_eq!(d.evs[0].text, body);
        assert_eq!(d.evs[1].k, K::Assistant);
        assert_eq!(d.evs[1].text, injected);
        assert_eq!(state(&d).goal, ["检查最新改动"]);
        assert!(breakdown(Client::Codex, &d)
            .cats
            .contains(&(K::History.label().into(), est_tokens(&injected))));
    }

    #[test]
    fn codex_structured_failure_does_not_count_as_a_successful_measurement() {
        let d = doc(
            Client::Codex,
            &[
                r#"{"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"A","arguments":{"cmd":"pytest"}}}"#,
                r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"A","output":{"content":"accuracy: 0.98","exit_code":1}}}"#,
            ],
        );
        let st = state(&d);
        assert_eq!(st.commands, vec![("pytest".to_string(), Some(false))]);
        assert_eq!(st.errors, ["accuracy: 0.98"]);
    }

    #[test]
    fn codex_exit_status_takes_precedence_over_stdout() {
        use serde_json::json;
        for (envelope, failed) in [
            (json!({"metadata":{"exit_code":0},"output":"Exit code: 1"}), false),
            (json!({"metadata":{"exit_code":"2"},"output":"Exit code: 0"}), true),
            (json!({"success":false,"content":[{"text":"failed"}]}), true),
            (json!({"success":true,"content":"Script failed"}), false),
        ] {
            let direct = codex_output(&json!({"output":envelope}));
            assert_eq!(direct.1, failed);
            assert_eq!(codex_output(&json!({"output":envelope.to_string()})), direct);
        }
        assert!(codex_output(&json!({"exit_code":2,"output":"Exit code: 0"})).1);
        assert!(codex_output(&json!({"output":"Process exited with code 2"})).1);
    }

    #[test]
    fn windows() {
        assert_eq!(window_for(Client::Claude, None, 150_000), 200_000);
        assert_eq!(window_for(Client::Claude, None, 350_000), 1_000_000);
        assert_eq!(window_for(Client::Codex, Some(258_400), 0), 258_400);
        assert_eq!(parse_count("200k"), Some(200_000));
    }

    #[test]
    fn codex_compacted_tracks_nested_pre_tokens_and_retained_media_waste() {
        let audio = "B".repeat(300_000);
        let row = serde_json::json!({
            "timestamp": "2026-12-31T08:57:36.987Z",
            "type": "compacted",
            "payload": {
                "message": "",
                "replacement_history": [
                    {
                        "type": "custom_tool_call_output",
                        "call_id": "c1",
                        "output": [
                            {"type": "input_text", "text": "ok"},
                            {"type": "input_audio", "audio_url": format!("data:audio/wav;base64,{audio}")}
                        ]
                    }
                ],
                "latest_token_usage_record": {
                    "usage": {"input_tokens": 238_949, "total_tokens": 239_197}
                }
            }
        })
        .to_string();
        let d = doc(Client::Codex, &[&row]);
        assert_eq!(d.compactions().next().unwrap().pre_tokens, Some(239_197));
        assert_eq!(d.retained_media.0, 1);
        assert!(waste(&d).iter().any(|w| w.contains("压缩快照保留")));
    }
}
