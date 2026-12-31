//! Compaction policy across clients: read and write each client's own settings, deploy
//! teri's compaction prompt, and install the compaction hooks. Every write keeps a
//! timestamped backup of the file it changes.
//!
//! | client   | project file                     | global file                    |
//! |----------|----------------------------------|--------------------------------|
//! | Claude   | <proj>/.claude/settings.local.json | ~/.claude/settings.json      |
//! | Codex    | <proj>/.codex/config.toml (+hooks.json), trusted projects only | ~/.codex/config.toml |
//! | OpenCode | <proj>/opencode.json (+.opencode/plugins/teri.js) | ~/.config/opencode/opencode.json |
use crate::model::*;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Project(String),
    Global,
}

impl Scope {
    pub fn label(&self) -> String {
        match self {
            Scope::Project(_) => "本项目".into(),
            Scope::Global => "全局".into(),
        }
    }
}

/// None = leave it to the client's default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    pub claude_auto: Option<bool>,
    /// percent of the auto-compact window
    pub claude_pct: Option<u8>,
    /// tokens
    pub codex_limit: Option<u64>,
    pub codex_prompt: bool,
    pub opencode_auto: Option<bool>,
    /// percent of the window at which compaction starts (written as buffer = 100 - pct)
    pub opencode_pct: Option<u8>,
    pub claude_hooks: bool,
    pub codex_hooks: bool,
    /// `statusLine` runs `teri statusline`
    pub claude_status: bool,
    /// another status line is configured (switching teri on replaces it, with a backup)
    pub claude_status_other: bool,
    /// `cleanupPeriodDays`: how long Claude keeps transcripts (default 30)
    pub claude_keep_days: Option<u32>,
    /// OpenCode plugin with a native `compaction` hook that calls `teri hook`
    pub opencode_plugin: bool,
}

fn xdg_config() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(x) if !x.is_empty() => PathBuf::from(x),
        _ => home().join(".config"),
    }
}

pub fn claude_file(s: &Scope) -> PathBuf {
    match s {
        Scope::Project(p) => Path::new(p).join(".claude").join("settings.local.json"),
        Scope::Global => claude_home().join("settings.json"),
    }
}
pub fn codex_file(s: &Scope) -> PathBuf {
    match s {
        Scope::Project(p) => Path::new(p).join(".codex").join("config.toml"),
        Scope::Global => codex_home().join("config.toml"),
    }
}
pub fn codex_hooks_file(s: &Scope) -> PathBuf {
    match s {
        Scope::Project(p) => Path::new(p).join(".codex").join("hooks.json"),
        Scope::Global => codex_home().join("hooks.json"),
    }
}
pub fn opencode_plugin_file(s: &Scope) -> PathBuf {
    match s {
        Scope::Project(p) => Path::new(p).join(".opencode").join("plugins").join("teri.js"),
        Scope::Global => xdg_config().join("opencode").join("plugins").join("teri.js"),
    }
}
pub fn opencode_file(s: &Scope) -> PathBuf {
    match s {
        Scope::Project(p) => Path::new(p).join("opencode.json"),
        Scope::Global => xdg_config().join("opencode").join("opencode.json"),
    }
}

fn read_obj(p: &Path) -> R<Map<String, Value>> {
    match fs::read_to_string(p) {
        Ok(t) if t.trim().is_empty() => Ok(Map::new()),
        Ok(t) => match serde_json::from_str::<Value>(&t) {
            Ok(Value::Object(m)) => Ok(m),
            Ok(_) => Err(format!("{} 不是 JSON 对象", p.display())),
            Err(e) => Err(format!("{} 不是标准 JSON（{e}），请手动修改", p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("读取 {}：{e}", p.display())),
    }
}

fn read_toml(p: &Path) -> R<toml_edit::DocumentMut> {
    match fs::read_to_string(p) {
        Ok(t) => t
            .parse::<toml_edit::DocumentMut>()
            .map_err(|e| format!("{} 解析失败：{e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml_edit::DocumentMut::new()),
        Err(e) => Err(format!("读取 {}：{e}", p.display())),
    }
}

/// Write `data` to `p`, backing up the old file and keeping its permissions.
pub fn save(p: &Path, data: &[u8]) -> R<()> {
    let old = fs::read(p).ok();
    if old.as_deref() == Some(data) {
        return Ok(());
    }
    #[cfg(unix)]
    let mode = fs::metadata(p).map(|m| m.permissions().mode() & 0o7777).ok();
    if let Some(o) = &old {
        let bak = p.with_file_name(format!(
            "{}.teri-bak-{}",
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            compact_stamp(now_ms())
        ));
        fs::write(&bak, o).ctx(format!("备份 {}", p.display()))?;
        #[cfg(unix)]
        if let Some(m) = mode {
            let _ = fs::set_permissions(&bak, fs::Permissions::from_mode(m));
        }
    }
    atomic_write(p, data).ctx(format!("写入 {}", p.display()))?;
    #[cfg(unix)]
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode.unwrap_or(0o644)));
    Ok(())
}

fn save_obj(p: &Path, m: Map<String, Value>) -> R<()> {
    let mut b = serde_json::to_vec_pretty(&Value::Object(m)).ctx("encode")?;
    b.push(b'\n');
    save(p, &b)
}

// ---------------------------------------------------------------- hooks

fn exe() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| canonical_clean(&p).ok())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "teri".into())
}

