use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use tauri::State;
use teri_core::context;
use teri_core::marks;
use teri_core::model::{
    archive, archive_bytes, canon, group, scan, Arch, Client, Registry, Session, CLIENTS,
};
use teri_core::native_handoff;
use teri_core::ops;
use teri_core::pack;
use teri_core::util::{home, human_size, human_tokens, local, now_ms, sha256_file};

struct CachedState {
    reg: Registry,
    sessions: Vec<Session>,
    groups: Vec<Vec<usize>>,
}

#[derive(Clone, Default)]
struct AppState {
    inner: Arc<Mutex<Option<CachedState>>>,
}

#[derive(Serialize)]
struct ClientInfo {
    key: String,
    label: String,
    badge: String,
    installed: bool,
    native_handoff: bool,
    read_only: bool,
    session_count: usize,
}

#[derive(Serialize)]
struct ProjectDto {
    index: usize,
    name: String,
    path: String,
    short_path: String,
    session_count: usize,
    total_bytes: u64,
    total_size_label: String,
}

#[derive(Serialize)]
struct SessionDto {
    key: String,
    id: String,
    short_id: String,
    client: String,
    client_label: String,
    project_index: usize,
    project_path: String,
    title: String,
    model: String,
    branch: String,
    cwd: String,
    msgs: u64,
    tools: u64,
    last_ts: i64,
    updated_label: String,
    size_bytes: u64,
    size_label: String,
    storage_parts: String,
    arch: String,
    ctx_pct: u8,
    compactions: u32,
    star: bool,
    has_transcript: bool,
    can_resume: bool,
    read_only: bool,
    subagent_count: usize,
}

#[derive(Serialize)]
struct WorkspaceDto {
    projects: Vec<ProjectDto>,
    sessions: Vec<SessionDto>,
    clients: Vec<ClientInfo>,
    archive_size_label: String,
    auto_discovered: usize,
}

#[derive(Serialize)]
struct MsgDto {
    role: String,
    role_label: String,
    kind: String,
    text: String,
    ts_label: String,
    is_handoff: bool,
}

#[derive(Serialize)]
struct ContextCatDto {
    label: String,
    tokens_label: String,
    pct: u8,
}

#[derive(Serialize)]
struct ContextToolDto {
    name: String,
    tokens_label: String,
    count: usize,
}

#[derive(Serialize)]
struct ContextTopDto {
    tokens_label: String,
    when: String,
    what: String,
    preview: String,
}

#[derive(Serialize)]
struct ContextAnalysisDto {
    current_label: String,
    window_label: String,
    pct: u8,
    measured: bool,
    compactions: usize,
    retained_count: usize,
    cats: Vec<ContextCatDto>,
    tools: Vec<ContextToolDto>,
    top: Vec<ContextTopDto>,
    waste: Vec<String>,
    can_slim: bool,
}

#[derive(Serialize)]
struct HandoffPreviewDto {
    target: String,
    target_label: String,
    native_mode: bool,
    tokens_label: String,
    turns: usize,
    included: usize,
    total: usize,
    clipped: usize,
    redactions: usize,
    text: String,
}

#[derive(Serialize)]
struct HandoffResultDto {
    target_label: String,
    summary: String,
    command: String,
    launch_error: Option<String>,
}

#[derive(Serialize)]
struct SlimResultDto {
    new_id: String,
    saved_label: String,
}

#[derive(Serialize)]
struct SearchHitDto {
    key: String,
    client: String,
    title: String,
    role_label: String,
    ts_label: String,
    snippet: String,
}

#[derive(Serialize)]
struct EnvStatusDto {
    core_version: String,
    cli_installed: bool,
    cli_path: Option<String>,
    cli_version: Option<String>,
    latest_version: Option<String>,
    needs_kernel_action: bool,
    target_triple: String,
    clients: Vec<ClientInfo>,
}

#[derive(Serialize)]
struct KernelInstallDto {
    version: String,
    path: String,
    path_updated: bool,
}

fn client_badge(c: Client) -> &'static str {
    match c {
        Client::Claude => "CL",
        Client::Codex => "CX",
        Client::OpenCode => "OC",
        Client::Gemini => "GM",
        Client::Antigravity => "AG",
    }
}

