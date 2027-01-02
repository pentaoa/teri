//! Core library for `teri`: session discovery, parsing, context analysis,
//! lossless archival, slimming, and single-path cross-agent handoff.
//!
//! Consumed by both the `teri` CLI/TUI binary and the `teri-desktop` Tauri GUI.

pub mod antigravity;
pub mod codex_handoff;
pub mod context;
pub mod gemini;
pub mod hook;
pub mod marks;
pub mod memory;
pub mod model;
pub mod native_handoff;
pub mod opencode;
pub mod ops;
pub mod pack;
pub mod parse;
pub mod pins;
pub mod policy;
pub mod prune;
pub mod util;
