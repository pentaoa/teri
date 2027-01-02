//! Small shared helpers: argument parsing, time, hashing, atomic files, redaction.
#![allow(dead_code)]
use regex::Regex;
use sha2::{Digest, Sha256};
use std::fmt::Display;
use std::fs;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub type R<T> = Result<T, String>;

pub trait Ctx<T> {
    fn ctx(self, msg: impl Display) -> R<T>;
}
impl<T, E: Display> Ctx<T> for Result<T, E> {
    fn ctx(self, msg: impl Display) -> R<T> {
        self.map_err(|e| format!("{msg}: {e}"))
    }
}

// ---------------------------------------------------------------- arguments

const BOOL_FLAGS: &[&str] = &[
    "all", "help", "tools", "quiet", "json", "no-tui", "yes", "write", "link",
];

pub struct Args {
    pub pos: Vec<String>,
    opts: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Args {
    pub fn parse(v: &[String]) -> Args {
        let mut a = Args {
            pos: vec![],
            opts: vec![],
            flags: vec![],
        };
        let mut i = 0;
        while i < v.len() {
            let s = &v[i];
            if s == "--" {
                a.pos.extend(v[i + 1..].iter().cloned());
                break;
            }
            if let Some(name) = s.strip_prefix("--") {
                if let Some((k, val)) = name.split_once('=') {
                    a.opts.push((k.into(), val.into()));
                } else if BOOL_FLAGS.contains(&name) || i + 1 >= v.len() {
                    a.flags.push(name.into());
                } else {
                    a.opts.push((name.into(), v[i + 1].clone()));
                    i += 1;
                }
            } else {
                a.pos.push(s.clone());
            }
            i += 1;
        }
        a
    }
    pub fn check_options(&self, opts: &[&str], flags: &[&str]) -> R<()> {
        for (name, _) in &self.opts {
            if !opts.contains(&name.as_str()) || self.all(name).len() > 1 {
                return Err(format!("未知或重复的参数 --{name}"));
            }
        }
        for name in &self.flags {
            if !flags.contains(&name.as_str()) {
                return Err(format!("未知参数或缺少值 --{name}"));
            }
        }
        Ok(())
    }
    pub fn opt(&self, k: &str) -> Option<&str> {
        self.opts.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    pub fn all(&self, k: &str) -> Vec<&str> {
        self.opts
            .iter()
            .filter(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
            .collect()
    }
    pub fn flag(&self, k: &str) -> bool {
        self.flags.iter().any(|f| f == k)
    }
    pub fn pos(&self, i: usize, what: &str) -> R<&str> {
        self.pos
            .get(i)
            .map(|s| s.as_str())
            .ok_or_else(|| format!("missing {what}"))
    }
    pub fn num(&self, k: &str, default: u64) -> R<u64> {
        match self.opt(k) {
            None => Ok(default),
            Some(v) => v.parse().map_err(|_| format!("--{k} expects a number")),
        }
    }
}

// ---------------------------------------------------------------- time

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn split_ms(ms: i64) -> (i64, i64, i64, i64, i64, i64) {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// UTC ISO-8601, e.g. 2026-12-04T01:02:03Z
pub fn iso_utc(ms: i64) -> String {
    let (y, m, d, h, mi, s) = split_ms(ms);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Offset of the system local time zone, in milliseconds.
pub fn tz_offset_ms() -> i64 {
    static OFF: OnceLock<i64> = OnceLock::new();
    *OFF.get_or_init(|| {
        #[cfg(unix)]
        unsafe {
            let t = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&t, &mut tm).is_null() {
                0
            } else {
                tm.tm_gmtoff as i64 * 1000
            }
        }
        #[cfg(windows)]
        unsafe {
            let t = libc::time(std::ptr::null_mut());
            let mut local_tm: libc::tm = std::mem::zeroed();
            let mut utc_tm: libc::tm = std::mem::zeroed();
            if libc::localtime_s(&mut local_tm, &t) != 0 || libc::gmtime_s(&mut utc_tm, &t) != 0 {
                return 0;
            }
            let local_sec = days_from_civil(
                local_tm.tm_year as i64 + 1900,
                local_tm.tm_mon as i64 + 1,
                local_tm.tm_mday as i64,
            ) * 86400
                + local_tm.tm_hour as i64 * 3600
                + local_tm.tm_min as i64 * 60
                + local_tm.tm_sec as i64;
            let utc_sec = days_from_civil(
                utc_tm.tm_year as i64 + 1900,
                utc_tm.tm_mon as i64 + 1,
                utc_tm.tm_mday as i64,
            ) * 86400
                + utc_tm.tm_hour as i64 * 3600
                + utc_tm.tm_min as i64 * 60
                + utc_tm.tm_sec as i64;
            (local_sec - utc_sec) * 1000
        }
    })
}

/// Local wall-clock time, e.g. 2026-12-04 01:29
pub fn local(ms: i64) -> String {
    let (y, m, d, h, mi, _) = split_ms(ms + tz_offset_ms());
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}")
}

/// Local (year, month, day, hour, minute, second).
pub fn local_parts(ms: i64) -> (i64, i64, i64, i64, i64, i64) {
    split_ms(ms + tz_offset_ms())
}

/// Local day number (days since epoch in local time).
pub fn local_day(ms: i64) -> i64 {
    (ms + tz_offset_ms()).div_euclid(86_400_000)
}

/// Short, human time: 刚刚 / 5 分钟前 / 今天 14:02 / 昨天 09:10 / 12-04 01:29 / 2025-12-04
pub fn ago(ms: i64, now: i64) -> String {
    if ms <= 0 {
        return "—".into();
    }
    let d = (now - ms) / 1000;
    let (y, mo, day, h, mi, _) = local_parts(ms);
    let (ny, ..) = local_parts(now);
    if d < 60 {
        "刚刚".into()
    } else if d < 3600 {
        format!("{} 分钟前", d / 60)
    } else if local_day(ms) == local_day(now) {
        format!("今天 {h:02}:{mi:02}")
    } else if local_day(ms) + 1 == local_day(now) {
        format!("昨天 {h:02}:{mi:02}")
    } else if y == ny {
        format!("{mo:02}-{day:02} {h:02}:{mi:02}")
    } else {
        format!("{y:04}-{mo:02}-{day:02}")
    }
}

pub fn human_size(b: u64) -> String {
    let f = b as f64;
    if b < 1024 {
        format!("{b} B")
    } else if f < 1024.0 * 1024.0 {
        format!("{:.0} KB", f / 1024.0)
    } else if f < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", f / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", f / 1024.0 / 1024.0 / 1024.0)
    }
}

pub fn data_dir() -> PathBuf {
    match std::env::var_os("TERI_HOME") {
        Some(p) => PathBuf::from(p),
        None => match std::env::var_os("XDG_DATA_HOME") {
            Some(x) if !x.is_empty() => PathBuf::from(x).join("teri"),
            _ => home().join(".local/share/teri"),
        },
    }
}

/// Random UUID v4 (Claude session ids).
pub fn uuid_v4() -> String {
    let h = rand_hex(16);
    let mut b: Vec<char> = h.chars().collect();
    b[12] = '4';
    b[16] = ['8', '9', 'a', 'b'][(b[16].to_digit(16).unwrap_or(0) % 4) as usize];
    let s: String = b.into_iter().collect();
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

/// UUID v7 (Codex thread ids are time-ordered).
pub fn uuid_v7() -> String {
    let ms = now_ms() as u64;
    let r = rand_hex(10);
    let mut s = format!("{:012x}", ms & 0xffff_ffff_ffff);
    s.push('7');
    s.push_str(&r[0..3]);
    let v = u8::from_str_radix(&r[3..4], 16).unwrap_or(0);
    s.push(['8', '9', 'a', 'b'][(v % 4) as usize]);
    s.push_str(&r[4..19]);
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

pub fn compact_stamp(ms: i64) -> String {
    let (y, m, d, h, mi, s) = split_ms(ms);
    format!("{y:04}{m:02}{d:02}T{h:02}{mi:02}{s:02}Z")
}

pub fn parse_ts(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |a: usize, l: usize| -> Option<i64> { s.get(a..a + l)?.parse::<i64>().ok() };
    let (y, mo, d, h, mi, se) = (n(0, 4)?, n(5, 2)?, n(8, 2)?, n(11, 2)?, n(14, 2)?, n(17, 2)?);
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let st = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let f3: String = s[st..i].chars().chain("000".chars()).take(3).collect();
        ms = f3.parse().ok()?;
    }
    let mut off = 0i64;
    if let Some(&c) = b.get(i) {
        if c == b'+' || c == b'-' {
            let sign = if c == b'+' { 1 } else { -1 };
            let oh = n(i + 1, 2)?;
            let om = s.get(i + 4..i + 6).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
            off = sign * (oh * 60 + om);
        }
    }
    Some(((days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se) - off * 60) * 1000 + ms)
}

// ---------------------------------------------------------------- hashing / random

pub fn hex(b: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(H[(x >> 4) as usize] as char);
        s.push(H[(x & 15) as usize] as char);
    }
    s
}

pub fn sha256_file(path: &Path) -> io::Result<(String, u64)> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n_total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        n_total += n as u64;
    }
    Ok((hex(&h.finalize()), n_total))
}