fn parse_client(key: &str) -> Result<Client, String> {
    match key.to_ascii_lowercase().as_str() {
        "claude" => Ok(Client::Claude),
        "codex" => Ok(Client::Codex),
        "opencode" => Ok(Client::OpenCode),
        "gemini" => Ok(Client::Gemini),
        "antigravity" | "agy" => Ok(Client::Antigravity),
        other => Err(format!("未知客户端: {other}")),
    }
}

fn relative_time(ts: i64, now: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let diff = (now - ts).max(0) / 1000;
    if diff < 60 {
        return "刚刚".into();
    }
    if diff < 3600 {
        return format!("{} 分钟前", diff / 60);
    }
    let loc = local(ts);
    let now_loc = local(now);
    if loc.len() >= 16 && now_loc.len() >= 10 && loc[..10] == now_loc[..10] {
        return format!("今天 {}", &loc[11..16]);
    }
    if loc.len() >= 16 {
        return loc[5..16].to_string();
    }
    loc
}

fn short_path(p: &str) -> String {
    let h = home().to_string_lossy().into_owned();
    let p_slash = p.replace('\\', "/");
    let h_slash = h.replace('\\', "/");
    if let Some(rest) = p_slash.strip_prefix(&h_slash) {
        if rest.is_empty() || rest.starts_with('/') {
            return format!("~{rest}");
        }
    }
    p_slash
}

fn arch_str(a: Arch) -> &'static str {
    match a {
        Arch::Current => "current",
        Arch::Stale => "stale",
        Arch::Only => "only",
        Arch::None => "none",
    }
}

fn is_candidate_project_dir(dir: &str) -> bool {
    if dir.is_empty() {
        return false;
    }
    let p = Path::new(dir);
    if !p.is_dir() {
        return false;
    }
    let norm = dir.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
    let home_norm = home()
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if norm.is_empty()
        || norm == "/"
        || norm == home_norm
        || (norm.len() == 2 && norm.ends_with(':'))
        || norm.contains("/appdata/local/temp")
        || norm.starts_with("/tmp")
        || norm.contains("/.gemini/antigravity/brain/")
    {
        return false;
    }
    true
}

fn auto_discover_into(reg: &mut Registry, sessions: &[Session]) -> usize {
    let mut dirs: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for s in sessions {
        if s.meta.parent.is_some() {
            continue;
        }
        if s.meta.user_msgs == 0 && s.arch != Arch::Only && s.client != Client::Antigravity {
            continue;
        }
        if !is_candidate_project_dir(&s.meta.cwd) {
            continue;
        }
        let c = canon(&s.meta.cwd);
        let key = c.to_ascii_lowercase();
        if seen.insert(key) {
            dirs.push(c);
        }
    }

    // Sort shortest path first so nested subdirectories fall under their parent root.
    dirs.sort_by_key(|d| d.len());
    let mut added = 0usize;
    for d in dirs {
        if reg.find(&d).is_none() {
            let (_, is_new) = reg.add(&d);
            if is_new {
                added += 1;
            }
        }
    }
    if added > 0 {
        let _ = reg.save();
    }
    added
}

fn build_client_infos(sessions: &[Session]) -> Vec<ClientInfo> {
    let mut counts: HashMap<Client, usize> = HashMap::new();
    for s in sessions {
        if s.meta.parent.is_none() {
            *counts.entry(s.client).or_default() += 1;
        }
    }
    CLIENTS
        .into_iter()
        .map(|c| ClientInfo {
            key: c.key().to_string(),
            label: c.label().to_string(),
            badge: client_badge(c).to_string(),
            installed: c.installed(),
            native_handoff: native_handoff::supports(c),
            read_only: c.read_only(),
            session_count: counts.get(&c).copied().unwrap_or(0),
        })
        .collect()
}