fn sh_quote(s: &str) -> String {
    #[cfg(windows)]
    {
        format!("\"{}\"", s.replace('"', "\\\""))
    }
    #[cfg(not(windows))]
    {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The command line a hook runs: this very binary.
pub fn hook_cmd(event: &str, c: Client) -> String {
    format!("{} hook {event} --client {}", sh_quote(&exe()), c.key())
}

pub fn statusline_cmd() -> String {
    format!("{} statusline", sh_quote(&exe()))
}

fn is_teri_status(v: &Value) -> bool {
    v["command"]
        .as_str()
        .is_some_and(|c| c.contains("teri") && c.ends_with(" statusline"))
}

const PLUGIN_MARK: &str = "// teri: OpenCode compaction plugin";

/// OpenCode plugin using the native `compaction` hook: it runs `teri hook pre-compact`
/// (archive + handoff checkpoint) and adds what teri prints (shared prompt, pins, working
/// state) to the summarizer's system prompt.
fn plugin_js() -> String {
    let exe = serde_json::to_string(&exe()).unwrap_or_else(|_| "\"teri\"".into());
    format!(
        r#"{PLUGIN_MARK} (installed by teri; remove it from teri's compaction policy panel)
import {{ execFileSync }} from "node:child_process"

const TERI = {exe}

export default {{
  id: "teri",
  async setup(ctx) {{
    await ctx.session.hook("compaction", async (event) => {{
      try {{
        const out = execFileSync(TERI, ["hook", "pre-compact", "--client", "opencode"], {{
          input: JSON.stringify({{ session_id: event.sessionID, cwd: ctx.location?.directory }}),
          encoding: "utf8",
          timeout: 60000,
          maxBuffer: 1 << 20,
        }})
        if (out.trim() && Array.isArray(event.system)) event.system.push({{ type: "text", text: out }})
      }} catch (e) {{
        // never block compaction
      }}
    }})
  }},
}}
"#
    )
}

fn is_teri_hook(h: &Value) -> bool {
    h["command"]
        .as_str()
        .is_some_and(|c| c.contains(" hook ") && c.contains("teri"))
}

/// Remove teri's handlers from a `hooks` object; drop groups and events left empty.
fn strip_hooks(hooks: &mut Map<String, Value>) {
    for (_, groups) in hooks.iter_mut() {
        if let Some(gs) = groups.as_array_mut() {
            for g in gs.iter_mut() {
                if let Some(hs) = g["hooks"].as_array_mut() {
                    hs.retain(|h| !is_teri_hook(h));
                }
            }
            gs.retain(|g| g["hooks"].as_array().is_none_or(|a| !a.is_empty()));
        }
    }
    hooks.retain(|_, g| g.as_array().is_none_or(|a| !a.is_empty()));
}

fn has_teri_hooks(root: &Map<String, Value>) -> bool {
    root.get("hooks").and_then(|h| h.as_object()).is_some_and(|h| {
        h.values().any(|gs| {
            gs.as_array().is_some_and(|gs| {
                gs.iter()
                    .any(|g| g["hooks"].as_array().is_some_and(|hs| hs.iter().any(is_teri_hook)))
            })
        })
    })
}

fn set_hooks(root: &mut Map<String, Value>, c: Client, on: bool) {
    let mut hooks = root
        .remove("hooks")
        .and_then(|h| match h {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default();
    strip_hooks(&mut hooks);
    if on {
        let add = |hooks: &mut Map<String, Value>, ev: &str, matcher: &str, cmd: String| {
            let g = json!({"matcher": matcher, "hooks": [{"type": "command", "command": cmd, "timeout": 60}]});
            match hooks.get_mut(ev).and_then(|v| v.as_array_mut()) {
                Some(a) => a.push(g),
                None => {
                    hooks.insert(ev.into(), json!([g]));
                }
            }
        };
        add(&mut hooks, "PreCompact", "", hook_cmd("pre-compact", c));
        add(&mut hooks, "SessionStart", "compact", hook_cmd("session-start", c));
    }
    if !hooks.is_empty() {
        root.insert("hooks".into(), Value::Object(hooks));
    }
}

// ---------------------------------------------------------------- read / write

pub fn read(scope: &Scope) -> R<Policy> {
    let mut p = Policy::default();
    let cl = read_obj(&claude_file(scope))?;
    p.claude_auto = cl.get("autoCompactEnabled").and_then(|v| v.as_bool());
    p.claude_pct = cl
        .get("env")
        .and_then(|e| e.get("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE"))
        .and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .and_then(|s| s.trim().parse().ok());
    p.claude_hooks = has_teri_hooks(&cl);
    match cl.get("statusLine") {
        Some(v) if is_teri_status(v) => p.claude_status = true,
        Some(v) if !v.is_null() => p.claude_status_other = true,
        _ => {}
    }
    p.claude_keep_days = cl
        .get("cleanupPeriodDays")
        .and_then(|v| v.as_u64())
        .map(|n| n.min(u32::MAX as u64) as u32);
    p.opencode_plugin = fs::read_to_string(opencode_plugin_file(scope)).is_ok_and(|t| t.starts_with(PLUGIN_MARK));
    let cx = read_toml(&codex_file(scope))?;
    p.codex_limit = cx
        .get("model_auto_compact_token_limit")
        .and_then(|v| v.as_integer())
        .map(|n| n as u64);
    p.codex_prompt = cx
        .get("experimental_compact_prompt_file")
        .and_then(|v| v.as_str())
        .is_some_and(|s| Path::new(s) == crate::pack::prompt_path());
    p.codex_hooks = has_teri_hooks(&read_obj(&codex_hooks_file(scope))?);
    let oc = read_obj(&opencode_file(scope))?;
    let comp = oc.get("compaction");
    p.opencode_auto = comp.and_then(|c| c.get("auto")).and_then(|v| v.as_bool());
    p.opencode_pct = comp
        .and_then(|c| c.get("buffer"))
        .and_then(|v| v.as_str())
        .and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok())
        .map(|b| (100.0 - b).round().clamp(1.0, 99.0) as u8);
    Ok(p)
}

/// Apply only what changed between `old` and `new`. Returns the files written.
pub fn write(scope: &Scope, old: &Policy, new: &Policy) -> R<Vec<PathBuf>> {
    let mut wrote = vec![];
    if old.claude_auto != new.claude_auto
        || old.claude_pct != new.claude_pct
        || old.claude_hooks != new.claude_hooks
        || old.claude_status != new.claude_status
        || old.claude_keep_days != new.claude_keep_days
    {
        let f = claude_file(scope);
        let mut m = read_obj(&f)?;
        match new.claude_auto {
            Some(b) => {
                m.insert("autoCompactEnabled".into(), json!(b));
            }
            None => {
                m.remove("autoCompactEnabled");
            }
        }
        let mut env = m
            .remove("env")
            .and_then(|e| match e {
                Value::Object(o) => Some(o),
                _ => None,
            })
            .unwrap_or_default();
        match new.claude_pct {
            Some(p) => {
                env.insert("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE".into(), json!(p.to_string()));
            }
            None => {
                env.remove("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE");
            }
        }
        if !env.is_empty() {
            m.insert("env".into(), Value::Object(env));
        }
        if old.claude_hooks != new.claude_hooks {
            set_hooks(&mut m, Client::Claude, new.claude_hooks);
        }
        if old.claude_status != new.claude_status {
            if new.claude_status {
                m.insert(
                    "statusLine".into(),
                    json!({"type": "command", "command": statusline_cmd(), "padding": 0}),
                );
            } else if m.get("statusLine").is_some_and(is_teri_status) {
                m.remove("statusLine");
            }
        }
        match new.claude_keep_days {
            Some(d) => {
                m.insert("cleanupPeriodDays".into(), json!(d.max(1)));
            }
            None => {
                m.remove("cleanupPeriodDays");
            }
        }
        save_obj(&f, m)?;
        wrote.push(f);
    }
    if old.codex_limit != new.codex_limit || old.codex_prompt != new.codex_prompt {
        let f = codex_file(scope);
        let mut d = read_toml(&f)?;
        match new.codex_limit {
            Some(n) => d["model_auto_compact_token_limit"] = toml_edit::value(n as i64),
            None => {
                d.remove("model_auto_compact_token_limit");
            }
        }
        if new.codex_prompt {
            let _ = crate::pack::prompt();
            d["experimental_compact_prompt_file"] = toml_edit::value(crate::pack::prompt_path().display().to_string());
        } else if old.codex_prompt {
            d.remove("experimental_compact_prompt_file");
        }
        save(&f, d.to_string().as_bytes())?;
        wrote.push(f);
    }
    if old.codex_hooks != new.codex_hooks {
        let f = codex_hooks_file(scope);
        let mut m = read_obj(&f)?;
        set_hooks(&mut m, Client::Codex, new.codex_hooks);
        save_obj(&f, m)?;
        wrote.push(f);
    }
    if old.opencode_plugin != new.opencode_plugin {
        let f = opencode_plugin_file(scope);
        if new.opencode_plugin {
            let _ = crate::pack::prompt();
            if let Some(d) = f.parent() {
                fs::create_dir_all(d).ctx(format!("创建 {}", d.display()))?;
            }
            if f.exists() && !fs::read_to_string(&f).is_ok_and(|t| t.starts_with(PLUGIN_MARK)) {
                return Err(format!("{} 已存在且不是 teri 写的，没有覆盖", f.display()));
            }
            save(&f, plugin_js().as_bytes())?;
        } else if fs::read_to_string(&f).is_ok_and(|t| t.starts_with(PLUGIN_MARK)) {
            fs::remove_file(&f).ctx(format!("删除 {}", f.display()))?;
        }
        wrote.push(f);
    }
    if old.opencode_auto != new.opencode_auto || old.opencode_pct != new.opencode_pct {
        let f = opencode_file(scope);
        if f.with_extension("jsonc").exists() {
            return Err(format!(
                "{} 存在，teri 不改带注释的配置，请手动设置 compaction",
                f.with_extension("jsonc").display()
            ));
        }
        let mut m = read_obj(&f)?;
        let mut c = m
            .remove("compaction")
            .and_then(|e| match e {
                Value::Object(o) => Some(o),
                _ => None,
            })
            .unwrap_or_default();
        match new.opencode_auto {
            Some(b) => {
                c.insert("auto".into(), json!(b));
            }
            None => {
                c.remove("auto");
            }
        }
        match new.opencode_pct {
            Some(p) => {
                c.insert("buffer".into(), json!(format!("{}%", 100 - p.min(99))));
            }
            None => {
                c.remove("buffer");
            }
        }
        if !c.is_empty() {
            m.insert("compaction".into(), Value::Object(c));
        }
        if !m.contains_key("$schema") && !f.exists() {
            m.insert("$schema".into(), json!("https://opencode.ai/config.json"));
        }
        save_obj(&f, m)?;
        wrote.push(f);
    }
    Ok(wrote)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hooks_roundtrip_keeps_user_hooks() {
        let mut m: Map<String, Value> = serde_json::from_str(
            r#"{"theme":"dark","hooks":{"PreCompact":[{"matcher":"","hooks":[{"type":"command","command":"echo mine"}]}]}}"#,
        )
        .unwrap();
        set_hooks(&mut m, Client::Claude, true);
        assert!(has_teri_hooks(&m));
        assert_eq!(m["hooks"]["PreCompact"].as_array().unwrap().len(), 2);
        assert_eq!(m["hooks"]["SessionStart"][0]["matcher"], "compact");
        set_hooks(&mut m, Client::Claude, false);
        assert!(!has_teri_hooks(&m));
        assert_eq!(m["hooks"]["PreCompact"][0]["hooks"][0]["command"], "echo mine");
        assert!(m["hooks"].get("SessionStart").is_none());
        assert_eq!(m["theme"], "dark");
    }
    #[test]
    fn write_and_read_back() {
        let dir = std::env::temp_dir().join(format!("teri-policy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".codex")).unwrap();
        fs::write(dir.join(".codex/config.toml"), "# mine\nmodel = \"x\"\n").unwrap();
        let s = Scope::Project(dir.display().to_string());
        let old = read(&s).unwrap();
        let new = Policy {
            claude_auto: Some(false),
            claude_pct: Some(70),
            codex_limit: Some(180_000),
            opencode_auto: Some(true),
            opencode_pct: Some(80),
            claude_status: true,
            claude_keep_days: Some(365),
            opencode_plugin: true,
            ..old.clone()
        };
        write(&s, &old, &new).unwrap();
        assert_eq!(read(&s).unwrap(), new);
        let toml = fs::read_to_string(dir.join(".codex/config.toml")).unwrap();
        assert!(toml.starts_with("# mine\nmodel = \"x\"\n"));
        let oc: Value = serde_json::from_str(&fs::read_to_string(dir.join("opencode.json")).unwrap()).unwrap();
        assert_eq!(oc["compaction"]["buffer"], "20%");
        let js = fs::read_to_string(dir.join(".opencode/plugins/teri.js")).unwrap();
        assert!(js.contains("ctx.session.hook(\"compaction\"") && js.contains("pre-compact"));
        assert!(fs::read_dir(dir.join(".codex")).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("teri-bak")));
        write(&s, &new, &Policy::default()).unwrap();
        assert_eq!(read(&s).unwrap(), Policy::default());
        let _ = fs::remove_dir_all(&dir);
    }
}