pub fn rand_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        if f.read_exact(&mut b).is_ok() {
            return hex(&b);
        }
    }
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let mut i = 0;
    while i < b.len() {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(now_ms() as u64);
        h.write_u32(std::process::id());
        h.write_u64(SEQ.fetch_add(1, Ordering::Relaxed));
        for byte in h.finish().to_le_bytes() {
            if i < b.len() {
                b[i] = byte;
                i += 1;
            }
        }
    }
    hex(&b)
}

// ---------------------------------------------------------------- files

/// Strip Windows verbatim path prefixes (`\\?\C:\...` -> `C:\...`, `\\?\UNC\...` -> `\\...`).
pub fn clean_path_str(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.to_string()
    }
}

pub fn canonical_clean(p: &Path) -> io::Result<PathBuf> {
    let c = fs::canonicalize(p)?;
    #[cfg(windows)]
    {
        Ok(PathBuf::from(clean_path_str(&c.to_string_lossy())))
    }
    #[cfg(not(windows))]
    {
        Ok(c)
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn expand(p: &str) -> PathBuf {
    if p == "~" {
        home()
    } else if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix(r"~\")) {
        home().join(rest)
    } else {
        PathBuf::from(p)
    }
}

/// Stream via temp file + fsync + rename (+ directory fsync on Unix, mode 0600).
pub fn atomic_write_stream(
    path: &Path,
    write_fn: impl FnOnce(&mut io::BufWriter<fs::File>) -> io::Result<()>,
) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp{}.{}", std::process::id(), rand_hex(4)));
    let res = (|| -> io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let f = opts.open(&tmp)?;
        let mut w = io::BufWriter::with_capacity(1 << 18, f);
        write_fn(&mut w)?;
        w.flush()?;
        let f = w.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Write via temp file + fsync + rename + directory fsync (mode 0600).
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    atomic_write_stream(path, |w| w.write_all(data))
}

pub fn mkdir_private(p: &Path) -> io::Result<()> {
    let mut db = fs::DirBuilder::new();
    db.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        db.mode(0o700);
    }
    db.create(p)
}

pub fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> R<Option<T>> {
    match fs::read(p) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .ctx(format!("parse {}", p.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("read {}: {e}", p.display())),
    }
}

pub fn write_json<T: serde::Serialize>(p: &Path, v: &T) -> R<()> {
    let b = serde_json::to_vec_pretty(v).ctx("encode json")?;
    atomic_write(p, &b).ctx(format!("write {}", p.display()))
}

// ---------------------------------------------------------------- text

pub fn trunc(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…[+{} bytes]", &s[..end], s.len() - end)
}

pub fn one_line(s: &str, max_chars: usize) -> String {
    let flat: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let t: String = flat.chars().take(max_chars).collect();
        format!("{t}…")
    }
}