fn build_workspace(
    reg: &Registry,
    sessions: &[Session],
    groups: &[Vec<usize>],
    auto_discovered: usize,
) -> WorkspaceDto {
    let marks_map = marks::load();
    let now = now_ms();

    let mut sub_counts: HashMap<String, usize> = HashMap::new();
    for s in sessions {
        if let Some(p) = &s.meta.parent {
            *sub_counts.entry(p.clone()).or_default() += 1;
        }
    }

    let mut proj_dtos = Vec::with_capacity(reg.projects.len());
    let mut sess_dtos = Vec::new();

    for (pi, p) in reg.projects.iter().enumerate() {
        let idxs = groups.get(pi).map(|v| v.as_slice()).unwrap_or(&[]);
        let top_idxs: Vec<usize> = idxs
            .iter()
            .copied()
            .filter(|&i| sessions[i].meta.parent.is_none())
            .collect();
        let total_bytes: u64 = top_idxs.iter().map(|&i| sessions[i].storage_bytes()).sum();

        proj_dtos.push(ProjectDto {
            index: pi,
            name: p.name.clone(),
            path: p.path.clone(),
            short_path: short_path(&p.path),
            session_count: top_idxs.len(),
            total_bytes,
            total_size_label: human_size(total_bytes),
        });

        for &si in &top_idxs {
            let s = &sessions[si];
            let key = s.key();
            let mark = marks_map.get(&key);
            let win = context::window_for(s.client, s.meta.window, s.meta.max_ctx);
            let ctx_pct = if s.meta.ctx > 0 && win > 0 {
                ((s.meta.ctx.saturating_mul(100)) / win).min(100) as u8
            } else {
                0
            };
            let ts = s.meta.last_ts.max(s.meta.first_ts);
            sess_dtos.push(SessionDto {
                key,
                id: s.meta.id.clone(),
                short_id: s.short_id().to_string(),
                client: s.client.key().to_string(),
                client_label: s.client.label().to_string(),
                project_index: pi,
                project_path: p.path.clone(),
                title: s.title(),
                model: s.meta.model.clone().unwrap_or_default(),
                branch: s.meta.branch.clone().unwrap_or_default(),
                cwd: s.meta.cwd.clone(),
                msgs: u64::from(s.meta.msgs),
                tools: u64::from(s.meta.tools),
                last_ts: ts,
                updated_label: relative_time(ts, now),
                size_bytes: s.storage_bytes(),
                size_label: s.storage_label(),
                storage_parts: s.storage_parts(),
                arch: arch_str(s.arch).to_string(),
                ctx_pct,
                compactions: s.meta.compactions,
                star: mark.is_some_and(|m| m.star),
                has_transcript: s.has_transcript(),
                can_resume: s.can_resume(),
                read_only: s.client.read_only(),
                subagent_count: sub_counts.get(&s.meta.id).copied().unwrap_or(0),
            });
        }
    }

    WorkspaceDto {
        projects: proj_dtos,
        sessions: sess_dtos,
        clients: build_client_infos(sessions),
        archive_size_label: human_size(archive_bytes()),
        auto_discovered,
    }
}

fn find_cached_session(state: &AppState, session_key: &str) -> Result<(Session, String), String> {
    let guard = state.inner.lock().map_err(|_| "状态锁异常".to_string())?;
    let cached = guard.as_ref().ok_or("工作区尚未加载")?;
    for (pi, idxs) in cached.groups.iter().enumerate() {
        for &si in idxs {
            if cached.sessions[si].key() == session_key {
                let pdir = cached
                    .reg
                    .projects
                    .get(pi)
                    .map(|p| p.path.clone())
                    .unwrap_or_else(|| cached.sessions[si].meta.cwd.clone());
                return Ok((cached.sessions[si].clone(), pdir));
            }
        }
    }
    if let Some(s) = cached.sessions.iter().find(|s| s.key() == session_key) {
        return Ok((s.clone(), s.meta.cwd.clone()));
    }
    Err(format!("未找到会话: {session_key}"))
}

fn format_cmd_line(cmd: &Command) -> String {
    let prog = cmd.get_program().to_string_lossy();
    let mut parts = vec![quote_arg(&prog)];
    for a in cmd.get_args() {
        parts.push(quote_arg(&a.to_string_lossy()));
    }
    parts.join(" ")
}

