//! Managed projects, native session discovery (cached) and the local archive.
use crate::parse::{self, Limits};
use crate::util::*;
use flate2::read::MultiGzDecoder as GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- clients

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Client {
    Claude,
    Codex,
    #[serde(rename = "opencode")]
    OpenCode,
    Gemini,
    Antigravity,
}

pub const CLIENTS: [Client; 5] = [
    Client::Claude,
    Client::Codex,
    Client::OpenCode,
    Client::Gemini,
    Client::Antigravity,
];

impl Client {
    pub fn key(self) -> &'static str {
        match self {
            Client::Claude => "claude",
            Client::Codex => "codex",
            Client::OpenCode => "opencode",
            Client::Gemini => "gemini",
            Client::Antigravity => "antigravity",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Client::Claude => "Claude",
            Client::Codex => "Codex",
            Client::OpenCode => "OpenCode",
            Client::Gemini => "Gemini",
            Client::Antigravity => "Antigravity",
        }
    }
    /// Default target for a cross-product handoff.
    pub fn other(self) -> Client {
        match self {
            Client::Claude => Client::Codex,
            Client::Codex | Client::OpenCode => Client::Claude,
            Client::Gemini | Client::Antigravity => CLIENTS
                .into_iter()
                .find(|&c| c != self && c.installed())
                .unwrap_or(Client::Codex),
        }
    }
    /// Whether teri can copy / move this client's sessions between projects.
    pub fn can_copy(self) -> bool {
        matches!(self, Client::Claude | Client::Codex)
    }
    /// Google clients own their indexes and storage. Never mutate their history files.
    pub fn read_only(self) -> bool {
        matches!(self, Client::Gemini | Client::Antigravity)
    }
    pub fn installed(self) -> bool {
        self.resolve_bin().is_some()
    }
    pub fn bin(self) -> String {
        let raw = self.raw_bin();
        #[cfg(windows)]
        if let Some(p) = self.resolve_bin() {
            // Returning the resolved `.cmd` / `.exe` / MSIX path lets Command::new
            // spawn npm shims and Codex Desktop's bundled CLI directly on Windows.
            if !raw.contains('/') && !raw.contains('\\') {
                return p.to_string_lossy().into_owned();
            }
        }
        raw
    }
    fn raw_bin(self) -> String {
        let (var, def) = match self {
            Client::Claude => ("TERI_CLAUDE_BIN", "claude"),
            Client::Codex => ("TERI_CODEX_BIN", "codex"),
            Client::OpenCode => ("TERI_OPENCODE_BIN", "opencode"),
            Client::Gemini => ("TERI_GEMINI_BIN", "gemini"),
            Client::Antigravity => ("TERI_ANTIGRAVITY_BIN", "agy"),
        };
        std::env::var(var)
            .ok()
            .or_else(|| {
                if self == Client::Antigravity {
                    std::env::var("TERI_AGY_BIN").ok()
                } else {
                    None
                }
            })
            .unwrap_or_else(|| def.into())
    }
    fn resolve_bin(self) -> Option<PathBuf> {
        #[cfg(unix)]
        let executable = |p: &Path| {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        };
        #[cfg(not(unix))]
        let executable = |p: &Path| fs::metadata(p).is_ok_and(|m| m.is_file());

        let bin = self.raw_bin();
        if bin.contains('/') || (cfg!(windows) && bin.contains('\\')) {
            let p = PathBuf::from(&bin);
            return executable(&p).then_some(p);
        }
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                #[cfg(windows)]
                for ext in [".exe", ".cmd", ".bat", ""] {
                    let cand = dir.join(format!("{bin}{ext}"));
                    if executable(&cand) {
                        return Some(cand);
                    }
                }
                #[cfg(not(windows))]
                {
                    let cand = dir.join(&bin);
                    if executable(&cand) {
                        return Some(cand);
                    }
                }
            }
        }
        #[cfg(windows)]
        if self == Client::Codex && bin.eq_ignore_ascii_case("codex") {
            if let Some(p) = find_windows_codex_appx() {
                return Some(p);
            }
        }
        None
    }
}

#[cfg(windows)]
fn find_windows_codex_appx() -> Option<PathBuf> {
    let pf = std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    let apps = Path::new(&pf).join("WindowsApps");
    let mut dirs: Vec<PathBuf> = fs::read_dir(apps)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("OpenAI.Codex_"))
        })
        .collect();
    dirs.sort();
    dirs.into_iter()
        .rev()
        .map(|d| d.join(r"app\resources\codex.exe"))
        .find(|p| p.is_file())
}

pub fn claude_home() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".claude"))
}
pub fn codex_home() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".codex"))
}

/// Claude stores sessions under projects/<cwd with every non-alphanumeric char replaced by '-'>.
pub fn claude_dir_for(cwd: &str) -> PathBuf {
    let enc: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    claude_home().join("projects").join(enc)
}

// ---------------------------------------------------------------- projects

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Project {
    pub path: String,
    pub name: String,
    pub added: i64,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Registry {
    pub projects: Vec<Project>,
    #[serde(default = "yes")]
    pub auto_archive: bool,
}
fn yes() -> bool {
    true
}

impl Registry {
    fn path() -> PathBuf {
        data_dir().join("projects.json")
    }
    pub fn load() -> R<Registry> {
        let mut reg = read_json(&Self::path())?.unwrap_or(Registry {
            projects: vec![],
            auto_archive: true,
        });
        // Normalize legacy Windows verbatim prefixes (`\\?\C:\...`) in saved registries.
        let mut seen = Vec::with_capacity(reg.projects.len());
        for mut p in reg.projects {
            p.path = trim_project_path(&clean_path_str(&p.path));
            if !seen.iter().any(|x: &Project| same_path(&x.path, &p.path)) {
                seen.push(p);
            }
        }
        reg.projects = seen;
        Ok(reg)
    }
    pub fn save(&self) -> R<()> {
        mkdir_private(&data_dir()).ctx("create data dir")?;
        write_json(&Self::path(), self)
    }
    /// The registered project containing `dir` (deepest match).
    pub fn find(&self, dir: &str) -> Option<usize> {
        self.projects
            .iter()
            .enumerate()
            .filter(|(_, p)| within(dir, &p.path))
            .max_by_key(|(_, p)| p.path.len())
            .map(|(i, _)| i)
    }
    pub fn add(&mut self, dir: &str) -> (usize, bool) {
        let dir = trim_project_path(&clean_path_str(dir));
        if let Some(i) = self.projects.iter().position(|p| same_path(&p.path, &dir)) {
            return (i, false);
        }
        let name = Path::new(&dir)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.clone());
        self.projects.push(Project {
            path: dir.clone(),
            name,
            added: now_ms(),
        });
        self.projects.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.path.cmp(&b.path))
        });
        (
            self.projects.iter().position(|p| same_path(&p.path, &dir)).unwrap_or(0),
            true,
        )
    }
}

