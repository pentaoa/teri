//! Pinned messages: things that must survive every compression. Stored per session
//! in `pins.json`, with the text itself so hooks can re-inject them cheaply.
use crate::util::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Pin {
    pub fp: String,
    pub role: String,
    pub ts: Option<i64>,
    pub text: String,
    pub at: i64,
}

fn path() -> PathBuf {
    data_dir().join("pins.json")
}

pub fn load_all() -> HashMap<String, Vec<Pin>> {
    read_json(&path()).ok().flatten().unwrap_or_default()
}

pub fn for_session(key: &str) -> Vec<Pin> {
    load_all().remove(key).unwrap_or_default()
}

pub fn fingerprint(role: &str, ts: Option<i64>, text: &str) -> String {
    let head: String = text.chars().take(400).collect();
    let h = Sha256::digest(format!("{role}\u{0}{}\u{0}{head}", ts.unwrap_or(0)).as_bytes());
    h.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Pin or unpin; returns whether it is pinned afterwards.
pub fn toggle(key: &str, role: &str, ts: Option<i64>, text: &str) -> R<bool> {
    let mut all = load_all();
    let fp = fingerprint(role, ts, text);
    let list = all.entry(key.to_string()).or_default();
    let pinned = if let Some(i) = list.iter().position(|p| p.fp == fp) {
        list.remove(i);
        false
    } else {
        list.push(Pin {
            fp,
            role: role.into(),
            ts,
            text: trunc(&redact(text.trim()).0, 8_000),
            at: now_ms(),
        });
        true
    };
    if list.is_empty() {
        all.remove(key);
    }
    mkdir_private(&data_dir()).ctx("create data dir")?;
    write_json(&path(), &all)?;
    Ok(pinned)
}

/// Markdown block of a session's pins (empty when there are none).
pub fn md(pins: &[Pin], label: &str) -> String {
    if pins.is_empty() {
        return String::new();
    }
    let mut o = String::from("## 📌 钉住的内容（必须保留）\n\n");
    for p in pins {
        let who = if p.role == "user" { "你" } else { label };
        let ts = p.ts.map(local).unwrap_or_default();
        o.push_str(&format!("### {who}（{ts}）\n\n{}\n\n", p.text));
    }
    o
}