pub fn urlenc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

pub fn urldec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------- credentials

/// Replace secrets in a (JSON-escaped) line. Replacements contain no quotes or
/// backslashes, so a valid JSON line stays valid.
pub fn redact(s: &str) -> (String, usize) {
    let (out, count) = redact_matches(s);
    (out.unwrap_or_else(|| s.to_string()), count)
}

pub fn redact_in_place(text: &mut String) {
    if let (Some(masked), _) = redact_matches(text) {
        *text = masked;
    }
}

// Compile only the full patterns whose prefixes actually occur. The prefix
// is also part of the full regex, so the two checks cannot drift apart.
struct SecretPattern {
    name: &'static str,
    source: String,
    compiled: OnceLock<Regex>,
}

fn redact_matches(s: &str) -> (Option<String>, usize) {
    static PATS: OnceLock<(regex::RegexSet, Vec<SecretPattern>)> = OnceLock::new();
    let (prefixes, patterns) = PATS.get_or_init(|| {
        let rules = [
            ("private_key", r"-----BEGIN ", r"[A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----"),
            ("anthropic_key", r"sk-ant-", r"[A-Za-z0-9_\-]{20,200}"),
            ("openai_key", r"sk-", r"(?:proj-|svcacct-|admin-)?[A-Za-z0-9_\-]{20,200}"),
            ("github_token", r"(?:ghp|gho|ghu|ghs|ghr)_", r"[A-Za-z0-9]{30,100}"),
            ("github_token", r"github_pat_", r"[A-Za-z0-9_]{30,200}"),
            ("aws_key", r"AKIA", r"[0-9A-Z]{16}"),
            ("slack_token", r"xox[abprs]-", r"[A-Za-z0-9\-]{10,200}"),
            ("tailscale_key", r"tskey-", r"[A-Za-z0-9\-]{16,200}"),
            ("bearer", r"(?i:bearer)", r"\s+[A-Za-z0-9._~+/\-]{24,500}=*"),
            ("jwt", r"eyJ", r"[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}"),
            ("assignment", r"(?i:(?:api[_-]?key|secret[_-]?key|client[_-]?secret|password|passwd|access[_-]?token|auth[_-]?token|refresh[_-]?token|private[_-]?key))", r#"(?:\\?")?\s*[:=]\s*(?:\\?")?([A-Za-z0-9_\-./+=]{12,})"#),
        ];
        let set = regex::RegexSet::new(rules.iter().map(|(_, p, _)| p)).expect("credential prefixes");
        let patterns = rules.into_iter().map(|(name, start, rest)| {
            // Capture 1 is the secret only. Keep token boundaries to avoid
            // rewriting arbitrary encrypted blobs from a native transcript.
            let source = match name {
                "assignment" => format!("(?i){start}{rest}"),
                "bearer" => format!("(?i)({start}{rest})"),
                "private_key" => format!("({start}{rest})"),
                _ => format!(r"(?:^|[^A-Za-z0-9_\-]|\\[nrtbf])({start}{rest})(?:[^A-Za-z0-9_\-]|$)"),
            };
            SecretPattern { name, source, compiled: OnceLock::new() }
        }).collect();
        (set, patterns)
    });

    let mut out: Option<String> = None;
    let mut count = 0;
    for i in prefixes.matches(s) {
        let pattern = &patterns[i];
        let re = pattern
            .compiled
            .get_or_init(|| Regex::new(&pattern.source).expect("redaction pattern"));
        let cur = out.as_deref().unwrap_or(s);
        let mut masked = String::new();
        let mut pos = 0;
        // Leave the trailing delimiter available to the next match.
        while let Some(caps) = re.captures_at(cur, pos) {
            let secret = caps.get(1).unwrap();
            masked.push_str(&cur[pos..secret.start()]);
            masked.push_str("[REDACTED:");
            masked.push_str(pattern.name);
            masked.push(']');
            pos = secret.end();
            count += 1;
        }
        if pos != 0 {
            masked.push_str(&cur[pos..]);
            out = Some(masked);
        }
    }
    (out, count)
}

/// Files that must never enter an archive or checkpoint.
pub fn is_credential_path(p: &Path) -> bool {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let exact = [
        "auth.json",
        ".netrc",
        ".npmrc",
        ".pypirc",
        "credentials",
        "credentials.json",
        ".git-credentials",
        "token",
        "id_rsa",
        "id_ed25519",
        "id_ecdsa",
        "id_dsa",
        "known_hosts",
        "authorized_keys",
        "tailscaled.state",
        "keyfile",
    ];
    if exact.contains(&name.as_str()) {
        return true;
    }
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return true;
    }
    let exts = [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
        ".asc",
        ".gpg",
    ];
    if exts.iter().any(|e| name.ends_with(e)) {
        return true;
    }
    if name.starts_with("id_") && !name.contains('.') {
        return true;
    }
    let words = [
        "secret",
        "credential",
        "apikey",
        "api_key",
        "api-key",
        "private_key",
        "service-account",
    ];
    if words.iter().any(|w| name.contains(w)) {
        return true;
    }
    p.components().any(|c| {
        let c = c.as_os_str().to_string_lossy();
        c == ".ssh" || c == ".gnupg" || c == ".aws" || c == ".tccli"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ts_roundtrip() {
        let ms = parse_ts("2026-12-03T13:56:56.504Z").unwrap();
        assert_eq!(iso_utc(ms), "2026-12-03T13:56:56Z");
        assert_eq!(ms % 1000, 504);
        assert_eq!(parse_ts("2026-12-03T21:56:56+08:00").unwrap() / 1000, ms / 1000);
    }
    #[test]
    fn redaction_keeps_json_valid() {
        let line = r#"{"a":"key sk-proj-abcdefghijklmnopqrstuvwxyz0123 and \"api_key\": \"ABCDEFGHIJKLMNOP1234\"","b":"-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----"}"#;
        let (r, n) = redact(line);
        assert!(n >= 3, "{r}");
        assert!(!r.contains("abcdefghijklmnopqrstuvwxyz0123"));
        assert!(!r.contains("ABCDEFGHIJKLMNOP1234"));
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert!(v["b"].as_str().unwrap().contains("REDACTED:private_key"));
    }
    #[test]
    fn redaction_handles_shared_delimiters_and_all_prefixes() {
        let key = format!("sk-{}", "a".repeat(32));
        let (out, count) = redact(&format!("{key},{key} {key}"));
        assert_eq!(count, 3);
        assert_eq!(out, "[REDACTED:openai_key],[REDACTED:openai_key] [REDACTED:openai_key]");
        for (sample, label) in [
            ("sk-ant-", "anthropic_key"),
            ("sk-proj-", "openai_key"),
            ("ghr_", "github_token"),
            ("github_pat_", "github_token"),
            ("xoxb-", "slack_token"),
            ("tskey-", "tailscale_key"),
            ("BeArEr ", "bearer"),
            ("eyJ0123456789.0123456789.", "jwt"),
            ("Auth_Token=", "assignment"),
        ] {
            let (out, n) = redact(&format!("前{sample}{}后", "a".repeat(32)));
            assert_eq!(n, 1, "{sample}");
            assert!(out.contains(&format!("[REDACTED:{label}]")), "{sample}");
        }
        assert_eq!(redact("AKIA0123456789ABCDEF").0, "[REDACTED:aws_key]");
    }
    #[test]
    fn opaque_blobs_untouched() {
        let blob = format!(
            "{{\"encrypted_content\":\"gAAAAB{}task-{}xsk-{}\"}}",
            "A".repeat(50),
            "b".repeat(300),
            "Z_".repeat(400)
        );
        let (r, n) = redact(&blob);
        assert_eq!(n, 0);
        assert_eq!(r, blob);
        let fake = format!("sk-{}", "0123456789abcdef".repeat(4));
        let line = format!(r#"{{"t":"share this\n{fake}\n ok"}}"#);
        let (r, n) = redact(&line);
        assert_eq!(n, 1, "{r}");
        assert!(r.contains(r"\n[REDACTED:openai_key]\n ok"), "{r}");
        let (r, n) = redact("export OPENAI_API_KEY=sk-av_abcdefghijklmnopq; ok");
        assert_eq!(n, 1, "{r}");
        assert!(r.contains("[REDACTED:openai_key]; ok"));
    }
    #[test]
    fn credential_paths() {
        assert!(is_credential_path(Path::new("/home/x/.codex/auth.json")));
        assert!(is_credential_path(Path::new("a/.env.local")));
        assert!(is_credential_path(Path::new("KEYFILE")));
        assert!(!is_credential_path(Path::new("out/answers.jsonl")));
        assert!(!is_credential_path(Path::new("结果.md")));
    }
    #[test]
    fn uuids() {
        let a = uuid_v4();
        let b = uuid_v7();
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert_eq!(&b[14..15], "7");
        assert!(b.as_str() > "019");
    }
    #[test]
    fn url_codec() {
        assert_eq!(urldec(&urlenc("host-a/codex/01a2 x/é")), "host-a/codex/01a2 x/é");
    }
}

/// Resolve the first positional directory argument (or `.`) into a canonical path.
pub fn dir_arg(args: &Args) -> String {
    crate::model::canon(args.pos.first().map(|s| s.as_str()).unwrap_or("."))
}

/// Rough token estimate without a tokenizer: CJK and other wide characters cost about
/// one token each, everything else about four bytes per token.
pub fn est_tokens(s: &str) -> u64 {
    let (mut wide, mut narrow) = (0u64, 0u64);
    for c in s.chars() {
        if (c as u32) < 0x2E80 {
            narrow += c.len_utf8() as u64;
        } else {
            wide += 1;
        }
    }
    wide + narrow.div_ceil(4)
}

/// 1234 → "1.2k", 1_250_000 → "1.25M".
pub fn human_tokens(n: u64) -> String {
    if n >= 1_000_000_000 {
        let s = format!("{:.2}", n as f64 / 1e9);
        format!("{}B", s.trim_end_matches('0').trim_end_matches('.'))
    } else if n >= 100_000_000 {
        format!("{}M", (n + 500_000) / 1_000_000)
    } else if n >= 1_000_000 {
        let s = format!("{:.2}", n as f64 / 1e6);
        format!("{}M", s.trim_end_matches('0').trim_end_matches('.'))
    } else if n >= 10_000 {
        format!("{}k", (n + 500) / 1000)
    } else if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod token_tests {
    use super::*;
    #[test]
    fn estimates() {
        assert_eq!(est_tokens("abcdefgh"), 2);
        assert_eq!(est_tokens("上下文"), 3);
        assert_eq!(human_tokens(181_486), "181k");
        assert_eq!(human_tokens(1_000_000), "1M");
        assert_eq!(human_tokens(2_500), "2.5k");
    }
}