fn strip_verbatim_ref(s: &str) -> &str {
    s.strip_prefix(r"\\?\").unwrap_or(s)
}

fn is_win_like(s: &str) -> bool {
    cfg!(windows)
        || s.contains('\\')
        || (s.len() >= 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':')
}

fn trim_project_path(s: &str) -> String {
    if s == "/" {
        return s.to_string();
    }
    let b = s.as_bytes();
    if b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\') {
        return s.to_string();
    }
    if is_win_like(s) {
        s.trim_end_matches(['/', '\\']).to_string()
    } else {
        s.trim_end_matches('/').to_string()
    }
}

fn same_path(a: &str, b: &str) -> bool {
    rel_within(a, b) == Some("")
}

/// If `path` is equal to or inside `root`, returns the remaining suffix of `path`
/// (`""` when equal, or starting with `'/'` / `'\\'`).
pub fn rel_within<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    if root.is_empty() || path.is_empty() {
        return None;
    }
    if root == "/" {
        return path.starts_with('/').then(|| if path == "/" { "" } else { path });
    }
    let win = is_win_like(path) || is_win_like(root);
    if !win {
        let root = root.trim_end_matches('/');
        if path == root {
            return Some("");
        }
        return (path.starts_with(root) && path.as_bytes().get(root.len()) == Some(&b'/')).then(|| &path[root.len()..]);
    }
    let p = strip_verbatim_ref(path);
    let mut r = strip_verbatim_ref(root);
    r = r.trim_end_matches(['/', '\\']);
    if r.is_empty() {
        return None;
    }
    let is_sep = |c: char| c == '/' || c == '\\';
    let mut pi = p.char_indices().peekable();
    for rc in r.chars() {
        let (_, pc) = pi.next()?;
        let eq = if is_sep(rc) {
            is_sep(pc)
        } else {
            rc.eq_ignore_ascii_case(&pc)
        };
        if !eq {
            return None;
        }
    }
    match pi.peek().copied() {
        None => Some(""),
        Some((idx, c)) if is_sep(c) => {
            let rest = &p[idx..];
            if rest.chars().all(is_sep) {
                Some("")
            } else {
                Some(rest)
            }
        }
        _ => None,
    }
}

pub fn within(path: &str, root: &str) -> bool {
    rel_within(path, root).is_some()
}

pub fn canon(dir: &str) -> String {
    let p = expand(dir);
    let p = canonical_clean(&p).unwrap_or(p);
    trim_project_path(&clean_path_str(&p.to_string_lossy()))
}

// ---------------------------------------------------------------- sessions

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Meta {
    pub id: String,
    pub cwd: String,
    pub title: String,
    /// A native title can be passed to --name. Never expose a first-message fallback in argv.
    #[serde(default)]
    pub named: bool,
    pub first_ts: i64,
    pub last_ts: i64,
    pub msgs: u32,
    pub user_msgs: u32,
    pub tools: u32,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// messages per local day (day number, count), for the activity graph
    #[serde(default)]
    pub days: Vec<(i64, u32)>,
    /// context size the client last reported (tokens)
    #[serde(default)]
    pub ctx: u64,
    /// largest context seen in the session
    #[serde(default)]
    pub max_ctx: u64,
    /// context window the client reported (Codex only)
    #[serde(default)]
    pub window: Option<u64>,
    /// native compactions so far
    #[serde(default)]
    pub compactions: u32,
    /// parent session id for subagent / child sessions
    #[serde(default)]
    pub parent: Option<String>,
    /// what kind of child this is (agent type, "guardian", …)
    #[serde(default)]
    pub agent: Option<String>,
    /// tokens spent over the whole session, as the client recorded them
    #[serde(default)]
    pub spent: Spent,
    /// cost the client itself recorded (OpenCode only)
    #[serde(default)]
    pub cost: Option<f64>,
}

#[derive(Clone, Copy, Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct Spent {
    /// uncached input
    pub input: u64,
    /// input read from cache
    pub cached: u64,
    /// output (including reasoning)
    pub output: u64,
}

impl Spent {
    pub fn total(&self) -> u64 {
        self.input + self.cached + self.output
    }
    pub fn add(&mut self, o: &Spent) {
        self.input += o.input;
        self.cached += o.cached;
        self.output += o.output;
    }
}

impl Meta {
    fn set_ctx(&mut self, ctx: u64) {
        if ctx > 0 {
            self.ctx = ctx;
            self.max_ctx = self.max_ctx.max(ctx);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    /// never archived
    None,
    /// archive matches the live file
    Current,
    /// live file has grown or changed since the last archive
    Stale,
    /// only the archive is left; the native file is gone
    Only,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub client: Client,
    /// native file (None when only the archive is left)
    pub path: Option<PathBuf>,
    pub meta: Meta,
    pub size: u64,
    pub mtime: i64,
    pub arch: Arch,
    pub arch_size: u64,
}

impl Session {
    pub fn has_transcript(&self) -> bool {
        self.client != Client::Antigravity || self.meta.msgs > 0
    }
    pub fn can_resume(&self) -> bool {
        self.path.is_some() && (self.client != Client::Antigravity || crate::antigravity::cli_session(self))
    }

    /// An archive-only session retains the original length for restore metadata.
    /// Only live data and the current gzip payload contribute to this figure.
    pub fn storage_bytes(&self) -> u64 {
        self.arch_size
            .saturating_add(if self.path.is_some() { self.size } else { 0 })
    }

    fn size_label(&self, bytes: u64) -> String {
        let est = self.client == Client::OpenCode && self.path.is_some();
        format!("{}{}", if est { "≈" } else { "" }, human_size(bytes))
    }

    pub fn storage_label(&self) -> String {
        self.size_label(self.storage_bytes())
    }

    pub fn storage_parts(&self) -> String {
        let native = if self.path.is_some() {
            self.size_label(self.size)
        } else {
            "—".into()
        };
        let archive = if self.arch == Arch::None {
            "—".into()
        } else {
            human_size(self.arch_size)
        };
        format!("原生 {native}  归档 {archive}")
    }

    pub fn storage_breakdown(&self) -> String {
        format!("{}  合计 {}", self.storage_parts(), self.storage_label())
    }

    pub fn key(&self) -> String {
        let base = format!("{}:{}", self.client.key(), self.meta.id);
        // Codex splits one logical thread across several rollout files. The
        // continuation files keep the original session id, but carry a unique
        // segment id after `<session-id>_`. Include that segment in the key so
        // UI rows, marks, and cached lookups address the exact rollout file.
        if self.client == Client::Codex {
            if let Some(name) = self.path.as_ref().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                let marker = format!("-{}_", self.meta.id);
                if let Some(pos) = name.find(&marker) {
                    let segment = name[pos + marker.len()..].split('.').next().unwrap_or("");
                    if !segment.is_empty() {
                        return format!("{base}:{segment}");
                    }
                }
            }
        }
        base
    }
    pub fn short_id(&self) -> &str {
        let id = &self.meta.id;
        &id[..id.floor_char_boundary(id.len().min(8))]
    }
    pub fn title(&self) -> String {
        if self.meta.title.trim().is_empty() {
            "(无标题)".into()
        } else {
            one_line(&self.meta.title, 200)
        }
    }
    /// Codex keeps sessions archived with `codex archive` under `archived_sessions/`.
    pub fn native_archived(&self) -> bool {
        self.client == Client::Codex
            && self
                .path
                .as_ref()
                .is_some_and(|p| p.components().any(|c| c.as_os_str() == "archived_sessions"))
    }
    /// Open the session's JSONL, from the native file or from the archive.
    pub fn reader(&self) -> R<Box<dyn BufRead>> {
        if !self.has_transcript() {
            return Err("Antigravity 没有可读的对话正文，请在原客户端继续".into());
        }
        if self.client == Client::Gemini {
            let path = self.path.as_deref().ok_or("找不到 Gemini 会话文件")?;
            return Ok(Box::new(io::Cursor::new(crate::gemini::jsonl(path)?)));
        }
        if self.client == Client::Antigravity {
            return open_native(self.path.as_deref().ok_or("找不到 Antigravity 会话日志")?);
        }
        if self.client == Client::OpenCode && self.path.is_some() {
            let data = crate::opencode::jsonl(&self.meta.id)?;
            return Ok(Box::new(io::Cursor::new(data)));
        }
        if let Some(p) = &self.path {
            if let Ok(r) = open_native(p) {
                return Ok(r);
            }
        }
        let a = archive_file(self.client, &self.meta.id);
        let f = fs::File::open(&a).ctx(format!("打开归档 {}", a.display()))?;
        let mut r = BufReader::with_capacity(1 << 16, GzDecoder::new(f));
        if is_zstd(r.fill_buf().ctx("读取归档")?) {
            let mut raw = Vec::new();
            r.read_to_end(&mut raw).ctx("解压归档")?;
            return Ok(Box::new(io::Cursor::new(unzstd(&raw)?)));
        }
        Ok(Box::new(r))
    }
}

pub fn is_zst_path(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "zst")
}