fn quote_arg(s: &str) -> String {
    if s.is_empty() {
        return "\"\"".into();
    }
    if s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b'\\' | b':'))
    {
        return s.to_string();
    }
    format!("\"{}\"", s.replace('"', "\\\""))
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

fn spawn_in_terminal(cmd: &Command, fallback_dir: &str) -> Result<(), String> {
    let dir = cmd
        .get_current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|d| !d.is_empty() && Path::new(d).is_dir())
        .unwrap_or_else(|| fallback_dir.to_string());
    let prog = cmd.get_program().to_string_lossy().into_owned();
    let args: Vec<String> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    #[cfg(windows)]
    {
        let mut wt = Command::new("wt.exe");
        wt.arg("-d").arg(&dir).arg("--").arg(&prog).args(&args);
        hide_window(&mut wt);
        if wt.spawn().is_ok() {
            return Ok(());
        }
        let mut c = Command::new("cmd.exe");
        c.arg("/C")
            .arg("start")
            .arg("teri")
            .arg("/D")
            .arg(&dir)
            .arg(&prog)
            .args(&args);
        hide_window(&mut c);
        c.spawn()
            .map(|_| ())
            .map_err(|e| format!("启动终端失败: {e}"))
    }

    #[cfg(target_os = "macos")]
    {
        let full = format!("cd {} && {}", quote_arg(&dir), format_cmd_line(cmd));
        let script = format!(
            "tell application \"Terminal\" to do script \"{}\"",
            full.replace('\\', "\\\\").replace('"', "\\\"")
        );
        Command::new("osascript")
            .arg("-e")
            .arg(script)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("启动终端失败: {e}"))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let full = format_cmd_line(cmd);
        for term in ["x-terminal-emulator", "kitty", "wezterm", "alacritty", "gnome-terminal"] {
            let mut c = Command::new(term);
            c.current_dir(&dir);
            if term == "gnome-terminal" {
                c.arg("--").arg("sh").arg("-lc").arg(&full);
            } else {
                c.arg("-e").arg("sh").arg("-lc").arg(&full);
            }
            if c.spawn().is_ok() {
                return Ok(());
            }
        }
        Err("未找到可用的系统终端".into())
    }
}

// ---------------------------------------------------------------- Kernel / CLI Auto-Bootstrap

fn current_target_triple() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "x86_64-pc-windows-msvc"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "x86_64-apple-darwin"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "aarch64-unknown-linux-musl"
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64")
    )))]
    {
        "x86_64-unknown-linux-musl"
    }
}