fn is_zstd(b: &[u8]) -> bool {
    b.starts_with(&[0x28, 0xB5, 0x2F, 0xFD])
}

/// Decode every zstd frame in `raw` (Codex compresses older rollouts as `.jsonl.zst`).
pub fn unzstd(raw: &[u8]) -> R<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len() * 6);
    let mut src = raw;
    while is_zstd(src) {
        let mut d = ruzstd::decoding::StreamingDecoder::new(&mut src).map_err(|e| format!("zstd: {e}"))?;
        d.read_to_end(&mut out).ctx("zstd")?;
    }
    Ok(out)
}

/// A native session file as plain JSONL, decompressing `.zst` files in memory.
pub fn open_native(p: &Path) -> R<Box<dyn BufRead>> {
    if is_zst_path(p) {
        let raw = fs::read(p).ctx(format!("open {}", p.display()))?;
        return Ok(Box::new(io::Cursor::new(unzstd(&raw)?)));
    }
    if p.parent().and_then(|d| d.file_name()).is_some_and(|n| n == "subagents") {
        // a Claude subagent transcript is all "sidechain"; read it as a main conversation
        let raw = fs::read(p).ctx(format!("open {}", p.display()))?;
        let s = String::from_utf8_lossy(&raw).replace("\"isSidechain\":true", "\"isSidechain\":false");
        return Ok(Box::new(io::Cursor::new(s.into_bytes())));
    }
    let f = fs::File::open(p).ctx(format!("open {}", p.display()))?;
    Ok(Box::new(BufReader::with_capacity(1 << 16, f)))
}

#[derive(Serialize, Deserialize)]
struct CacheEnt {
    client: Client,
    size: u64,
    mtime: i64,
    meta: Meta,
}

#[derive(Serialize, Deserialize, Default)]
struct Cache {
    v: u32,
    files: HashMap<String, CacheEnt>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    gemini: HashMap<PathBuf, crate::gemini::Cached>,
}
const CACHE_V: u32 = 6;

fn cache_path() -> PathBuf {
    data_dir().join("index-cache.json")
}

pub(crate) fn mtime_ms(m: &fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn list_native() -> Vec<(Client, PathBuf)> {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(claude_home().join("projects")) {
        for d in rd.flatten() {
            if let Ok(rd2) = fs::read_dir(d.path()) {
                for f in rd2.flatten() {
                    let p = f.path();
                    match f.file_type() {
                        Ok(t) if t.is_file() && p.extension().is_some_and(|e| e == "jsonl") => {
                            out.push((Client::Claude, p))
                        }
                        // <session>/subagents/agent-*.jsonl
                        Ok(t) if t.is_dir() => {
                            if let Ok(rd3) = fs::read_dir(p.join("subagents")) {
                                for g in rd3.flatten() {
                                    let q = g.path();
                                    if q.extension().is_some_and(|e| e == "jsonl") {
                                        out.push((Client::Claude, q));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    fn walk(dir: &Path, out: &mut Vec<(Client, PathBuf)>, depth: u32) {
        if depth > 4 {
            return;
        }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                match e.file_type() {
                    Ok(t) if t.is_dir() => walk(&p, out, depth + 1),
                    Ok(t) if t.is_file() => {
                        let n = e.file_name();
                        let n = n.to_string_lossy();
                        if n.starts_with("rollout-") && (n.ends_with(".jsonl") || n.ends_with(".jsonl.zst")) {
                            out.push((Client::Codex, p));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    walk(&codex_home().join("sessions"), &mut out, 0);
    walk(&codex_home().join("archived_sessions"), &mut out, 3);
    out
}

fn codex_titles() -> HashMap<String, String> {
    let mut m = HashMap::new();
    if let Ok(f) = fs::File::open(codex_home().join("session_index.jsonl")) {
        for l in BufReader::new(f).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&l) {
                if let (Some(id), Some(n)) = (v["id"].as_str(), v["thread_name"].as_str()) {
                    m.insert(id.to_string(), n.to_string());
                }
            }
        }
    }
    m
}

/// (index, client, path, size, mtime) of a file whose metadata must be re-read
type Todo = (usize, Client, PathBuf, u64, i64);

/// Scan every native session on this machine (metadata cached by size + mtime) and
/// merge in sessions that only survive in the archive.
pub fn scan() -> Vec<Session> {
    let mut cache: Cache = read_json(&cache_path()).ok().flatten().unwrap_or_default();
    if cache.v != CACHE_V {
        cache = Cache {
            v: CACHE_V,
            ..Cache::default()
        };
    }
    let mut files = list_native();
    let antigravity = crate::antigravity::Index::discover();
    files.extend(antigravity.transcripts().map(|p| (Client::Antigravity, p)));
    let mut todo: Vec<Todo> = vec![];
    let mut out: Vec<Option<Session>> = vec![None; files.len()];
    for (i, (c, p)) in files.iter().enumerate() {
        let Ok(md) = fs::metadata(p) else { continue };
        let (size, mt) = (md.len(), mtime_ms(&md));
        let k = p.to_string_lossy().into_owned();
        match cache.files.get(&k) {
            Some(e) if e.size == size && e.mtime == mt && e.client == *c => {
                out[i] = Some(Session {
                    client: *c,
                    path: Some(p.clone()),
                    meta: e.meta.clone(),
                    size,
                    mtime: mt,
                    arch: Arch::None,
                    arch_size: 0,
                })
            }
            _ => todo.push((i, *c, p.clone(), size, mt)),
        }
    }
    if !todo.is_empty() {
        // Cache rollout metadata only. Thread names can change independently.
        let titles = HashMap::new();
        let n = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .min(8);
        // biggest first so the slowest file does not land last
        todo.sort_by_key(|a| std::cmp::Reverse(a.3));
        let mut buckets: Vec<Vec<Todo>> = (0..n).map(|_| vec![]).collect();
        for (j, t) in todo.into_iter().enumerate() {
            buckets[j % n].push(t);
        }
        let results: Vec<(usize, Session)> = std::thread::scope(|sc| {
            let hs: Vec<_> = buckets
                .into_iter()
                .map(|b| {
                    let titles = &titles;
                    sc.spawn(move || {
                        b.into_iter()
                            .filter_map(|(i, c, p, size, mt)| {
                                let meta = read_meta(c, &p, titles).ok()?;
                                Some((
                                    i,
                                    Session {
                                        client: c,
                                        path: Some(p),
                                        meta,
                                        size,
                                        mtime: mt,
                                        arch: Arch::None,
                                        arch_size: 0,
                                    },
                                ))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        for (i, s) in results {
            out[i] = Some(s);
        }
    }
    let mut sessions: Vec<Session> = out.into_iter().flatten().collect();
    // refresh the cache with exactly what exists now
    let mut nc = Cache {
        v: CACHE_V,
        files: HashMap::new(),
        gemini: cache.gemini,
    };
    for s in &sessions {
        if let Some(p) = &s.path {
            nc.files.insert(
                p.to_string_lossy().into_owned(),
                CacheEnt {
                    client: s.client,
                    size: s.size,
                    mtime: s.mtime,
                    meta: s.meta.clone(),
                },
            );
        }
    }
    sessions.extend(crate::gemini::scan(&mut nc.gemini));
    let _ = mkdir_private(&data_dir());
    let _ = write_json(&cache_path(), &nc);
    // OpenCode lives in SQLite; its aggregate query is fast enough to run every time
    sessions.extend(crate::opencode::scan());
    antigravity.enrich(&mut sessions);
    sessions.retain(|s| valid_id(&s.meta.id));

    // archive state
    let arch = archive_index();
    let mut seen = std::collections::HashSet::new();
    for s in sessions.iter_mut() {
        let k = (s.client, s.meta.id.clone());
        if let Some(a) = arch.get(&k) {
            s.arch_size = a.gz_size;
            s.arch = if a.size == s.size && a.mtime == s.mtime {
                Arch::Current
            } else {
                Arch::Stale
            };
        }
        seen.insert(k);
    }
    for (k, a) in arch {
        if !seen.contains(&k) {
            sessions.push(Session {
                client: a.client,
                path: None,
                meta: a.meta,
                size: a.size,
                mtime: a.mtime,
                arch: Arch::Only,
                arch_size: a.gz_size,
            });
        }
    }
    let names = codex_titles();
    for s in sessions.iter_mut().filter(|s| s.client == Client::Codex) {
        if let Some(n) = names.get(&s.meta.id).filter(|n| !n.trim().is_empty()) {
            s.meta.title = n.clone();
            s.meta.named = true;
        }
    }
    sessions.sort_by_key(|a| std::cmp::Reverse(a.meta.last_ts));
    // A source file can occasionally have a byte-identical copy under a
    // different directory. Keep the newest entry for any identical key while
    // preserving the distinct Codex rollout segments above.
    let mut seen = HashSet::new();
    sessions.retain(|s| seen.insert(s.key()));
    sessions
}

/// One native session file, without scanning everything (used by hooks).
pub fn session_at(c: Client, p: &Path) -> R<Session> {
    let md = fs::metadata(p).ctx(format!("stat {}", p.display()))?;
    let titles = if c == Client::Codex {
        codex_titles()
    } else {
        HashMap::new()
    };
    let meta = read_meta(c, p, &titles)?;
    if !valid_id(&meta.id) {
        return Err("无效的会话 ID".into());
    }
    let mut s = Session {
        client: c,
        path: Some(p.to_path_buf()),
        meta,
        size: md.len(),
        mtime: mtime_ms(&md),
        arch: Arch::None,
        arch_size: 0,
    };
    if let Some(a) = archive_index().get(&(c, s.meta.id.clone())) {
        s.arch = if a.size == s.size && a.mtime == s.mtime {
            Arch::Current
        } else {
            Arch::Stale
        };
        s.arch_size = a.gz_size;
    }
    Ok(s)
}

/// Cheap peek at `"payload":{"type":"X"` without parsing the line.
fn payload_type(l: &str) -> &str {
    for pat in ["\"payload\":{\"type\":\"", "\"payload\": {\"type\": \""] {
        if let Some(i) = l.find(pat) {
            let r = &l[i + pat.len()..];
            if let Some(j) = r.find('"') {
                return &r[..j];
            }
        }
    }
    ""
}

fn top_type(l: &str) -> &str {
    // Claude puts "type" late; search the first occurrence of "type":" at nesting depth 1.
    let b = l.as_bytes();
    let (mut depth, mut i, mut in_str) = (0i32, 0usize, false);
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
        } else {
            match c {
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                b'"' => {
                    if depth == 1 && l[i..].starts_with("\"type\":") {
                        let r = l[i + 7..].trim_start();
                        if let Some(r) = r.strip_prefix('"') {
                            return r.find('"').map(|j| &r[..j]).unwrap_or("");
                        }
                    }
                    in_str = true;
                }
                _ => {}
            }
        }
        i += 1;
    }
    ""
}

fn line_ts(l: &str) -> Option<i64> {
    let (i, n) = match l.find("\"timestamp\":\"") {
        Some(i) => (i, 13),
        None => (l.find("\"timestamp\": \"")?, 14),
    };
    let r = &l[i + n..];
    parse_ts(&r[..r.find('"')?])
}

const META_LIM: Limits = Limits {
    msg: 4_000,
    tool: 200,
    args: 200,
};

pub fn read_meta(c: Client, p: &Path, titles: &HashMap<String, String>) -> R<Meta> {
    if c == Client::Antigravity {
        return crate::antigravity::meta(p);
    }
    read_meta_from(c, p, open_native(p)?, titles)
}

fn read_meta_from(c: Client, p: &Path, mut r: impl BufRead, titles: &HashMap<String, String>) -> R<Meta> {
    let mut m = Meta::default();
    let claude_sub = c == Client::Claude && p.parent().and_then(|d| d.file_name()).is_some_and(|n| n == "subagents");
    if claude_sub {
        // the parent session id is the folder above subagents/
        m.parent = p
            .parent()
            .and_then(|d| d.parent())
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let side = p.with_extension("meta.json");
        let v: Value = fs::read(&side)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let kind = v["agentType"].as_str().unwrap_or("subagent");
        m.agent = Some(match v["description"].as_str() {
            Some(d) if !d.is_empty() => format!("{kind}：{d}"),
            _ => kind.to_string(),
        });
    }
    let mut first_user = String::new();
    let mut ai_title = String::new();
    let mut summary = String::new();
    let mut custom_title = String::new();
    let mut days: HashMap<i64, u32> = HashMap::new();
    // Claude writes one line per content block with the same message id and usage
    let mut last_msg_id = String::new();
    let mut buf = Vec::with_capacity(1 << 16);
    let bump_ts = |m: &mut Meta, ts: i64| {
        if m.first_ts == 0 || ts < m.first_ts {
            m.first_ts = ts;
        }
        if ts > m.last_ts {
            m.last_ts = ts;
        }
    };
    loop {
        buf.clear();
        let n = r.read_until(b'\n', &mut buf).ctx("read")?;
        if n == 0 {
            break;
        }
        let Ok(l) = std::str::from_utf8(&buf) else { continue };
        let l = l.trim_end();
        if l.is_empty() {
            continue;
        }
        match c {
            Client::Claude => {
                let t = top_type(l);
                match t {
                    "user" | "assistant" => {
                        let Ok(v) = serde_json::from_str::<Value>(l) else {
                            continue;
                        };
                        let pp = parse::claude(&v, META_LIM);
                        if let Some(ts) = pp.ts {
                            bump_ts(&mut m, ts);
                        }
                        if m.cwd.is_empty() {
                            if let Some(cwd) = &pp.cwd {
                                m.cwd = cwd.clone();
                            }
                        }
                        if pp.branch.as_deref().is_some_and(|b| !b.is_empty()) {
                            m.branch = pp.branch.clone();
                        }
                        if t == "assistant" && v["isSidechain"].as_bool() != Some(true) {
                            if let Some(md) = v["message"]["model"].as_str() {
                                if !md.starts_with('<') {
                                    m.model = Some(md.to_string());
                                }
                            }
                            let u = &v["message"]["usage"];
                            if u.is_object() {
                                m.set_ctx(crate::context::claude_usage(u));
                                let mid = v["message"]["id"].as_str().unwrap_or("");
                                if mid.is_empty() || mid != last_msg_id {
                                    last_msg_id = mid.to_string();
                                    let g = |k: &str| u[k].as_u64().unwrap_or(0);
                                    m.spent.add(&Spent {
                                        input: g("input_tokens") + g("cache_creation_input_tokens"),
                                        cached: g("cache_read_input_tokens"),
                                        output: g("output_tokens"),
                                    });
                                }
                            }
                        }
                        match pp.kind.as_str() {
                            "message" => {
                                m.msgs += 1;
                                if let Some(ts) = pp.ts {
                                    *days.entry(local_day(ts)).or_default() += 1;
                                }
                                if pp.role == "user" {
                                    m.user_msgs += 1;
                                    if first_user.is_empty() {
                                        first_user = pp.text.clone();
                                    }
                                }
                            }
                            "tool_call" => m.tools += 1,
                            _ => {}
                        }
                    }
                    "system" => {
                        if l.contains("\"compact_boundary\"") {
                            m.compactions += 1;
                            if let Some(ts) = line_ts(l) {
                                bump_ts(&mut m, ts);
                            }
                        }
                    }
                    "ai-title" | "custom-title" | "summary" => {
                        let Ok(v) = serde_json::from_str::<Value>(l) else {
                            continue;
                        };
                        if let Some(x) = v["customTitle"].as_str() {
                            custom_title = x.into();
                        } else if let Some(x) = v["aiTitle"].as_str() {
                            ai_title = x.into();
                        } else if let Some(x) = v["summary"].as_str() {
                            if summary.is_empty() {
                                summary = x.into();
                            }
                        }
                    }
                    _ => {
                        if let Some(ts) = line_ts(l) {
                            bump_ts(&mut m, ts);
                        }
                    }
                }
            }
            Client::OpenCode | Client::Gemini | Client::Antigravity => {}
            Client::Codex => {
                // Only inspect the header prefix; compacted lines can exceed 90 MB.
                let head = &l[..l.floor_char_boundary(l.len().min(512))];
                let t = if (head.contains("\"type\":\"session_meta\"") || head.contains("\"type\": \"session_meta\""))
                    && m.id.is_empty()
                {
                    "session_meta"
                } else if head.contains("\"type\":\"turn_context\"") || head.contains("\"type\": \"turn_context\"") {
                    "turn_context"
                } else {
                    ""
                };
                if !t.is_empty() {
                    let Ok(v) = serde_json::from_str::<Value>(l) else {
                        continue;
                    };
                    let pl = &v["payload"];
                    if t == "session_meta" {
                        m.id = pl["id"].as_str().unwrap_or("").into();
                        m.cwd = clean_path_str(pl["cwd"].as_str().unwrap_or(""));
                        m.branch = pl["git"]["branch"].as_str().map(|s| s.to_string());
                        m.parent = pl["parent_thread_id"]
                            .as_str()
                            .or_else(|| pl["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str())
                            .filter(|s| !s.is_empty())
                            .map(String::from);
                        let sa = &pl["source"]["subagent"];
                        if !sa.is_null() {
                            m.agent = Some(if let Some(o) = sa["other"].as_str() {
                                if o == "guardian" {
                                    "guardian 自动审批".into()
                                } else {
                                    o.to_string()
                                }
                            } else {
                                let ts = &sa["thread_spawn"];
                                ts["agent_role"]
                                    .as_str()
                                    .or(ts["agent_nickname"].as_str())
                                    .or(pl["agent_role"].as_str())
                                    .or(pl["agent_nickname"].as_str())
                                    .unwrap_or("subagent")
                                    .to_string()
                            });
                        }
                    } else {
                        if m.cwd.is_empty() {
                            if let Some(cwd) = pl["cwd"].as_str().filter(|s| !s.is_empty()) {
                                m.cwd = clean_path_str(cwd);
                            }
                        }
                        if let Some(md) = pl["model"].as_str() {
                            m.model = Some(md.into());
                        }
                    }
                    if let Some(ts) = line_ts(head) {
                        bump_ts(&mut m, ts);
                    }
                    continue;
                }
                if (head.contains("\"type\":\"compacted\"") || head.contains("\"type\": \"compacted\""))
                    && top_type(head) == "compacted"
                {
                    m.compactions += 1;
                    if let Some(ts) = line_ts(head) {
                        bump_ts(&mut m, ts);
                    }
                    continue;
                }
                let pt = payload_type(head);
                match pt {
                    "token_count" => {
                        let Ok(v) = serde_json::from_str::<Value>(l) else {
                            continue;
                        };
                        let info = &v["payload"]["info"];
                        let last = &info["last_token_usage"];
                        let tot = last["total_tokens"].as_u64().unwrap_or(0).max(
                            last["input_tokens"].as_u64().unwrap_or(0) + last["output_tokens"].as_u64().unwrap_or(0),
                        );
                        m.set_ctx(tot);
                        if let Some(w) = info["model_context_window"].as_u64() {
                            m.window = Some(w);
                        }
                        let t = &info["total_token_usage"];
                        if t.is_object() {
                            let g = |k: &str| t[k].as_u64().unwrap_or(0);
                            let cached = g("cached_input_tokens");
                            m.spent = Spent {
                                input: g("input_tokens").saturating_sub(cached),
                                cached,
                                output: g("output_tokens"),
                            };
                        }
                    }
                    "message" => {
                        let Ok(v) = serde_json::from_str::<Value>(l) else {
                            continue;
                        };
                        let pp = parse::codex(&v, META_LIM);
                        if let Some(ts) = pp.ts {
                            bump_ts(&mut m, ts);
                        }
                        if pp.kind == "message" {
                            m.msgs += 1;
                            if let Some(ts) = pp.ts {
                                *days.entry(local_day(ts)).or_default() += 1;
                            }
                            if pp.role == "user" {
                                m.user_msgs += 1;
                                if first_user.is_empty() {
                                    first_user = pp.text.clone();
                                }
                            }
                        }
                    }
                    x if x.ends_with("_call") => {
                        m.tools += 1;
                        if let Some(ts) = line_ts(head) {
                            bump_ts(&mut m, ts);
                        }
                    }
                    _ => {
                        if let Some(ts) = line_ts(head) {
                            bump_ts(&mut m, ts);
                        }
                    }
                }
            }
        }
    }
    if m.id.is_empty() {
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        m.id = if c == Client::Codex && stem.len() >= 36 {
            stem[stem.ceil_char_boundary(stem.len() - 36)..].to_string()
        } else {
            stem
        };
    }
    let native = match c {
        Client::Claude => [custom_title, ai_title].into_iter().find(|t| !t.trim().is_empty()),
        Client::Codex => titles.get(&m.id).filter(|t| !t.trim().is_empty()).cloned(),
        Client::OpenCode | Client::Gemini | Client::Antigravity => None,
    };
    m.named = native.is_some();
    m.title = native.unwrap_or_else(|| {
        if summary.is_empty() {
            one_line(&first_user, 120)
        } else {
            summary
        }
    });
    let mut d: Vec<(i64, u32)> = days.into_iter().collect();
    d.sort();
    m.days = d;
    Ok(m)
}

// ---------------------------------------------------------------- archive

#[derive(Serialize, Deserialize, Clone)]
pub struct ArchMeta {
    pub client: Client,
    pub src: String,
    pub size: u64,
    pub mtime: i64,
    pub sha256: String,
    pub gz_size: u64,
    pub archived_at: i64,
    pub meta: Meta,
}

pub(crate) fn valid_id(id: &str) -> bool {
    !matches!(id, "" | "." | "..") && !id.contains(['/', '\\', ':', '\0'])
}

/// Group scanned sessions into each registered project (matching deepest project root).
pub fn group(reg: &Registry, all: &[Session]) -> Vec<Vec<usize>> {
    let mut g = vec![vec![]; reg.projects.len()];
    for (i, s) in all.iter().enumerate() {
        if s.meta.user_msgs == 0 && s.arch != Arch::Only && s.client != Client::Antigravity {
            continue;
        }
        if let Some(pi) = reg.find(&s.meta.cwd) {
            g[pi].push(i);
        }
    }
    g
}

pub fn archive_root() -> PathBuf {
    data_dir().join("archive")
}
pub fn archive_file(c: Client, id: &str) -> PathBuf {
    archive_root().join(c.key()).join(format!("{id}.jsonl.gz"))
}
fn archive_meta_file(c: Client, id: &str) -> PathBuf {
    archive_root().join(c.key()).join(format!("{id}.json"))
}

pub fn archive_index() -> HashMap<(Client, String), ArchMeta> {
    let mut m = HashMap::new();
    for c in CLIENTS.into_iter().filter(|c| !c.read_only()) {
        if let Ok(rd) = fs::read_dir(archive_root().join(c.key())) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "json") {
                    if let Ok(Some(mut a)) = read_json::<ArchMeta>(&p) {
                        if !valid_id(&a.meta.id) || a.client != c || p != archive_meta_file(c, &a.meta.id) {
                            continue;
                        }
                        // A stale sidecar can outlive the gzip file. Stat during the
                        // background scan, never while painting or scrolling.
                        let Ok(md) = fs::metadata(archive_file(c, &a.meta.id)) else {
                            continue;
                        };
                        a.gz_size = md.len();
                        m.insert((c, a.meta.id.clone()), a);
                    }
                }
            }
        }
    }
    m
}

pub fn archive_bytes() -> u64 {
    fn du(p: &Path) -> u64 {
        let mut t = 0;
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                match e.file_type() {
                    Ok(ft) if ft.is_dir() => t += du(&e.path()),
                    Ok(_) => t += e.metadata().map(|m| m.len()).unwrap_or(0),
                    _ => {}
                }
            }
        }
        t
    }
    du(&archive_root())
}

/// Copy the native file into the archive (gzip, fsync, atomic rename).
/// Returns Ok(false) when the archive is already current.
pub fn archive(s: &Session) -> R<bool> {
    if s.client.read_only() || s.path.is_none() || s.arch == Arch::Current {
        return Ok(false);
    }
    let _guard = archive_lock(s)?;
    write_archive(s)?;
    Ok(true)
}

// Background archiving, hooks and manual cleanup may overlap. Keep the
// archive and its metadata together until the source has been removed.
fn archive_lock(s: &Session) -> R<fs::File> {
    if s.client.read_only() {
        return Err(format!("{} 的原生记录为只读", s.client.label()));
    }
    if !valid_id(&s.meta.id) {
        return Err("无效的会话 ID".into());
    }
    let dir = archive_root().join(s.client.key());
    mkdir_private(&dir).ctx("create archive dir")?;
    let guard = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(".archive.lock"))
        .ctx("打开归档锁")?;
    guard.lock().ctx("锁定归档")?;
    Ok(guard)
}

pub fn archive_for_delete(s: &Session) -> R<fs::File> {
    let guard = archive_lock(s)?;
    if s.client == Client::OpenCode {
        crate::opencode::check_before_delete(&s.meta.id, s.mtime)?;
    } else {
        let src = s.path.as_ref().ok_or("没有原生会话")?;
        let md = fs::metadata(src).ctx("stat")?;
        if (md.len(), mtime_ms(&md)) != (s.size, s.mtime) {
            return Err("扫描后会话已更新，先不删".into());
        }
    }
    write_archive(s)?;
    verify_before_delete(s)?;
    Ok(guard)
}

fn copy_exact_into(mut r: impl Read, expected: u64, mut on_chunk: impl FnMut(&[u8]) -> R<()>) -> R<()> {
    let mut buf = vec![0u8; 1 << 18];
    let mut rem = expected;
    while rem > 0 {
        let want = (rem.min(buf.len() as u64)) as usize;
        let n = r.read(&mut buf[..want]).ctx("read")?;
        if n == 0 {
            return Err("归档时会话文件变短，请重新扫描".into());
        }
        on_chunk(&buf[..n])?;
        rem -= n as u64;
    }
    Ok(())
}

fn write_archive(s: &Session) -> R<()> {
    let src = s.path.as_ref().ok_or("没有原生会话")?;
    let dir = archive_root().join(s.client.key());
    let tmp = dir.join(format!(".{}.tmp{}", s.meta.id, std::process::id()));
    let old: Option<ArchMeta> = read_json(&archive_meta_file(s.client, &s.meta.id)).ok().flatten();
    let dst = archive_file(s.client, &s.meta.id);
    let mut hasher = Sha256::new();
    let mut rewritten = false;

    let (size, mtime, sha, gz_size) = if s.client == Client::OpenCode {
        let data = crate::opencode::jsonl(&s.meta.id)?;
        hasher.update(&data);
        let sha = hex(&hasher.finalize());
        let out = fs::File::create(&tmp).ctx("create temp")?;
        let mut enc = GzEncoder::new(io::BufWriter::new(out), flate2::Compression::new(6));
        enc.write_all(&data).ctx("compress")?;
        let w = enc.finish().ctx("compress")?;
        let file = w.into_inner().map_err(|e| e.to_string())?;
        file.sync_all().ctx("fsync")?;
        let gz_size = file.metadata().map(|m| m.len()).unwrap_or(0);
        (s.size, s.mtime, sha, gz_size)
    } else {
        let mut f = fs::File::open(src).ctx(format!("open {}", src.display()))?;
        let md = f.metadata().ctx("stat")?;
        let (size, mtime) = (md.len(), mtime_ms(&md));
        // Append-only logs that only grew: stream-hash the prefix and compress only the new tail.
        let mut from = 0u64;
        if let Some(o) = &old {
            if o.size > 0 && o.size <= size && dst.exists() {
                copy_exact_into(&mut f, o.size, |chunk| {
                    hasher.update(chunk);
                    Ok(())
                })?;
                if hex(&hasher.clone().finalize()) == o.sha256 && fs::copy(&dst, &tmp).is_ok() {
                    from = o.size;
                } else {
                    rewritten = true;
                    hasher = Sha256::new();
                    f.seek(SeekFrom::Start(0)).ctx("seek")?;
                }
            }
        }
        let gz_res = (|| -> R<u64> {
            let out = if from > 0 {
                fs::OpenOptions::new().append(true).open(&tmp).ctx("open temp")?
            } else {
                fs::File::create(&tmp).ctx("create temp")?
            };
            let mut enc = GzEncoder::new(io::BufWriter::new(out), flate2::Compression::new(6));
            copy_exact_into(&mut f, size - from, |chunk| {
                hasher.update(chunk);
                enc.write_all(chunk).ctx("compress")
            })?;
            let w = enc.finish().ctx("compress")?;
            let file = w.into_inner().map_err(|e| e.to_string())?;
            file.sync_all().ctx("fsync")?;
            Ok(file.metadata().map(|m| m.len()).unwrap_or(0))
        })();
        let gz_size = match gz_res {
            Ok(n) => n,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        };
        (size, mtime, hex(&hasher.finalize()), gz_size)
    };
    // A shrunken or rewritten source must not silently replace the old archive.
    if let Some(old) = &old {
        if (size < old.size || rewritten) && dst.exists() {
            let keep = dir.join(format!(
                "{}.{}.{}.jsonl.gz",
                s.meta.id,
                compact_stamp(old.archived_at),
                rand_hex(4)
            ));
            fs::hard_link(&dst, keep).ctx("保留旧归档")?;
        }
    }
    fs::rename(&tmp, &dst).ctx("rename")?;
    let mut meta = s.meta.clone();
    if s.client != Client::OpenCode && size != s.size {
        // re-derive stats for the exact bytes archived
        if let Ok(f) = fs::File::open(src) {
            let r = BufReader::with_capacity(1 << 16, f.take(size));
            if let Ok(m) = read_meta_from(s.client, src, r, &HashMap::new()) {
                let title = meta.title.clone();
                let named = meta.named;
                meta = m;
                meta.title = title;
                meta.named = named;
            }
        }
    }
    let a = ArchMeta {
        client: s.client,
        src: src.to_string_lossy().into_owned(),
        size,
        mtime,
        sha256: sha,
        gz_size,
        archived_at: now_ms(),
        meta,
    };
    write_json(&archive_meta_file(s.client, &s.meta.id), &a)?;
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Validate just this archive before removing a native session. In particular,
/// an incremental archive may have inherited a damaged earlier gzip member.
fn verify_before_delete(s: &Session) -> R<()> {
    let a: ArchMeta = read_json(&archive_meta_file(s.client, &s.meta.id))?.ok_or("归档后没找到归档记录")?;
    if (s.size, s.mtime) != (a.size, a.mtime) {
        return Err("扫描后会话已更新，先不删".into());
    }
    let f = fs::File::open(archive_file(s.client, &s.meta.id)).ctx("打开归档")?;
    let mut digest = Sha256::new();
    io::copy(&mut GzDecoder::new(f), &mut digest).ctx("校验归档")?;
    if hex(&digest.finalize()) != a.sha256 {
        return Err("归档校验失败，先不删".into());
    }
    if s.client == Client::OpenCode {
        return crate::opencode::check_before_delete(&s.meta.id, s.mtime);
    }
    let path = s.path.as_ref().ok_or("会话已不存在")?;
    let (hash, size) = sha256_file(path).ctx("校验原生会话")?;
    let md = fs::metadata(path).ctx("stat")?;
    if (md.len(), mtime_ms(&md)) != (a.size, a.mtime) || hash != a.sha256 || size != a.size {
        return Err("会话还在写入，先不删".into());
    }
    Ok(())
}

/// Put an archived session back where its client will find it.
pub fn restore(s: &Session) -> R<PathBuf> {
    let _guard = archive_lock(s)?;
    let a: ArchMeta = read_json(&archive_meta_file(s.client, &s.meta.id))?.ok_or("没有找到归档记录")?;
    let dst = PathBuf::from(&a.src);
    if s.client == Client::OpenCode {
        let f = fs::File::open(archive_file(s.client, &s.meta.id)).ctx("打开归档")?;
        let mut data = Vec::new();
        GzDecoder::new(f).read_to_end(&mut data).ctx("解压")?;
        if hex(&Sha256::digest(&data)) != a.sha256 {
            return Err("归档校验失败（SHA-256 不一致）".into());
        }
        crate::opencode::restore(&s.meta.id, &data)?;
        // import stamps a new time_updated and stores parts inline; the content is the
        // archived one, so record the new size / mtime to keep the archive current
        if let Some(n) = crate::opencode::scan().into_iter().find(|n| n.meta.id == s.meta.id) {
            let mut a = a;
            a.size = n.size;
            a.mtime = n.mtime;
            write_json(&archive_meta_file(s.client, &s.meta.id), &a)?;
        }
        return Ok(dst);
    }
    if dst.exists() {
        return Err(format!("{} 已存在，未覆盖", dst.display()));
    }
    let f = fs::File::open(archive_file(s.client, &s.meta.id)).ctx("打开归档")?;
    let mut data = Vec::new();
    GzDecoder::new(f).read_to_end(&mut data).ctx("解压")?;
    if hex(&Sha256::digest(&data)) != a.sha256 {
        return Err("归档校验失败（SHA-256 不一致）".into());
    }
    atomic_write(&dst, &data).ctx(format!("写入 {}", dst.display()))?;
    Ok(dst)
}

pub fn read_all(s: &Session) -> R<Vec<u8>> {
    let mut r = s.reader()?;
    let mut v = Vec::new();
    r.read_to_end(&mut v).ctx("read")?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    #[test]
    fn standalone_summary_and_other_client_titles_are_not_native_names() {
        let path = Path::new("same-id.jsonl");
        let names = HashMap::from([("same-id".to_string(), "Codex title".to_string())]);
        let row = br#"{"type":"summary","summary":"private transcript"}"#;
        let meta = read_meta_from(Client::Claude, path, &row[..], &names).unwrap();
        assert_eq!(meta.title, "private transcript");
        assert!(!meta.named);
        let meta = read_meta_from(Client::Codex, path, &b""[..], &names).unwrap();
        assert_eq!(meta.title, "Codex title");
        assert!(meta.named);
    }

    #[test]
    fn archive_appends_only_the_new_tail() {
        let home = std::env::temp_dir().join(format!("teri-arch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        std::env::set_var("TERI_HOME", &home);
        let src = home.join("s.jsonl");
        fs::write(&src, "{\"a\":1}\n".repeat(1000)).unwrap();
        let mk = || {
            let md = fs::metadata(&src).unwrap();
            Session {
                client: Client::Claude,
                path: Some(src.clone()),
                meta: Meta {
                    id: "t1".into(),
                    ..Default::default()
                },
                size: md.len(),
                mtime: mtime_ms(&md),
                arch: Arch::Stale,
                arch_size: 0,
            }
        };
        assert!(archive(&mk()).unwrap());
        let first = fs::metadata(archive_file(Client::Claude, "t1")).unwrap().len();
        let mut f = fs::OpenOptions::new().append(true).open(&src).unwrap();
        f.write_all(b"{\"b\":2}\n").unwrap();
        drop(f);
        assert!(archive(&mk()).unwrap());
        let second = fs::metadata(archive_file(Client::Claude, "t1")).unwrap().len();
        // the first member is kept byte for byte; a small second member follows
        assert!(second > first && second < first + 64);
        let before_rewrite = mk();
        verify_before_delete(&before_rewrite).unwrap();
        let mut s = mk();
        s.path = None;
        assert_eq!(read_all(&s).unwrap(), fs::read(&src).unwrap());
        // A same-size rewrite may retain the old timestamp on coarse filesystems.
        let modified = fs::metadata(&src).unwrap().modified().unwrap();
        let mut changed = fs::read(&src).unwrap();
        changed[2] = b'z';
        fs::write(&src, changed).unwrap();
        fs::File::options()
            .write(true)
            .open(&src)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert!(verify_before_delete(&before_rewrite).is_err());
        // a rewritten source starts a fresh archive and keeps the old one aside
        fs::write(&src, "{\"c\":3}\n".repeat(1200)).unwrap();
        assert!(archive(&mk()).unwrap());
        let mut s = mk();
        s.path = None;
        assert_eq!(read_all(&s).unwrap(), fs::read(&src).unwrap());
        let kept = fs::read_dir(archive_root().join("claude"))
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("t1.2"))
            .count();
        assert_eq!(kept, 1);
        assert!(verify_before_delete(&before_rewrite).is_err());
        // A damaged gzip member must prevent removal, even if its index still matches.
        let original = fs::read(&src).unwrap();
        fs::write(archive_file(Client::Claude, "t1"), b"broken").unwrap();
        assert!(crate::ops::delete(&mk()).is_err());
        assert_eq!(fs::read(&src).unwrap(), original);
        std::env::remove_var("TERI_HOME");
        let _ = fs::remove_dir_all(&home);
    }

    use super::*;
    #[test]
    fn session_ids_stay_in_one_component() {
        for id in ["", ".", "..", "one/two", "/absolute", "bad\0id"] {
            assert!(!valid_id(id));
        }
        assert!(valid_id("agent-123"));
    }

    #[test]
    fn top_level_type() {
        assert_eq!(
            top_type(r#"{"parentUuid":null,"message":{"type":"x"},"type":"user","uuid":"1"}"#),
            "user"
        );
        assert_eq!(top_type(r#"{"a":"\"type\":\"no\"","type":"ai-title"}"#), "ai-title");
        assert_eq!(top_type(r#"{"message": {"type": "x"}, "type": "user"}"#), "user");
        assert_eq!(
            payload_type(r#"{"type": "response_item", "payload": {"type": "message"}}"#),
            "message"
        );
    }

    #[test]
    fn codex_rollout_segments_have_unique_keys() {
        let id = "01a15ec8-c0d1-7162-af46-792125708676";
        let make = |name: &str, last_ts: i64| Session {
            client: Client::Codex,
            path: Some(PathBuf::from(name)),
            meta: Meta {
                id: id.into(),
                last_ts,
                ..Default::default()
            },
            size: 0,
            mtime: 0,
            arch: Arch::None,
            arch_size: 0,
        };
        let primary = make(&format!("rollout-2026-10-21T22-06-17-{id}.jsonl.zst"), 10);
        let continuation = make(
            &format!("rollout-2026-10-22T13-08-04-{id}_01a16202-5be1-7532-9212-4aa5974cb475.jsonl.zst"),
            20,
        );
        assert_eq!(primary.key(), format!("codex:{id}"));
        assert_eq!(
            continuation.key(),
            format!("codex:{id}:01a16202-5be1-7532-9212-4aa5974cb475")
        );
        assert_ne!(primary.key(), continuation.key());

        // If a duplicated file shares a key, the newest entry (sorted first)
        // wins while continuation segments remain separate sessions.
        let newer_copy = make(&format!("rollout-2026-10-21T22-06-17-{id}.jsonl.zst"), 30);
        let mut sessions = vec![newer_copy, primary, continuation];
        sessions.sort_by_key(|s| std::cmp::Reverse(s.meta.last_ts));
        let mut seen = HashSet::new();
        sessions.retain(|s| seen.insert(s.key()));
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].meta.last_ts, 30);
        assert_eq!(
            sessions[1].key(),
            format!("codex:{id}:01a16202-5be1-7532-9212-4aa5974cb475")
        );
    }
    #[test]
    fn within_paths() {
        assert!(within("/a/b", "/a"));
        assert!(within("/a", "/a"));
        assert!(!within("/ab", "/a"));
        assert_eq!(
            rel_within(
                r"\\?\C:\Users\alice\Documents\Codex\app\cli",
                r"C:\Users\alice\Documents\Codex"
            ),
            Some(r"\app\cli")
        );
        assert_eq!(rel_within(r"c:/Users/alice/demo", r"\\?\C:\Users\alice"), Some("/demo"));
        assert_eq!(rel_within(r"C:\Users\alice", r"\\?\C:\Users\alice\"), Some(""));
        assert!(!within(r"C:\Users\alice2", r"C:\Users\alice"));
    }
    #[test]
    fn claude_dir() {
        assert!(claude_dir_for("/home/u/projects/my_app.v2").ends_with("-home-u-projects-my-app-v2"));
    }
}