fn find_teri_cli() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "teri.exe" } else { "teri" };
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for sub in [".local/bin", ".cargo/bin"] {
        let cand = home().join(sub).join(exe_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn read_cli_version(path: &Path) -> Option<String> {
    let mut cmd = Command::new(path);
    cmd.arg("--version");
    hide_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let v = s.strip_prefix("teri ").unwrap_or(&s).trim();
    (!v.is_empty()).then_some(v.to_string())
}

fn parse_semver(v: &str) -> (u32, u32, u32) {
    let v = v.trim().trim_start_matches('v');
    let mut it = v.split('.').map(|x| x.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn curl_bin() -> &'static str {
    if cfg!(windows) {
        "curl.exe"
    } else {
        "curl"
    }
}

fn fetch_latest_release_tag() -> Result<String, String> {
    let mut cmd = Command::new(curl_bin());
    cmd.args([
        "-fsSL",
        "--max-time",
        "8",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "User-Agent: teri-desktop",
        "https://api.github.com/repos/pentaoa/teri/releases/latest",
    ]);
    hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("无法调用 curl: {e}"))?;
    if !out.status.success() {
        return Err("连接 GitHub Releases 失败，请检查网络或代理".into());
    }
    let val: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|_| "解析发布信息失败".to_string())?;
    val["tag_name"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "未找到可用发布版本".into())
}

fn download_file(url: &str, dest: &Path) -> Result<(), String> {
    let mut cmd = Command::new(curl_bin());
    cmd.args(["-fsSL", "--max-time", "120", "-o"])
        .arg(dest)
        .arg(url);
    hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("下载失败: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("下载失败: {}", err.trim()));
    }
    Ok(())
}

fn ensure_user_path_contains(dir: &Path) -> bool {
    #[cfg(windows)]
    {
        let dir_str = dir.to_string_lossy().to_string();
        let script = format!(
            "$d = '{}'; $p = [Environment]::GetEnvironmentVariable('Path', 'User'); \
             $parts = if ($p) {{ $p -split ';' }} else {{ @() }}; \
             if ($parts | Where-Object {{ $_.TrimEnd('\\') -ieq $d.TrimEnd('\\') }}) {{ exit 0 }}; \
             $newPath = if ($p) {{ \"$p;$d\" }} else {{ $d }}; \
             [Environment]::SetEnvironmentVariable('Path', $newPath, 'User'); \
             exit 2",
            dir_str.replace('\'', "''")
        );
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-Command", &script]);
        hide_window(&mut cmd);
        cmd.status().is_ok_and(|s| s.code() == Some(2))
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        false
    }
}

// ---------------------------------------------------------------- Tauri Commands

#[tauri::command]
async fn load_workspace(state: State<'_, AppState>) -> Result<WorkspaceDto, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut reg = Registry::load()?;
        let sessions = scan();
        let auto_discovered = if reg.projects.is_empty() && !sessions.is_empty() {
            auto_discover_into(&mut reg, &sessions)
        } else {
            0
        };
        let groups = group(&reg, &sessions);
        let dto = build_workspace(&reg, &sessions, &groups, auto_discovered);
        let mut guard = st.inner.lock().map_err(|_| "状态锁异常".to_string())?;
        *guard = Some(CachedState {
            reg,
            sessions,
            groups,
        });
        Ok(dto)
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn discover_projects(state: State<'_, AppState>) -> Result<usize, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut reg = Registry::load()?;
        let sessions = scan();
        let added = auto_discover_into(&mut reg, &sessions);
        let groups = group(&reg, &sessions);
        let mut guard = st.inner.lock().map_err(|_| "状态锁异常".to_string())?;
        *guard = Some(CachedState {
            reg,
            sessions,
            groups,
        });
        Ok(added)
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn get_environment_status(
    state: State<'_, AppState>,
    check_remote: bool,
) -> Result<EnvStatusDto, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let core_version = env!("CARGO_PKG_VERSION").to_string();
        let cli_path = find_teri_cli();
        let cli_version = cli_path.as_deref().and_then(read_cli_version);
        let latest_version = if check_remote {
            fetch_latest_release_tag()
                .ok()
                .map(|t| t.trim_start_matches('v').to_string())
        } else {
            None
        };

        let outdated_vs_core = cli_version
            .as_deref()
            .is_some_and(|v| parse_semver(v) < parse_semver(&core_version));
        let outdated_vs_remote = match (&cli_version, &latest_version) {
            (Some(c), Some(r)) => parse_semver(c) < parse_semver(r),
            (None, _) => true,
            _ => false,
        };
        let needs_kernel_action = cli_path.is_none() || outdated_vs_core || outdated_vs_remote;

        let clients = {
            let guard = st.inner.lock().ok();
            if let Some(Some(cached)) = guard.as_deref() {
                build_client_infos(&cached.sessions)
            } else {
                build_client_infos(&[])
            }
        };

        Ok(EnvStatusDto {
            core_version,
            cli_installed: cli_path.is_some(),
            cli_path: cli_path.map(|p| p.display().to_string()),
            cli_version,
            latest_version,
            needs_kernel_action,
            target_triple: current_target_triple().to_string(),
            clients,
        })
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn install_cli_kernel() -> Result<KernelInstallDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let tag = fetch_latest_release_tag()?;
        let target = current_target_triple();
        let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
        let archive_name = format!("teri-{tag}-{target}.{ext}");
        let base_url = format!("https://github.com/pentaoa/teri/releases/download/{tag}");

        let tmp = std::env::temp_dir().join(format!("teri-kernel-{}", now_ms()));
        fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败: {e}"))?;

        let archive_path = tmp.join(&archive_name);
        let sums_path = tmp.join("SHA256SUMS");

        let res = (|| -> Result<KernelInstallDto, String> {
            download_file(&format!("{base_url}/{archive_name}"), &archive_path)?;
            if download_file(&format!("{base_url}/SHA256SUMS"), &sums_path).is_ok() {
                let sums = fs::read_to_string(&sums_path).unwrap_or_default();
                if let Some(expected) = sums.lines().find_map(|line| {
                    let mut parts = line.split_whitespace();
                    let hash = parts.next()?;
                    let name = parts.next()?.trim_start_matches('*');
                    (name == archive_name).then(|| hash.to_ascii_lowercase())
                }) {
                    let (actual, _) =
                        sha256_file(&archive_path).map_err(|e| format!("校验失败: {e}"))?;
                    if actual != expected {
                        return Err("内核安装包 SHA-256 校验未通过".into());
                    }
                }
            }

            let extract_dir = tmp.join("extract");
            fs::create_dir_all(&extract_dir).map_err(|e| format!("解压目录创建失败: {e}"))?;

            let mut tar_cmd = Command::new(if cfg!(windows) { "tar.exe" } else { "tar" });
            tar_cmd
                .arg("-xf")
                .arg(&archive_path)
                .arg("-C")
                .arg(&extract_dir);
            hide_window(&mut tar_cmd);
            let tar_ok = tar_cmd.status().is_ok_and(|s| s.success());
            if !tar_ok {
                #[cfg(windows)]
                {
                    let mut ps = Command::new("powershell.exe");
                    ps.args([
                        "-NoProfile",
                        "-Command",
                        &format!(
                            "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
                            archive_path.display(),
                            extract_dir.display()
                        ),
                    ]);
                    hide_window(&mut ps);
                    if !ps.status().is_ok_and(|s| s.success()) {
                        return Err("解压内核包失败".into());
                    }
                }
                #[cfg(not(windows))]
                return Err("解压内核包失败".into());
            }

            let bin_name = if cfg!(windows) { "teri.exe" } else { "teri" };
            let src_bin = extract_dir
                .join(format!("teri-{tag}-{target}"))
                .join(bin_name);
            let src_bin = if src_bin.is_file() {
                src_bin
            } else {
                extract_dir.join(bin_name)
            };
            if !src_bin.is_file() {
                return Err("安装包内未找到 teri 可执行文件".into());
            }

            let install_dir = home().join(".local").join("bin");
            fs::create_dir_all(&install_dir).map_err(|e| format!("创建安装目录失败: {e}"))?;
            let dst_bin = install_dir.join(bin_name);
            let stage_bin = install_dir.join(format!(".{bin_name}.new"));
            fs::copy(&src_bin, &stage_bin).map_err(|e| format!("写入内核失败: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&stage_bin, fs::Permissions::from_mode(0o755));
            }
            if dst_bin.exists() {
                let _ = fs::remove_file(&dst_bin);
            }
            fs::rename(&stage_bin, &dst_bin).map_err(|e| format!("替换内核文件失败: {e}"))?;

            let path_updated = ensure_user_path_contains(&install_dir);
            let version = read_cli_version(&dst_bin)
                .unwrap_or_else(|| tag.trim_start_matches('v').to_string());

            Ok(KernelInstallDto {
                version,
                path: dst_bin.display().to_string(),
                path_updated,
            })
        })();

        let _ = fs::remove_dir_all(&tmp);
        res
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn get_preview(
    state: State<'_, AppState>,
    session_key: String,
    limit: Option<usize>,
) -> Result<Vec<MsgDto>, String> {
    let st = state.inner().clone();
    let n = limit.unwrap_or(16).clamp(4, 40);
    tauri::async_runtime::spawn_blocking(move || {
        let (s, _) = find_cached_session(&st, &session_key)?;
        let msgs = ops::tail(&s, n, || false)?;
        let now = now_ms();
        Ok(msgs
            .into_iter()
            .map(|m| {
                let ts_label = m.ts.map(|t| relative_time(t, now)).unwrap_or_default();
                let role_label = ops::role_label(s.client, &m).to_string();
                let is_handoff = m.is_handoff();
                MsgDto {
                    role: m.role,
                    role_label,
                    kind: m.kind,
                    text: m.text,
                    ts_label,
                    is_handoff,
                }
            })
            .collect())
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn get_reader(
    state: State<'_, AppState>,
    session_key: String,
    show_tools: bool,
) -> Result<Vec<MsgDto>, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (s, _) = find_cached_session(&st, &session_key)?;
        let msgs = ops::messages(&s, show_tools)?;
        let now = now_ms();
        Ok(msgs
            .into_iter()
            .map(|m| {
                let ts_label = m.ts.map(|t| relative_time(t, now)).unwrap_or_default();
                let role_label = ops::role_label(s.client, &m).to_string();
                let is_handoff = m.is_handoff();
                let text = if m.kind == "tool_call" {
                    ops::tool_summary(&m.text)
                } else {
                    m.text
                };
                MsgDto {
                    role: m.role,
                    role_label,
                    kind: m.kind,
                    text,
                    ts_label,
                    is_handoff,
                }
            })
            .collect())
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn get_context_analysis(
    state: State<'_, AppState>,
    session_key: String,
) -> Result<ContextAnalysisDto, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (s, _) = find_cached_session(&st, &session_key)?;
        let doc = context::load(&s)?;
        let b = context::breakdown(s.client, &doc);
        let current = b.actual.unwrap_or(b.est_total);
        let pct = ((current.saturating_mul(100)) / b.window.max(1)).min(100) as u8;
        let total = b.est_total.max(1);

        let cats = b
            .cats
            .iter()
            .map(|(label, n)| ContextCatDto {
                label: label.clone(),
                tokens_label: human_tokens(b.scaled(*n)),
                pct: ((n.saturating_mul(100)) / total).min(100) as u8,
            })
            .collect();

        let tools = b
            .tools
            .iter()
            .take(8)
            .map(|(name, n, cnt)| ContextToolDto {
                name: name.clone(),
                tokens_label: human_tokens(b.scaled(*n)),
                count: *cnt,
            })
            .collect();

        let top = b
            .top
            .iter()
            .map(|item| {
                let when = item
                    .ts
                    .map(|t| {
                        let l = local(t);
                        if l.len() >= 16 {
                            l[5..16].to_string()
                        } else {
                            l
                        }
                    })
                    .unwrap_or_default();
                ContextTopDto {
                    tokens_label: human_tokens(b.scaled(item.tokens)),
                    when,
                    what: item.what.clone(),
                    preview: item.preview.clone(),
                }
            })
            .collect();

        let waste = context::waste(&doc);
        Ok(ContextAnalysisDto {
            current_label: human_tokens(current),
            window_label: human_tokens(b.window),
            pct,
            measured: b.actual.is_some(),
            compactions: b.compactions,
            retained_count: doc.retained.len(),
            cats,
            tools,
            top,
            waste,
            can_slim: !s.client.read_only() && s.path.is_some(),
        })
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn preview_handoff(
    state: State<'_, AppState>,
    session_key: String,
    target: String,
) -> Result<HandoffPreviewDto, String> {
    let st = state.inner().clone();
    let to = parse_client(&target)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (s, project_dir) = find_cached_session(&st, &session_key)?;
        let p = pack::build(&s, &project_dir, Some(to))?;
        let native_mode = native_handoff::supports(to) && !p.turns.is_empty();
        let (included, total, clipped, _) = p.coverage_counts();
        Ok(HandoffPreviewDto {
            target: to.key().to_string(),
            target_label: to.label().to_string(),
            native_mode,
            tokens_label: human_tokens(p.tokens),
            turns: p.turns.len(),
            included,
            total,
            clipped,
            redactions: p.redactions,
            text: p.text,
        })
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn execute_handoff(
    state: State<'_, AppState>,
    session_key: String,
    target: String,
) -> Result<HandoffResultDto, String> {
    let st = state.inner().clone();
    let to = parse_client(&target)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (s, project_dir) = find_cached_session(&st, &session_key)?;
        let p = pack::build(&s, &project_dir, Some(to))?;
        let title = ops::handoff_title(&s);
        let dir = if !s.meta.cwd.is_empty() && Path::new(&s.meta.cwd).is_dir() {
            s.meta.cwd.clone()
        } else {
            project_dir.clone()
        };

        if native_handoff::supports(to) && !p.turns.is_empty() {
            let h = native_handoff::create(to, &dir, &title, &p)?;
            let cmd_str = format_cmd_line(&h.cmd);
            let launch = spawn_in_terminal(&h.cmd, &dir);
            return Ok(HandoffResultDto {
                target_label: to.label().to_string(),
                summary: format!("已创建 {} 原生会话（{} 轮对话）", to.label(), h.turns),
                command: cmd_str,
                launch_error: launch.err(),
            });
        }

        let pack_path = pack::write_for(&s, &p, Some(to))?;
        let cmd = ops::handoff_cmd(s.client, to, &dir, &pack_path, &title);
        let cmd_str = format_cmd_line(&cmd);
        let launch = spawn_in_terminal(&cmd, &dir);
        Ok(HandoffResultDto {
            target_label: to.label().to_string(),
            summary: format!("已准备 {} 交接上下文", to.label()),
            command: cmd_str,
            launch_error: launch.err(),
        })
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn resume_session(
    state: State<'_, AppState>,
    session_key: String,
) -> Result<String, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (s, project_dir) = find_cached_session(&st, &session_key)?;
        if !s.can_resume() {
            return Err(format!("{} 会话当前无法从终端直接恢复", s.client.label()));
        }
        let cmd = ops::resume_cmd(&s, &project_dir);
        let cmd_str = format_cmd_line(&cmd);
        spawn_in_terminal(&cmd, &project_dir)?;
        Ok(cmd_str)
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn slim_session(
    state: State<'_, AppState>,
    session_key: String,
) -> Result<SlimResultDto, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (s, _) = find_cached_session(&st, &session_key)?;
        let (new_id, _, saved) = ops::slim_copy(&s)?;
        Ok(SlimResultDto {
            new_id,
            saved_label: human_tokens(saved),
        })
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn toggle_star(session_key: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let m = marks::update(&session_key, |m| m.star = !m.star)?;
        Ok(m.star)
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn rename_session(
    state: State<'_, AppState>,
    session_key: String,
    title: String,
) -> Result<(), String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (s, _) = find_cached_session(&st, &session_key)?;
        ops::rename(&s, &title)
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn archive_session(
    state: State<'_, AppState>,
    session_key: String,
) -> Result<bool, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (s, _) = find_cached_session(&st, &session_key)?;
        archive(&s)
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn add_project(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = canon(&path);
        if !Path::new(&p).is_dir() {
            return Err(format!("目录不存在: {p}"));
        }
        let mut reg = Registry::load()?;
        reg.add(&p);
        reg.save()?;
        Ok(p)
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[tauri::command]
async fn search_sessions(
    state: State<'_, AppState>,
    query: String,
    project_index: Option<usize>,
) -> Result<Vec<SearchHitDto>, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = st.inner.lock().map_err(|_| "状态锁异常".to_string())?;
        let cached = guard.as_ref().ok_or("工作区尚未加载")?;
        let which: Vec<usize> = match project_index {
            Some(pi) => cached.groups.get(pi).cloned().unwrap_or_default(),
            None => (0..cached.sessions.len()).collect(),
        };
        let hits = ops::search(&cached.sessions, &which, &query, 60);
        let now = now_ms();
        Ok(hits
            .into_iter()
            .map(|h| SearchHitDto {
                key: h.key,
                client: h.client.key().to_string(),
                title: h.title,
                role_label: if h.role == "user" {
                    "你".into()
                } else {
                    h.client.label().into()
                },
                ts_label: h.ts.map(|t| relative_time(t, now)).unwrap_or_default(),
                snippet: h.snippet,
            })
            .collect())
    })
    .await
    .map_err(|e| format!("后台任务失败: {e}"))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            load_workspace,
            discover_projects,
            get_environment_status,
            install_cli_kernel,
            get_preview,
            get_reader,
            get_context_analysis,
            preview_handoff,
            execute_handoff,
            resume_session,
            slim_session,
            toggle_star,
            rename_session,
            archive_session,
            add_project,
            search_sessions,
        ])
        .run(tauri::generate_context!())
        .expect("error while running teri desktop");
}
