//! The interactive manager. Arrow keys, Enter and Esc drive everything:
//!   ↑↓ move · → go deeper (project → sessions → full text) · ← back
//!   ⏎ action menu for the selected item · Esc back / close / quit
mod preview;
use crate::context;
use crate::marks::{self, Mark};
use crate::model::*;
use crate::ops::{self, ExportKind, Msg};
use crate::pack::{self, Pack};
use crate::pins;
use crate::policy::{self, Policy, Scope};
use crate::util::*;
use preview::Preview;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind};
use ratatui::crossterm::execute;
use ratatui::layout::{Alignment, Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, List, ListItem, ListState, Paragraph, Row, Scrollbar,
    ScrollbarOrientation, ScrollbarState, Sparkline, Table, TableState,
};
use ratatui::{DefaultTerminal, Frame};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

// ---------------------------------------------------------------- theme

const BG_SEL: Color = Color::Rgb(49, 54, 82);
const BORDER: Color = Color::Rgb(78, 82, 104);
const TEXT: Color = Color::Rgb(205, 214, 244);
const MUTED: Color = Color::Rgb(122, 128, 154);
const ACCENT: Color = Color::Rgb(137, 180, 250);
const CLAUDE: Color = Color::Rgb(222, 134, 98);
const CODEX: Color = Color::Rgb(125, 214, 196);
const GREEN: Color = Color::Rgb(166, 218, 149);
const YELLOW: Color = Color::Rgb(238, 212, 159);
const RED: Color = Color::Rgb(237, 135, 150);
const MAGENTA: Color = Color::Rgb(198, 160, 246);
const USER: Color = Color::Rgb(138, 173, 244);
const OPENCODE: Color = Color::Rgb(183, 189, 248);
const GEMINI: Color = Color::Rgb(128, 199, 255);
const ANTIGRAVITY: Color = Color::Rgb(244, 166, 205);

fn client_color(c: Client) -> Color {
    match c {
        Client::Claude => CLAUDE,
        Client::Codex => CODEX,
        Client::OpenCode => OPENCODE,
        Client::Gemini => GEMINI,
        Client::Antigravity => ANTIGRAVITY,
    }
}

fn badge(c: Client) -> Span<'static> {
    let t = match c {
        Client::Claude => " CL ",
        Client::Codex => " CX ",
        Client::OpenCode => " OC ",
        Client::Gemini => " GM ",
        Client::Antigravity => " AG ",
    };
    Span::styled(
        t,
        Style::new()
            .fg(Color::Rgb(24, 24, 37))
            .bg(client_color(c))
            .add_modifier(Modifier::BOLD),
    )
}

/// Keep the original launch shortcuts available, even on a machine without the binaries.
fn launch_clients() -> impl Iterator<Item = Client> {
    CLIENTS
        .into_iter()
        .filter(|c| !matches!(c, Client::Gemini | Client::Antigravity) || c.installed())
}

fn needs_archive(s: &Session) -> bool {
    !s.client.read_only() && s.path.is_some() && s.arch != Arch::Current
}

fn arch_glyph(a: Arch) -> Span<'static> {
    match a {
        Arch::Current => Span::styled("●", Style::new().fg(GREEN)),
        Arch::Stale => Span::styled("◐", Style::new().fg(YELLOW)),
        Arch::None => Span::styled("○", Style::new().fg(MUTED)),
        Arch::Only => Span::styled("◌", Style::new().fg(MAGENTA)),
    }
}

fn arch_text(a: Arch) -> &'static str {
    match a {
        Arch::Current => "已归档",
        Arch::Stale => "有新内容未归档",
        Arch::None => "未归档",
        Arch::Only => "原文件已不在，仅剩归档",
    }
}

fn boxed<'a>(title: Vec<Span<'a>>, focused: bool) -> Block<'a> {
    let mut t = vec![Span::raw("┤")];
    t.extend(title);
    t.push(Span::raw("├"));
    Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(if focused { ACCENT } else { BORDER }))
        .title(Line::from(t))
}

// ---------------------------------------------------------------- text wrap

fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out = vec![];
    for raw in text.split('\n') {
        let raw = raw.replace('\t', "    ");
        let raw = raw.trim_end_matches('\r');
        if raw.is_empty() {
            out.push(String::new());
            continue;
        }
        let (mut cur, mut w) = (String::new(), 0usize);
        for ch in raw.chars() {
            if ch.is_control() {
                continue;
            }
            let cw = ch.width().unwrap_or(0);
            if w + cw > width {
                // Latin text: break at the last space instead of mid-word
                let mut carry = String::new();
                if !ch.is_whitespace() && ch.is_ascii() {
                    if let Some(sp) = cur.rfind(' ') {
                        let tail = &cur[sp + 1..];
                        if !tail.is_empty() && str_width(tail) < width / 3 && tail.is_ascii() {
                            carry = tail.to_string();
                            cur.truncate(sp);
                        }
                    }
                }
                out.push(std::mem::take(&mut cur));
                cur = carry;
                w = str_width(&cur);
                if ch == ' ' && cur.is_empty() {
                    continue;
                }
            }
            cur.push(ch);
            w += cw;
        }
        out.push(cur);
    }
    out
}

fn fit(s: &str, width: usize) -> String {
    let mut w = 0;
    let mut o = String::new();
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > width.saturating_sub(1) && w + cw > width {
            break;
        }
        if w + cw > width.saturating_sub(1) {
            o.push('…');
            return o;
        }
        o.push(ch);
        w += cw;
    }
    o
}

fn str_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

fn msg_fp(m: &Msg) -> String {
    pins::fingerprint(&m.role, m.ts, &m.text)
}

/// Context gauge: "▰▰▰▱▱  72%" and its colour.
fn gauge(s: &Session, cells: usize) -> (String, Color) {
    if s.meta.ctx == 0 {
        return (format!("{}     ", " ".repeat(cells)), MUTED);
    }
    let w = context::window_for(s.client, s.meta.window, s.meta.max_ctx);
    let pct = (s.meta.ctx * 100 / w.max(1)).min(999);
    let on = ((pct as usize * cells + 50) / 100).min(cells);
    let c = if pct >= 85 {
        RED
    } else if pct >= 60 {
        YELLOW
    } else {
        GREEN
    };
    (format!("{}{} {pct:>3}%", "▰".repeat(on), "▱".repeat(cells - on)), c)
}

/// Render messages as styled lines. Returns the lines, the header line of each user turn
/// and the header line of every message.
fn msg_lines(
    c: Client,
    msgs: &[Msg],
    width: usize,
    max_body: usize,
    pinned: &HashSet<String>,
) -> (Vec<Line<'static>>, Vec<usize>, Vec<usize>) {
    let mut lines: Vec<Line<'static>> = vec![];
    let mut users = vec![];
    let mut starts = vec![];
    for m in msgs {
        starts.push(lines.len());
        if m.kind == "compact_mark" {
            let t = format!(" ⟳ {} ", m.text);
            let side = width.saturating_sub(str_width(&t)) / 2;
            lines.push(Line::styled(
                format!("{}{t}{}", "─".repeat(side), "─".repeat(side)),
                Style::new().fg(MAGENTA),
            ));
            lines.push(Line::default());
            continue;
        }
        let (fg, label) = match (m.kind.as_str(), m.role.as_str()) {
            _ if m.is_handoff() => (MAGENTA, "≡ 历史交接资料".to_string()),
            ("compaction", _) => (MAGENTA, "⟳ 压缩摘要".to_string()),
            ("tool_call", _) => (YELLOW, "⚙ 工具调用".to_string()),
            ("tool_result", _) => (MUTED, "↳ 工具输出".to_string()),
            ("reasoning", _) => (MAGENTA, "… 思考".to_string()),
            ("summary", _) => (MAGENTA, "≡ 摘要".to_string()),
            (_, "user") => (USER, "› 你".to_string()),
            _ => (client_color(c), format!("◆ {}", c.label())),
        };
        if m.is_user() {
            users.push(lines.len());
        }
        let ts = m.ts.map(|t| ago(t, now_ms())).unwrap_or_default();
        let mut head = vec![
            Span::styled(label, Style::new().fg(fg).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {ts}"), Style::new().fg(MUTED)),
        ];
        if !pinned.is_empty() && pinned.contains(&msg_fp(m)) {
            head.push(Span::styled("  📌 已钉住", Style::new().fg(YELLOW)));
        }
        lines.push(Line::from(head));
        let body_style = match m.kind.as_str() {
            "tool_result" | "reasoning" | "compaction" => Style::new().fg(MUTED),
            "tool_call" => Style::new().fg(Color::Rgb(186, 176, 140)),
            _ => Style::new().fg(TEXT),
        };
        let text = if m.kind == "tool_call" {
            ops::tool_summary(&m.text)
        } else {
            m.text.clone()
        };
        let mut body = wrap(text.trim(), width.saturating_sub(2));
        let max_body = if m.kind == "compaction" {
            max_body.min(12)
        } else {
            max_body
        };
        if body.len() > max_body {
            let more = body.len() - max_body;
            body.truncate(max_body);
            body.push(format!("…（还有 {more} 行）"));
        }
        for b in body {
            lines.push(Line::from(vec![Span::raw("  "), Span::styled(b, body_style)]));
        }
        lines.push(Line::default());
    }
    (lines, users, starts)
}

// ---------------------------------------------------------------- state

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Projects,
    Sessions,
}

#[derive(Clone)]
enum InputKind {
    Rename(String),
    Note(String),
}

#[derive(Clone, Debug)]
enum Act {
    Resume,
    View,
    Continue(Client),
    PackOnly,
    Analyze,
    Slim,
    DoSlim,
    Policy,
    EditPrompt,
    ExportMenu,
    Export(ExportKind),
    CopyMenu,
    MoveMenu,
    CopyTo(usize),
    MoveTo(usize),
    Archive,
    Restore,
    Delete,
    DoDelete(Box<Session>),
    ProjSessions,
    ProjNew(Client),
    ProjArchiveAll,
    Storage,
    Largest,
    ProjAutoArchive,
    ProjRemove,
    DoProjRemove,
    OpenPath(String),
    Children,
    ViewIdx(usize),
    /// session key, turns to keep
    DoFork(String, usize),
    MergeMenu,
    Merge(Option<Client>),
    Star,
    RenameAsk,
    NoteAsk,
    MemoryMenu,
    BriefGen,
    /// draft file to put into AGENTS.md
    BriefWrite(String),
    LinkClaude,
    Close,
}

const NO_TRANSCRIPT: &str = "仅有会话信息，暂无可读正文";
const READ_ONLY: &str = "teri 对此客户端的会话只读";

fn resume_blocker(s: &Session) -> Option<&'static str> {
    if s.arch == Arch::Only {
        Some("先从归档恢复")
    } else if !s.can_resume() {
        Some("请在原客户端继续")
    } else if s.client.read_only() && !s.client.installed() {
        Some(if s.client == Client::Gemini {
            "未找到 gemini 命令"
        } else {
            "未找到 agy 命令"
        })
    } else {
        None
    }
}

impl Act {
    /// Apply the same source restrictions to menu actions and keyboard shortcuts.
    fn unavailable(&self, s: &Session) -> Option<&'static str> {
        match self {
            Self::Archive
            | Self::Restore
            | Self::Delete
            | Self::DoDelete(_)
            | Self::RenameAsk
            | Self::CopyMenu
            | Self::MoveMenu
            | Self::CopyTo(_)
            | Self::MoveTo(_)
            | Self::Slim
            | Self::DoSlim
            | Self::Export(ExportKind::Raw)
                if s.client.read_only() =>
            {
                Some(READ_ONLY)
            }
            Self::View | Self::Continue(_) | Self::PackOnly | Self::Analyze | Self::ExportMenu | Self::Export(_)
                if !s.has_transcript() =>
            {
                Some(NO_TRANSCRIPT)
            }
            _ => None,
        }
    }
}

struct Item {
    icon: &'static str,
    label: String,
    hint: String,
    act: Act,
    enabled: bool,
}

fn item(icon: &'static str, label: impl Into<String>, hint: impl Into<String>, act: Act) -> Item {
    Item {
        icon,
        label: label.into(),
        hint: hint.into(),
        act,
        enabled: true,
    }
}

enum Modal {
    Menu {
        title: String,
        items: Vec<Item>,
        sel: usize,
    },
    Confirm {
        title: String,
        body: Vec<String>,
        yes: String,
        act: Act,
        sel: usize,
    },
    Info {
        title: String,
        lines: Vec<String>,
        actions: Vec<Item>,
        sel: usize,
    },
    /// one line of text input
    Input {
        title: String,
        hint: String,
        value: String,
        kind: InputKind,
    },
    /// full-text search across the current project's sessions
    Search {
        query: String,
        /// the query the shown hits belong to
        ran: String,
        hits: Vec<ops::Hit>,
        sel: usize,
        busy: bool,
    },
    Help,
    Text {
        title: String,
        key: String,
        lines: Vec<String>,
        scroll: usize,
    },
    Pack(Box<PackView>),
    Policy(Box<PolicyView>),
}

struct PackView {
    request: u64,
    key: String,
    title: String,
    from: Client,
    target: Option<Client>,
    /// None while the background worker is building the preview.
    pack: Option<Result<Pack, String>>,
    edited: Option<PathBuf>,
    edit_error: Option<String>,
    /// Wrapped preview, cached by viewport width.
    wrapped: Option<(usize, Vec<String>)>,
    scroll: usize,
    height: usize,
}

impl PackView {
    fn finish_edit(&mut self, success: bool) {
        let (Some(path), Some(Ok(pack))) = (&self.edited, &mut self.pack) else {
            return;
        };
        self.wrapped = None;
        self.scroll = 0;
        self.edit_error = if success {
            pack.apply_edit(path).err()
        } else {
            Some("编辑器没有正常退出，请按 e 重新编辑".into())
        };
    }
}

const POLICY_ROWS: usize = 13;

struct PolicyView {
    scopes: Vec<Scope>,
    scope: usize,
    old: Policy,
    new: Policy,
    sel: usize,
    codex_window: u64,
    err: Option<String>,
}

struct Viewer {
    sess: String,
    client: Client,
    title: String,
    tools: bool,
    msgs: Vec<Msg>,
    lines: Vec<Line<'static>>,
    users: Vec<usize>,
    starts: Vec<usize>,
    pinned: HashSet<String>,
    width: usize,
    scroll: usize,
    height: usize,
    /// after re-rendering, jump to this fraction of the text
    anchor: Option<f64>,
    /// after re-rendering, jump to this message
    jump: Option<usize>,
}

impl Viewer {
    /// The message whose header is the first one visible.
    fn current(&self) -> usize {
        let i = self.starts.partition_point(|&s| s < self.scroll);
        if i < self.starts.len() {
            i
        } else {
            self.starts.len().saturating_sub(1)
        }
    }
}

enum Bg {
    Pack(u64, Result<Pack, String>),
    Report(String, Result<Vec<String>, String>),
    Scanned(Vec<Session>, u64),
    Progress(String),
    Done(String, bool),
    Searched(String, Vec<ops::Hit>),
    /// project brief: project dir, result (who wrote it, text)
    Brief(String, Result<(Client, String), String>),
    /// merged pack: result, target client, project dir, how many sessions
    Merged(Result<PathBuf, String>, Option<Client>, String, usize),
}

struct Toast {
    text: String,
    ok: bool,
    at: Instant,
}

type Launch = Box<dyn FnOnce() -> Command>;

pub struct App {
    reg: Registry,
    all: Vec<Session>,
    lists: Vec<Vec<usize>>,
    focus: Focus,
    pstate: ListState,
    sstate: TableState,
    filter: String,
    filtering: bool,
    modals: Vec<Modal>,
    viewer: Option<Viewer>,
    toast: Option<Toast>,
    busy: Option<String>,
    scanned: bool,
    tx: Sender<Bg>,
    rx: Receiver<Bg>,
    preview: Preview,
    pending: Option<(Launch, String)>,
    pack_request: u64,
    arch_bytes: u64,
    by_size: bool,
    quit: bool,
    tick: u64,
    auto_archived: bool,
    /// parent session key → indices of its subagent / child sessions
    children: HashMap<String, Vec<usize>>,
    /// sessions marked with Space (for merged handoffs)
    marked: HashSet<String>,
    /// stars and notes
    marks: HashMap<String, Mark>,
}

fn window_start(n: usize, visible: usize, selected: usize, offset: usize) -> usize {
    let visible = visible.max(1);
    offset
        .min(selected)
        .max(selected.saturating_sub(visible - 1))
        .min(n.saturating_sub(visible))
}

impl App {
    fn new(reg: Registry, start: Option<usize>, toast: Option<String>) -> App {
        let (tx, rx) = channel();
        let mut pstate = ListState::default();
        pstate.select(if reg.projects.is_empty() {
            None
        } else {
            Some(start.unwrap_or(0))
        });
        let mut sstate = TableState::default();
        sstate.select(Some(0));
        App {
            reg,
            all: vec![],
            lists: vec![],
            focus: if start.is_some() {
                Focus::Sessions
            } else {
                Focus::Projects
            },
            pstate,
            sstate,
            filter: String::new(),
            filtering: false,
            modals: vec![],
            viewer: None,
            toast: toast.map(|t| Toast {
                text: t,
                ok: true,
                at: Instant::now(),
            }),
            busy: Some("扫描会话…".into()),
            scanned: false,
            tx,
            rx,
            preview: Preview::default(),
            pending: None,
            pack_request: 0,
            arch_bytes: 0,
            by_size: false,
            quit: false,
            tick: 0,
            auto_archived: false,
            children: HashMap::new(),
            marked: HashSet::new(),
            marks: marks::load(),
        }
    }

    fn rescan(&mut self) {
        self.busy = Some("扫描会话…".into());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let s = scan();
            let b = archive_bytes();
            let _ = tx.send(Bg::Scanned(s, b));
        });
    }

    fn sort_sessions(&mut self, by_size: bool) {
        self.by_size = by_size;
        self.sstate = TableState::default().with_selected(Some(0));
        self.rebuild_selecting(None);
    }

    fn rebuild(&mut self) {
        self.rebuild_selecting(self.cur_session().map(Session::key));
    }

    fn rebuild_selecting(&mut self, keep_key: Option<String>) {
        let f = self.filter.to_lowercase();
        let mut lists: Vec<Vec<usize>> = vec![vec![]; self.reg.projects.len()];
        let keys: HashSet<String> = self.all.iter().map(|s| s.key()).collect();
        let mut children: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, s) in self.all.iter().enumerate() {
            if let Some(p) = &s.meta.parent {
                let pk = format!("{}:{p}", s.client.key());
                if keys.contains(&pk) {
                    children.entry(pk).or_default().push(i);
                }
            }
        }
        for (i, s) in self.all.iter().enumerate() {
            // children are reached from their parent's menu
            if s.meta
                .parent
                .as_ref()
                .is_some_and(|p| keys.contains(&format!("{}:{p}", s.client.key())))
            {
                continue;
            }
            if s.meta.user_msgs == 0 && s.arch != Arch::Only && s.client != Client::Antigravity {
                continue;
            }
            if s.meta.cwd.is_empty() {
                continue;
            }
            let Some(pi) = self.reg.find(&s.meta.cwd) else { continue };
            if !f.is_empty() {
                let mk = self.marks.get(&s.key());
                let hay = format!(
                    "{} {} {} {} {} {} {}",
                    s.meta.title,
                    s.meta.id,
                    s.client.key(),
                    if s.client == Client::Antigravity { "agy" } else { "" },
                    s.meta.model.as_deref().unwrap_or_default(),
                    if mk.is_some_and(|m| m.star) { "★" } else { "" },
                    mk.map(|m| m.note.as_str()).unwrap_or("")
                )
                .to_lowercase();
                if !f.split_whitespace().all(|w| hay.contains(w)) {
                    continue;
                }
            }
            lists[pi].push(i);
        }
        if self.by_size {
            for list in &mut lists {
                list.sort_by_key(|&i| std::cmp::Reverse(self.all[i].storage_bytes()));
            }
        }
        self.lists = lists;
        self.children = children;
        if let Some(pi) = self.pstate.selected() {
            if pi >= self.reg.projects.len() {
                self.pstate.select(if self.reg.projects.is_empty() {
                    None
                } else {
                    Some(self.reg.projects.len() - 1)
                });
            }
        } else if !self.reg.projects.is_empty() {
            self.pstate.select(Some(0));
        }
        // keep the same session selected across rescans
        let list = self.cur_list();
        let pos = keep_key.and_then(|k| list.iter().position(|&i| self.all[i].key() == k));
        let n = list.len();
        let sel = pos.unwrap_or_else(|| self.sstate.selected().unwrap_or(0).min(n.saturating_sub(1)));
        self.sstate.select(Some(sel));
    }

    fn cur_project(&self) -> Option<&Project> {
        self.pstate.selected().and_then(|i| self.reg.projects.get(i))
    }
    fn cur_list(&self) -> &[usize] {
        self.pstate
            .selected()
            .and_then(|i| self.lists.get(i))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    fn cur_session(&self) -> Option<&Session> {
        let list = self.pstate.selected().and_then(|i| self.lists.get(i))?;
        let i = *list.get(self.sstate.selected()?)?;
        self.all.get(i)
    }

    fn say(&mut self, text: impl Into<String>, ok: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            ok,
            at: Instant::now(),
        });
    }

    fn poll_bg(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Bg::Scanned(s, b) => {
                    let keep_key = self.cur_session().map(Session::key);
                    self.all = s;
                    self.arch_bytes = b;
                    self.scanned = true;
                    self.busy = None;
                    self.preview.clear();
                    self.rebuild_selecting(keep_key);
                    if !self.auto_archived && self.reg.auto_archive {
                        self.auto_archived = true;
                        self.archive_many(None, true);
                    }
                }
                Bg::Progress(t) => self.busy = Some(t),
                Bg::Pack(request, r) => {
                    let Some(Modal::Pack(pv)) = self.modals.last_mut() else {
                        continue;
                    };
                    if pv.request != request {
                        continue;
                    }
                    pv.pack = Some(r);
                    pv.wrapped = None;
                    self.busy = None;
                }
                Bg::Report(key, r) => {
                    self.busy = None;
                    if let Some(Modal::Text { key: k, lines, .. }) = self.modals.last_mut() {
                        if *k == key {
                            *lines = match r {
                                Ok(l) => l,
                                Err(e) => vec![format!("分析失败：{e}")],
                            };
                        }
                    }
                }
                Bg::Brief(project, r) => {
                    self.busy = None;
                    match r {
                        Err(e) => self.say(format!("简报生成失败：{e}"), false),
                        Ok((who, text)) => {
                            let path = pack::packs_dir().join(format!("{}-brief.md", compact_stamp(now_ms())));
                            let _ = mkdir_private(&pack::packs_dir());
                            if let Err(e) = atomic_write(&path, text.as_bytes()) {
                                return self.say(format!("保存草稿失败：{e}"), false);
                            }
                            let p = path.display().to_string();
                            let mut lines = vec![
                                format!("{} 写好了项目简报（{} 行），草稿：", who.label(), text.lines().count()),
                                tilde(&p),
                                String::new(),
                            ];
                            lines.extend(text.lines().take(12).map(|l| fit(l, 90)));
                            if text.lines().count() > 12 {
                                lines.push("…".into());
                            }
                            let _ = project;
                            self.modals.push(Modal::Info {
                                title: "项目简报".into(),
                                lines,
                                actions: vec![
                                    item(
                                        "✓",
                                        "写进 AGENTS.md",
                                        "teri 区块，其余内容不动，有备份",
                                        Act::BriefWrite(p.clone()),
                                    ),
                                    item("≡", "用分页器看全文", "", Act::OpenPath(p)),
                                    item("✕", "先不写", "", Act::Close),
                                ],
                                sel: 0,
                            });
                        }
                    }
                }
                Bg::Searched(q, hs) => {
                    self.busy = None;
                    if let Some(Modal::Search {
                        ran, hits, sel, busy, ..
                    }) = self.modals.last_mut()
                    {
                        *ran = q;
                        *hits = hs;
                        *sel = 0;
                        *busy = false;
                    }
                }
                Bg::Merged(r, to, dir, n) => {
                    self.busy = None;
                    match (r, to) {
                        (Err(e), _) => self.say(format!("合并失败：{e}"), false),
                        (Ok(path), Some(to)) => {
                            let from = to;
                            let c = ops::handoff_cmd(from, to, &dir, &path, "");
                            self.marked.clear();
                            self.run_cmd(c, format!("teri › 合并 {n} 个会话，在 {} 新会话里继续", to.label()));
                        }
                        (Ok(path), None) => {
                            self.marked.clear();
                            self.info_with_open(
                                "合并交接包",
                                vec![format!("合并了 {n} 个会话"), tilde(&path.display().to_string())],
                                path.display().to_string(),
                            );
                        }
                    }
                }
                Bg::Done(t, ok) => {
                    self.busy = None;
                    if !t.is_empty() {
                        self.say(t, ok);
                    }
                    self.rescan();
                }
            }
        }
    }

    /// Archive every session of one project (or all managed projects) in the background.
    fn archive_many(&mut self, project: Option<usize>, quiet: bool) {
        let todo: Vec<Session> = self
            .lists
            .iter()
            .enumerate()
            .filter(|(pi, _)| project.is_none_or(|p| p == *pi))
            .flat_map(|(_, l)| l.iter().map(|&i| &self.all[i]))
            .filter(|s| needs_archive(s))
            .cloned()
            .collect();
        if todo.is_empty() {
            if !quiet {
                self.say("没有需要归档的新内容", true);
            }
            return;
        }
        let tx = self.tx.clone();
        let n = todo.len();
        self.busy = Some(format!("归档 0/{n}"));
        std::thread::spawn(move || {
            let (mut ok, mut err) = (0, vec![]);
            for (k, s) in todo.iter().enumerate() {
                let _ = tx.send(Bg::Progress(format!("归档 {}/{n}  {}", k + 1, s.short_id())));
                match archive(s) {
                    Ok(_) => ok += 1,
                    Err(e) => err.push(format!("{}: {e}", s.short_id())),
                }
            }
            let msg = if err.is_empty() {
                if quiet {
                    format!("自动归档了 {ok} 个有新内容的会话")
                } else {
                    format!("已归档 {ok} 个会话")
                }
            } else {
                format!("归档 {ok} 个，失败 {}：{}", err.len(), err.join("；"))
            };
            let _ = tx.send(Bg::Done(msg, err.is_empty()));
        });
    }

    fn open_viewer(&mut self) {
        let Some(s) = self.cur_session().cloned() else { return };
        self.open_viewer_for(s);
    }

    fn open_viewer_for(&mut self, s: Session) {
        self.open_viewer_at(s, false, None);
    }

    fn open_viewer_at(&mut self, s: Session, tools: bool, jump: Option<usize>) {
        if !s.has_transcript() {
            return self.say(NO_TRANSCRIPT, false);
        }
        match ops::messages(&s, tools) {
            Ok(msgs) => {
                self.viewer = Some(Viewer {
                    sess: s.key(),
                    client: s.client,
                    title: s.title(),
                    tools,
                    msgs,
                    lines: vec![],
                    users: vec![],
                    starts: vec![],
                    pinned: pins::for_session(&s.key()).into_iter().map(|p| p.fp).collect(),
                    width: 0,
                    scroll: usize::MAX,
                    height: 20,
                    anchor: None,
                    jump,
                });
            }
            Err(e) => self.say(format!("读取失败：{e}"), false),
        }
    }

    // ------------------------------------------------------------ menus

    fn session_menu(&mut self) {
        let Some(s) = self.cur_session().cloned() else { return };
        let only = s.arch == Arch::Only;
        let resume = resume_blocker(&s);
        let others = self.reg.projects.len() > 1;
        let copy_hint = |h: &'static str| {
            if s.client.can_copy() {
                h
            } else {
                "OpenCode 暂不支持"
            }
        };
        let mut items = vec![
            Item {
                enabled: resume.is_none(),
                ..item(
                    "▶",
                    format!("继续这个会话（{}）", s.client.label()),
                    resume.unwrap_or("原生恢复"),
                    Act::Resume,
                )
            },
            item(
                "≡",
                "查看全文",
                if s.client.read_only() {
                    "→  p 钉住"
                } else {
                    "→  p 钉住  f 分叉"
                },
                Act::View,
            ),
            item("◔", "上下文分析", "构成、压缩记录、能省下的", Act::Analyze),
        ];
        let starred = self.marks.get(&s.key()).is_some_and(|m| m.star);
        if let Some(n) = self.children.get(&s.key()).map(|v| v.len()) {
            items.push(item("⑂", format!("子代理会话（{n}）"), "只读查看", Act::Children));
        }
        if self.marked.len() >= 2 {
            items.insert(
                0,
                item(
                    "⧉",
                    format!("合并已选的 {} 个会话…", self.marked.len()),
                    "空格选择，合并成一个交接包",
                    Act::MergeMenu,
                ),
            );
        }
        // one handoff entry per other product, the default target first
        if s.has_transcript() {
            let default = s.client.other();
            let mut targets: Vec<Client> = launch_clients().collect();
            targets.sort_by_key(|&c| (c == s.client, c != default));
            for c in targets {
                items.push(if c == s.client {
                    item(
                        "↻",
                        format!("在 {} 新会话里继续", c.label()),
                        "带上交接包",
                        Act::Continue(c),
                    )
                } else {
                    item(
                        "⇄",
                        format!("转到 {} 继续", c.label()),
                        if c == default { "t" } else { "跨产品交接" },
                        Act::Continue(c),
                    )
                });
            }
        }
        items.extend([
            Item {
                enabled: !only && s.client != Client::OpenCode,
                ..item(
                    "✂",
                    "瘦身后继续（新会话）",
                    if s.client == Client::OpenCode {
                        "OpenCode 暂不支持"
                    } else {
                        "大段工具输出换成一行，原会话不动"
                    },
                    Act::Slim,
                )
            },
            item("✎", "只生成交接包", "z", Act::PackOnly),
            item("✐", "改名…", "写回客户端自己的标题", Act::RenameAsk),
            item("★", if starred { "取消星标" } else { "加星标" }, "s", Act::Star),
            item("✎", "备注…", "只存在 teri 里", Act::NoteAsk),
            item(
                "⇩",
                "导出…",
                if s.client.read_only() {
                    "Markdown / 交接包"
                } else {
                    "Markdown / JSONL"
                },
                Act::ExportMenu,
            ),
            Item {
                enabled: others && s.client.can_copy(),
                ..item("⧉", "复制到其他项目…", copy_hint("保留原会话"), Act::CopyMenu)
            },
            Item {
                enabled: others && s.client.can_copy(),
                ..item("➜", "移动到其他项目…", copy_hint("原会话归档后删除"), Act::MoveMenu)
            },
        ]);
        if only {
            items.push(item("↺", "从归档恢复", "写回原位置", Act::Restore));
        } else {
            items.push(Item {
                enabled: s.arch != Arch::Current,
                ..item(
                    "▣",
                    "立即归档",
                    if s.arch == Arch::Current { "已是最新" } else { "" },
                    Act::Archive,
                )
            });
            items.push(item("✕", "删除", "先归档再删", Act::Delete));
        }
        items.retain(|it| it.act.unavailable(&s).is_none());
        let status = if !s.has_transcript() {
            "（仅会话信息）"
        } else if s.client.read_only() {
            "（只读）"
        } else {
            ""
        };
        let title = format!("{}{status}：{}", s.client.label(), fit(&s.title(), 40));
        self.modals.push(Modal::Menu { title, items, sel: 0 });
    }

    fn project_menu(&mut self) {
        let Some(p) = self.cur_project().cloned() else { return };
        let auto = self.reg.auto_archive;
        let mut items = vec![item("≡", "查看会话", "→", Act::ProjSessions)];
        items.extend(launch_clients().map(|c| {
            item(
                "+",
                format!("新建 {} 会话", c.label()),
                "在项目目录启动",
                Act::ProjNew(c),
            )
        }));
        items.extend([
            item("▣", "归档全部会话", "跳过只读和已归档会话", Act::ProjArchiveAll),
            item(
                "⚙",
                format!("自动归档：{}", if auto { "开" } else { "关" }),
                "启动 teri 时归档有新内容的会话",
                Act::ProjAutoArchive,
            ),
            item("⚙", "压缩策略…", "Claude / Codex / OpenCode", Act::Policy),
            item("☰", "项目记忆…", "AGENTS.md / CLAUDE.md、项目简报", Act::MemoryMenu),
            item("▤", "空间用量…", "按客户端查看会话大小和归档占用", Act::Storage),
            item("✕", "移出管理名单", "不删除任何文件", Act::ProjRemove),
        ]);
        self.modals.push(Modal::Menu {
            title: p.name.clone(),
            items,
            sel: 0,
        });
    }

    fn pick_project_menu(&mut self, mv: bool) {
        let cur = self.pstate.selected().unwrap_or(0);
        let items: Vec<Item> = self
            .reg
            .projects
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != cur)
            .map(|(i, p)| {
                item(
                    "›",
                    p.name.clone(),
                    p.path.clone(),
                    if mv { Act::MoveTo(i) } else { Act::CopyTo(i) },
                )
            })
            .collect();
        let title = if mv {
            "移动到哪个项目"
        } else {
            "复制到哪个项目"
        };
        self.modals.push(Modal::Menu {
            title: title.into(),
            items,
            sel: 0,
        });
    }

    fn run_cmd(&mut self, cmd: Command, banner: String) {
        self.pending = Some((Box::new(move || cmd), banner));
    }

    fn act(&mut self, a: Act) {
        let sess = self.cur_session().cloned();
        if let Some(reason) = sess.as_ref().and_then(|s| a.unavailable(s)) {
            return self.say(reason, false);
        }
        let proj = self.cur_project().cloned();
        let proj_dir = proj.as_ref().map(|p| p.path.clone()).unwrap_or_else(|| ".".into());
        match a {
            Act::Close => {
                self.modals.pop();
            }
            Act::OpenPath(p) => {
                self.modals.clear();
                self.run_cmd(open_file_cmd(&p, false), String::new());
            }
            Act::Resume => {
                let Some(s) = sess else { return };
                self.modals.clear();
                if let Some(reason) = resume_blocker(&s) {
                    return self.say(reason, false);
                }
                if let Err(e) = ops::prepare_resume(&s) {
                    self.say(e, false);
                    return;
                }
                let c = ops::resume_cmd(&s, &proj_dir);
                self.run_cmd(c, format!("teri › {} 继续会话 {}", s.client.label(), s.short_id()));
            }
            Act::View => {
                self.modals.clear();
                self.open_viewer();
            }
            Act::Children => {
                let Some(s) = sess else { return };
                let mut kids = self.children.get(&s.key()).cloned().unwrap_or_default();
                kids.sort_by_key(|&i| self.all[i].meta.first_ts);
                let items = kids
                    .into_iter()
                    .map(|i| {
                        let k = &self.all[i];
                        let label = k.meta.agent.clone().unwrap_or_else(|| "subagent".into());
                        item(
                            "⑂",
                            fit(&label, 44),
                            format!(
                                "{}  {} 条  {}",
                                k.storage_label(),
                                k.meta.msgs,
                                ago(k.meta.last_ts, now_ms())
                            ),
                            Act::ViewIdx(i),
                        )
                    })
                    .collect();
                self.modals.push(Modal::Menu {
                    title: format!("子代理：{}", fit(&s.title(), 30)),
                    items,
                    sel: 0,
                });
            }
            Act::DoFork(key, turns) => {
                self.modals.clear();
                let Some(s) = self.all.iter().find(|s| s.key() == key).cloned() else {
                    return;
                };
                if s.client.read_only() {
                    return self.say(READ_ONLY, false);
                }
                match ops::fork_at(&s, turns, &proj_dir) {
                    Ok((c, what)) => {
                        self.viewer = None;
                        self.run_cmd(c, format!("teri › {} 会话 {}：{what}", s.client.label(), s.short_id()));
                    }
                    Err(e) => self.say(format!("分叉失败：{e}"), false),
                }
            }
            Act::Star => {
                let Some(s) = sess else { return };
                match marks::update(&s.key(), |m| m.star = !m.star) {
                    Ok(m) => {
                        self.modals.clear();
                        self.marks.insert(s.key(), m.clone());
                        self.say(if m.star { "已加星标" } else { "已取消星标" }, true);
                    }
                    Err(e) => self.say(format!("保存失败：{e}"), false),
                }
            }
            Act::RenameAsk => {
                let Some(s) = sess else { return };
                self.modals.clear();
                self.modals.push(Modal::Input {
                    title: "改名".into(),
                    hint: format!("写回 {} 自己的标题记录，在它的会话列表里也能看到", s.client.label()),
                    value: s.meta.title.clone(),
                    kind: InputKind::Rename(s.key()),
                });
            }
            Act::NoteAsk => {
                let Some(s) = sess else { return };
                self.modals.clear();
                self.modals.push(Modal::Input {
                    title: "备注".into(),
                    hint: "只存在 teri 里（marks.json），显示在预览上方；清空即删除".into(),
                    value: self.marks.get(&s.key()).map(|m| m.note.clone()).unwrap_or_default(),
                    kind: InputKind::Note(s.key()),
                });
            }
            Act::Storage => {
                let Some(pi) = self.pstate.selected() else { return };
                let lines = crate::prune::usage(&self.reg, pi, &self.all);
                self.modals.clear();
                self.modals.push(Modal::Info {
                    title: "项目空间用量".into(),
                    lines,
                    actions: vec![
                        item("↓", "按占用从大到小查看会话", "", Act::Largest),
                        item("✓", "关闭", "", Act::Close),
                    ],
                    sel: 0,
                });
            }
            Act::Largest => {
                self.modals.clear();
                self.focus = Focus::Sessions;
                self.filter.clear();
                self.sort_sessions(true);
            }
            Act::MemoryMenu => {
                let st = crate::memory::status(&proj_dir);
                let who = crate::memory::summarizer(Client::Claude)
                    .map(|c| c.label())
                    .unwrap_or("（没找到 claude / codex）");
                let lines = vec![
                    format!(
                        "AGENTS.md：{}（Codex、OpenCode 原生读取）",
                        if st.agents.is_some() { "有" } else { "没有" }
                    ),
                    format!(
                        "CLAUDE.md：{}（Claude Code 原生读取）",
                        if st.claude.is_some() { "有" } else { "没有" }
                    ),
                    format!(
                        "Claude 读到 AGENTS.md：{}",
                        if st.linked { "是（@AGENTS.md）" } else { "否" }
                    ),
                    format!("teri 项目简报：{}", if st.brief { "已写入" } else { "没有" }),
                ];
                let actions = vec![
                    item(
                        "✎",
                        format!("生成项目简报（{who}）"),
                        "从最近 10 个会话提炼，先预览",
                        Act::BriefGen,
                    ),
                    Item {
                        enabled: st.agents.is_some() && !st.linked,
                        ..item(
                            "@",
                            "让 CLAUDE.md 引用 AGENTS.md",
                            if st.linked {
                                "已引用"
                            } else if st.agents.is_none() {
                                "先要有 AGENTS.md"
                            } else {
                                "加一行 @AGENTS.md，三家读同一份"
                            },
                            Act::LinkClaude,
                        )
                    },
                    item("✕", "关闭", "", Act::Close),
                ];
                self.modals.clear();
                self.modals.push(Modal::Info {
                    title: "项目记忆".into(),
                    lines,
                    actions,
                    sel: 0,
                });
            }
            Act::BriefGen => {
                self.modals.clear();
                self.busy = Some("正在提炼项目简报…".into());
                let all = self.all.clone();
                let dir = proj_dir.clone();
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let r = crate::memory::brief(&all, &dir);
                    let _ = tx.send(Bg::Brief(dir, r));
                });
            }
            Act::BriefWrite(draft) => {
                self.modals.clear();
                match std::fs::read_to_string(&draft)
                    .map_err(|e| e.to_string())
                    .and_then(|t| crate::memory::write_brief(&proj_dir, &t))
                {
                    Ok(p) => {
                        let linked = crate::memory::status(&proj_dir).linked;
                        self.say(
                            format!(
                                "已写入 {}{}",
                                tilde(&p.display().to_string()),
                                if linked {
                                    ""
                                } else {
                                    "；Claude 还要在「项目记忆」里引用 AGENTS.md"
                                }
                            ),
                            true,
                        );
                    }
                    Err(e) => self.say(format!("写入失败：{e}"), false),
                }
            }
            Act::LinkClaude => {
                self.modals.clear();
                match crate::memory::link_claude(&proj_dir) {
                    Ok(p) => self.say(
                        format!("已在 {} 加上 @AGENTS.md", tilde(&p.display().to_string())),
                        true,
                    ),
                    Err(e) => self.say(e, false),
                }
            }
            Act::MergeMenu => {
                let mut items = vec![item("✎", "只生成合并交接包", "", Act::Merge(None))];
                for c in launch_clients() {
                    items.push(item(
                        "⇄",
                        format!("在 {} 新会话里继续", c.label()),
                        "",
                        Act::Merge(Some(c)),
                    ));
                }
                self.modals.push(Modal::Menu {
                    title: format!("合并 {} 个会话", self.marked.len()),
                    items,
                    sel: 0,
                });
            }
            Act::Merge(to) => {
                self.modals.clear();
                let list: Vec<Session> = self
                    .all
                    .iter()
                    .filter(|s| self.marked.contains(&s.key()))
                    .cloned()
                    .collect();
                let n = list.len();
                if n < 2 || n != self.marked.len() || list.iter().any(|s| !s.has_transcript()) {
                    self.marked.clear();
                    return self.say("会话已变更，请重新选择有正文的会话", false);
                }
                self.busy = Some(format!("合并 {n} 个会话…"));
                let tx = self.tx.clone();
                let dir = proj_dir.clone();
                std::thread::spawn(move || {
                    let r = pack::build_merged(&list, &dir, to).map(|(_, p)| p);
                    let _ = tx.send(Bg::Merged(r, to, dir, n));
                });
            }
            Act::ViewIdx(i) => {
                self.modals.clear();
                if let Some(k) = self.all.get(i).cloned() {
                    self.open_viewer_for(k);
                }
            }
            Act::Continue(to) => self.open_pack(Some(to)),
            Act::PackOnly => self.open_pack(None),
            Act::Analyze => {
                let Some(s) = sess else { return };
                self.modals.clear();
                let key = s.key();
                self.modals.push(Modal::Text {
                    title: format!("上下文分析：{}", fit(&s.title(), 40)),
                    key: key.clone(),
                    lines: vec!["分析中…".into()],
                    scroll: 0,
                });
                self.busy = Some("分析上下文…".into());
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let r = context::load(&s).map(|d| context::report(&s, &d));
                    let _ = tx.send(Bg::Report(key, r));
                });
            }
            Act::Slim => {
                let Some(s) = sess else { return };
                self.modals.push(Modal::Confirm {
                    title: "瘦身后继续".into(),
                    body: vec![
                        fit(&s.title(), 50),
                        String::new(),
                        "复制出一个新会话：超过 1.5k token 的工具输出换成一行说明，".into(),
                        "其余原样保留，然后在新会话里继续。原会话不改动。".into(),
                    ],
                    yes: "瘦身并继续".into(),
                    act: Act::DoSlim,
                    sel: 1,
                });
            }
            Act::DoSlim => {
                let Some(s) = sess else { return };
                self.modals.clear();
                match ops::slim_copy(&s) {
                    Ok((id, _, saved)) => {
                        let mut ns = s.clone();
                        ns.meta.id = id.clone();
                        let c = ops::resume_cmd(&ns, &proj_dir);
                        let banner = format!(
                            "teri › {} 会话 {} 瘦身为新会话 {}，省下约 {} token",
                            s.client.label(),
                            s.short_id(),
                            &id[..8],
                            human_tokens(saved)
                        );
                        self.run_cmd(c, banner);
                    }
                    Err(e) => self.say(format!("瘦身失败：{e}"), false),
                }
            }
            Act::Policy => {
                self.modals.clear();
                self.open_policy();
            }
            Act::EditPrompt => {
                let _ = pack::prompt();
                self.run_cmd(
                    open_file_cmd(&pack::prompt_path().display().to_string(), true),
                    String::new(),
                );
            }
            Act::ExportMenu => {
                let Some(s) = sess else { return };
                let items = [ExportKind::Chat, ExportKind::Full, ExportKind::Raw, ExportKind::Pack]
                    .into_iter()
                    .filter(|&k| Act::Export(k).unavailable(&s).is_none())
                    .map(|k| item("⇩", k.label_for(s.client), "", Act::Export(k)))
                    .collect();
                let title = format!("导出到 {}", tilde(&ops::exports_dir(&proj_dir).display().to_string()));
                self.modals.push(Modal::Menu { title, items, sel: 0 });
            }
            Act::Export(k) => {
                let Some(s) = sess else { return };
                self.modals.clear();
                match ops::export(&s, k, &proj_dir) {
                    Ok((p, n)) => {
                        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                        self.info_with_open(
                            "已导出",
                            vec![
                                format!("{}  {}", k.label_for(s.client), human_size(size)),
                                if n > 0 {
                                    format!("已遮盖 {n} 处疑似密钥")
                                } else {
                                    "未发现疑似密钥".into()
                                },
                            ],
                            p.display().to_string(),
                        );
                    }
                    Err(e) => self.say(format!("导出失败：{e}"), false),
                }
            }
            Act::CopyMenu => self.pick_project_menu(false),
            Act::MoveMenu => self.pick_project_menu(true),
            Act::CopyTo(t) | Act::MoveTo(t) => {
                let mv = matches!(a, Act::MoveTo(_));
                let (Some(s), Some(p)) = (sess, proj) else { return };
                let Some(tp) = self.reg.projects.get(t).cloned() else {
                    return;
                };
                self.modals.clear();
                // a session may live in a sub-directory of the project; map relative to the project root
                match ops::copy_to(&s, &p.path, &tp.path) {
                    Ok((id, _)) => {
                        if mv && s.path.is_some() {
                            match ops::delete(&s) {
                                Ok(()) => self.say(
                                    format!("已移动到 {}，新会话 {}（原会话已归档）", tp.name, &id[..8]),
                                    true,
                                ),
                                Err(e) => self.say(format!("已复制到 {}，但原会话没有删除：{e}", tp.name), false),
                            }
                        } else {
                            self.say(format!("已复制到 {}，新会话 {}", tp.name, &id[..8]), true);
                        }
                        self.rescan();
                    }
                    Err(e) => self.say(format!("复制失败：{e}"), false),
                }
            }
            Act::Archive => {
                let Some(s) = sess else { return };
                self.modals.clear();
                match archive(&s) {
                    Ok(true) => self.say(format!("已归档 {}", s.short_id()), true),
                    Ok(false) => self.say("已经是最新归档", true),
                    Err(e) => self.say(format!("归档失败：{e}"), false),
                }
                self.rescan();
            }
            Act::Restore => {
                let Some(s) = sess else { return };
                self.modals.clear();
                match restore(&s) {
                    Ok(p) => self.say(format!("已恢复到 {}", tilde(&p.display().to_string())), true),
                    Err(e) => self.say(format!("恢复失败：{e}"), false),
                }
                self.rescan();
            }
            Act::Delete => {
                let Some(s) = sess else { return };
                if s.path.is_none() {
                    self.say("这条会话只剩归档，没有原生会话可删", false);
                    return;
                }
                self.modals.push(Modal::Confirm {
                    title: "删除原生会话".into(),
                    body: vec![
                        fit(&s.title(), 50),
                        format!("{}  {}", s.client.label(), s.short_id()),
                        s.storage_breakdown(),
                        String::new(),
                        "删除前会更新并校验归档。归档仍占空间，可恢复。".into(),
                    ],
                    yes: "删除".into(),
                    act: Act::DoDelete(Box::new(s)),
                    sel: 0,
                });
            }
            Act::DoDelete(confirmed) => {
                self.modals.clear();
                let Some(s) = sess.filter(|s| {
                    s.key() == confirmed.key()
                        && s.path == confirmed.path
                        && s.size == confirmed.size
                        && s.mtime == confirmed.mtime
                }) else {
                    self.say("所选会话已变更，请重新选择", false);
                    return;
                };
                match ops::delete(&s) {
                    Ok(()) => self.say(format!("已删除 {}（归档保留）", s.short_id()), true),
                    Err(e) => self.say(format!("删除失败：{e}"), false),
                }
                self.rescan();
            }
            Act::ProjSessions => {
                self.modals.clear();
                self.focus = Focus::Sessions;
            }
            Act::ProjNew(c) => {
                self.modals.clear();
                let cmd = ops::new_cmd(c, &proj_dir, None);
                self.run_cmd(cmd, format!("teri › 在 {} 新建 {} 会话", tilde(&proj_dir), c.label()));
            }
            Act::ProjArchiveAll => {
                self.modals.clear();
                let pi = self.pstate.selected();
                self.archive_many(pi, false);
            }
            Act::ProjAutoArchive => {
                self.reg.auto_archive = !self.reg.auto_archive;
                if let Err(e) = self.reg.save() {
                    self.say(e, false);
                }
                self.modals.pop();
                self.project_menu();
                if let Some(Modal::Menu { items, sel, .. }) = self.modals.last_mut() {
                    *sel = items
                        .iter()
                        .position(|i| matches!(i.act, Act::ProjAutoArchive))
                        .unwrap_or(0);
                }
            }
            Act::ProjRemove => {
                let Some(p) = proj else { return };
                self.modals.push(Modal::Confirm {
                    title: "移出管理名单".into(),
                    body: vec![
                        p.name.clone(),
                        tilde(&p.path),
                        String::new(),
                        "只是不再显示；会话文件和归档都不动。".into(),
                    ],
                    yes: "移出".into(),
                    act: Act::DoProjRemove,
                    sel: 0,
                });
            }
            Act::DoProjRemove => {
                self.modals.clear();
                if let Some(i) = self.pstate.selected() {
                    let p = self.reg.projects.remove(i);
                    match self.reg.save() {
                        Ok(()) => self.say(format!("已移出 {}", p.name), true),
                        Err(e) => self.say(e, false),
                    }
                    self.focus = Focus::Projects;
                    self.rebuild();
                }
            }
        }
    }

    fn info_with_open(&mut self, title: &str, mut lines: Vec<String>, path: String) {
        lines.insert(0, tilde(&path));
        self.modals.push(Modal::Info {
            title: title.into(),
            lines,
            actions: vec![
                item("≡", "用分页器打开", "", Act::OpenPath(path)),
                item("✓", "好", "", Act::Close),
            ],
            sel: 1,
        });
    }

    // ------------------------------------------------------------ pack panel

    fn open_pack(&mut self, target: Option<Client>) {
        let Some(s) = self.cur_session().cloned() else { return };
        self.modals.clear();
        self.pack_request += 1;
        let request = self.pack_request;
        self.modals.push(Modal::Pack(Box::new(PackView {
            request,
            key: s.key(),
            title: s.title(),
            from: s.client,
            target,
            pack: None,
            edited: None,
            edit_error: None,
            wrapped: None,
            scroll: 0,
            height: 20,
        })));
        let proj_dir = self.cur_project().map(|p| p.path.clone()).unwrap_or_else(|| ".".into());
        self.busy = Some("生成交接包…".into());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = pack::build(&s, &proj_dir, target);
            let _ = tx.send(Bg::Pack(request, r));
        });
    }

    /// Write the preview once and reuse the same file for subsequent edits.
    fn pack_edit(&mut self) {
        let Some(s) = self.cur_session().cloned() else { return };
        let Some(Modal::Pack(pv)) = self.modals.last_mut() else {
            return;
        };
        if pv.key != s.key() {
            return self.say("请重新选择会话", false);
        }
        let path = match (&pv.edited, &pv.pack) {
            (Some(p), _) => p.clone(),
            (None, Some(Ok(p))) => match pack::write(&s, p) {
                Ok(x) => x,
                Err(e) => return self.say(format!("写入交接包失败：{e}"), false),
            },
            _ => return self.say("交接包尚未生成", false),
        };
        pv.edited = Some(path.clone());
        self.run_cmd(open_file_cmd(&path.display().to_string(), true), String::new());
    }

    fn pack_enter(&mut self) {
        let Some(Modal::Pack(pv)) = self.modals.last() else {
            return;
        };
        let (target, from) = (pv.target, pv.from);
        let Some(Ok(p)) = &pv.pack else { return };
        let edited = pv.edited.clone();
        if let Some(error) = &pv.edit_error {
            return self.say(error.clone(), false);
        }
        if let Some(file) = &edited {
            if std::fs::read(file).as_deref().ok() != Some(p.text.as_bytes()) {
                return self.say("编辑文件已变更，请按 e 重新核对", false);
            }
        }
        let Some(s) = self.cur_session().filter(|s| s.key() == pv.key).cloned() else {
            self.modals.clear();
            return self.say("会话列表已更新，请重新选择会话", false);
        };
        let proj_dir = self.cur_project().map(|p| p.path.clone()).unwrap_or_else(|| ".".into());
        let mut title = ops::handoff_title(&s);
        if edited.is_some()
            && !p
                .text
                .lines()
                .any(|l| l.starts_with("- 来源：") && l.ends_with(&format!("（{title}）")))
        {
            title.clear();
        }
        let tokens = human_tokens(p.tokens);
        let source_tokens = human_tokens(p.source_tokens);
        let redactions = p.redactions;
        let pack_clone = p.clone();
        self.modals.clear();
        match target {
            Some(to) if crate::native_handoff::supports(to) && edited.is_none() && !pack_clone.turns.is_empty() => {
                let turns = pack_clone.turns.len();
                let banner = format!(
                    "teri › {} 会话 {} 原生转为 {} 新会话（{turns} 轮，约 {tokens} token）",
                    from.label(),
                    s.short_id(),
                    to.label()
                );
                let s_fallback = s.clone();
                self.pending = Some((
                    Box::new(
                        move || match crate::native_handoff::create(to, &proj_dir, &title, &pack_clone) {
                            Ok(nh) => nh.cmd,
                            Err(err) => {
                                eprintln!("teri › 原生转换失败，回退为交接文件：{err}");
                                match pack::write_for(&s_fallback, &pack_clone, Some(to)) {
                                    Ok(path) => ops::handoff_cmd(from, to, &proj_dir, &path, &title),
                                    Err(_) => ops::new_cmd(to, &proj_dir, None),
                                }
                            }
                        },
                    ),
                    banner,
                ));
            }
            Some(to) => {
                let path = match edited {
                    Some(x) if !to.read_only() => x,
                    _ => match pack::write_for(&s, &pack_clone, Some(to)) {
                        Ok(x) => x,
                        Err(e) => return self.say(format!("写入交接包失败：{e}"), false),
                    },
                };
                let banner = format!(
                    "teri › {} 会话 {} 的交接包约 {tokens} token，在 {} 新会话里继续",
                    from.label(),
                    s.short_id(),
                    to.label()
                );
                // Prepare the target session after restoring the terminal.
                self.pending = Some((
                    Box::new(move || ops::handoff_cmd(from, to, &proj_dir, &path, &title)),
                    banner,
                ));
            }
            None => {
                let path = match edited {
                    Some(x) => x,
                    None => match pack::write_for(&s, &pack_clone, None) {
                        Ok(x) => x,
                        Err(e) => return self.say(format!("写入交接包失败：{e}"), false),
                    },
                };
                self.info_with_open(
                    "交接包已生成",
                    vec![
                        format!("交接包约 {tokens} token（原上下文约 {source_tokens}）"),
                        if redactions > 0 {
                            format!("已遮盖 {redactions} 处疑似密钥")
                        } else {
                            "未发现疑似密钥".into()
                        },
                    ],
                    path.display().to_string(),
                )
            }
        }
    }

    // ------------------------------------------------------------ policy panel

    fn open_policy(&mut self) {
        let mut scopes = vec![];
        if let Some(p) = self.cur_project() {
            scopes.push(Scope::Project(p.path.clone()));
        }
        scopes.push(Scope::Global);
        let codex_window = self
            .all
            .iter()
            .filter(|s| s.client == Client::Codex && s.meta.window.is_some())
            .max_by_key(|s| s.meta.last_ts)
            .and_then(|s| s.meta.window)
            .unwrap_or(258_400);
        let (old, err) = match policy::read(&scopes[0]) {
            Ok(p) => (p, None),
            Err(e) => (Policy::default(), Some(e)),
        };
        self.modals.push(Modal::Policy(Box::new(PolicyView {
            scopes,
            scope: 0,
            new: old.clone(),
            old,
            sel: 1,
            codex_window,
            err,
        })));
    }

    fn policy_key(&mut self, k: KeyEvent) {
        let Some(Modal::Policy(pv)) = self.modals.last_mut() else {
            return;
        };
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => pv.sel = if pv.sel == 0 { POLICY_ROWS - 1 } else { pv.sel - 1 },
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => pv.sel = (pv.sel + 1) % POLICY_ROWS,
            KeyCode::Left | KeyCode::Char('h') => policy_cycle(pv, -1),
            KeyCode::Right | KeyCode::Char('l') => policy_cycle(pv, 1),
            KeyCode::Esc | KeyCode::Char('q') => {
                let dirty = pv.old != pv.new;
                self.modals.pop();
                if dirty {
                    self.say("改动没有保存", false);
                }
            }
            KeyCode::Enter => {
                if pv.sel == POLICY_ROWS - 1 {
                    self.act(Act::EditPrompt);
                    return;
                }
                if pv.old == pv.new {
                    self.modals.pop();
                    return;
                }
                let scope = pv.scopes[pv.scope].clone();
                match policy::write(&scope, &pv.old, &pv.new) {
                    Ok(files) => {
                        pv.old = pv.new.clone();
                        pv.err = None;
                        let names: Vec<String> = files.iter().map(|f| tilde(&f.display().to_string())).collect();
                        let mut msg = format!(
                            "已保存（{}）：{}；改动前的文件都有 .teri-bak 备份",
                            scope.label(),
                            names.join("、")
                        );
                        if pv.new.codex_hooks {
                            msg.push_str("。Codex 钩子首次运行前要在 Codex 里用 /hooks 信任");
                        }
                        self.say(msg, true);
                    }
                    Err(e) => pv.err = Some(e),
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ keys

    fn key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL) && matches!(k.code, KeyCode::Char('c')) {
            self.quit = true;
            return;
        }
        if !self.modals.is_empty() {
            return self.key_modal(k);
        }
        if self.viewer.is_some() {
            return self.key_viewer(k);
        }
        if self.filtering {
            match k.code {
                KeyCode::Esc => {
                    self.filtering = false;
                    self.filter.clear();
                }
                KeyCode::Enter | KeyCode::Down => self.filtering = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) => self.filter.push(c),
                _ => {}
            }
            self.sstate.select(Some(0));
            self.rebuild();
            return;
        }
        let n_proj = self.reg.projects.len();
        let n_sess = self.cur_list().len();
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_sel(-1, n_proj, n_sess),
            KeyCode::Down | KeyCode::Char('j') => self.move_sel(1, n_proj, n_sess),
            KeyCode::PageUp => self.move_sel(-10, n_proj, n_sess),
            KeyCode::PageDown => self.move_sel(10, n_proj, n_sess),
            KeyCode::Home | KeyCode::Char('g') => self.move_sel(-100_000, n_proj, n_sess),
            KeyCode::End | KeyCode::Char('G') => self.move_sel(100_000, n_proj, n_sess),
            KeyCode::Right | KeyCode::Char('l') => match self.focus {
                Focus::Projects => {
                    if n_proj > 0 {
                        self.focus = Focus::Sessions
                    }
                }
                Focus::Sessions => self.open_viewer(),
            },
            KeyCode::Left | KeyCode::Char('h') => self.focus = Focus::Projects,
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = if self.focus == Focus::Projects {
                    Focus::Sessions
                } else {
                    Focus::Projects
                }
            }
            KeyCode::Enter => match self.focus {
                Focus::Projects => self.project_menu(),
                Focus::Sessions => self.session_menu(),
            },
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.rebuild();
                } else if self.focus == Focus::Sessions {
                    self.focus = Focus::Projects;
                } else {
                    self.quit = true;
                }
            }
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('/') => {
                self.focus = Focus::Sessions;
                self.filtering = true;
            }
            KeyCode::Char('?') => self.modals.push(Modal::Help),
            KeyCode::Char('r') | KeyCode::F(5) => self.rescan(),
            KeyCode::Char('b') if self.focus == Focus::Sessions => self.sort_sessions(!self.by_size),
            KeyCode::Char('a') if self.focus == Focus::Sessions => self.act(Act::Archive),
            KeyCode::Char('e') if self.focus == Focus::Sessions => self.act(Act::ExportMenu),
            KeyCode::Char('c') if self.focus == Focus::Sessions => self.act(Act::Resume),
            KeyCode::Char('i') if self.focus == Focus::Sessions => self.act(Act::Analyze),
            KeyCode::Char('s') if self.focus == Focus::Sessions => self.act(Act::Star),
            KeyCode::Char('S') => self.modals.push(Modal::Search {
                query: String::new(),
                ran: String::new(),
                hits: vec![],
                sel: 0,
                busy: false,
            }),
            KeyCode::Char(' ') if self.focus == Focus::Sessions => {
                if let Some(s) = self.cur_session() {
                    if !s.has_transcript() {
                        return self.say(NO_TRANSCRIPT, false);
                    }
                    let k = s.key();
                    if !self.marked.remove(&k) {
                        self.marked.insert(k);
                    }
                    self.move_sel(1, n_proj, n_sess);
                }
            }
            KeyCode::Char('z') if self.focus == Focus::Sessions => self.act(Act::PackOnly),
            KeyCode::Char('t') if self.focus == Focus::Sessions => {
                if let Some(s) = self.cur_session() {
                    let o = s.client.other();
                    self.act(Act::Continue(o));
                }
            }
            KeyCode::Delete | KeyCode::Char('d') if self.focus == Focus::Sessions => self.act(Act::Delete),
            _ => {}
        }
    }

    fn move_sel(&mut self, d: i64, n_proj: usize, n_sess: usize) {
        let mv = |cur: usize, n: usize| -> usize {
            if n == 0 {
                return 0;
            }
            (cur as i64 + d).clamp(0, n as i64 - 1) as usize
        };
        match self.focus {
            Focus::Projects => {
                let c = self.pstate.selected().unwrap_or(0);
                let nc = mv(c, n_proj);
                if nc != c {
                    self.pstate.select(Some(nc));
                    self.sstate.select(Some(0));
                    *self.sstate.offset_mut() = 0;
                }
            }
            Focus::Sessions => {
                let c = self.sstate.selected().unwrap_or(0);
                self.sstate.select(Some(mv(c, n_sess)));
            }
        }
    }

    fn key_modal(&mut self, k: KeyEvent) {
        let Some(m) = self.modals.last_mut() else { return };
        match m {
            Modal::Help => {
                self.modals.pop();
            }
            Modal::Policy(_) => self.policy_key(k),
            Modal::Text { lines, scroll, .. } => {
                let max = lines.len().saturating_sub(5);
                match k.code {
                    KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => *scroll = (*scroll + 1).min(max),
                    KeyCode::PageUp => *scroll = scroll.saturating_sub(15),
                    KeyCode::PageDown | KeyCode::Char(' ') => *scroll = (*scroll + 15).min(max),
                    KeyCode::Home => *scroll = 0,
                    KeyCode::End => *scroll = max,
                    _ => {
                        self.modals.pop();
                    }
                }
            }
            Modal::Input { value, kind, .. } => match k.code {
                KeyCode::Esc => {
                    self.modals.pop();
                }
                KeyCode::Backspace => {
                    value.pop();
                }
                KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => value.clear(),
                KeyCode::Char(c) => value.push(c),
                KeyCode::Enter => {
                    let (v, kind) = (value.trim().to_string(), kind.clone());
                    self.modals.pop();
                    match kind {
                        InputKind::Note(key) => match marks::update(&key, |m| m.note = v.clone()) {
                            Ok(m) => {
                                self.marks.insert(key, m);
                                self.say(
                                    if v.is_empty() {
                                        "已删除备注"
                                    } else {
                                        "已保存备注"
                                    },
                                    true,
                                );
                            }
                            Err(e) => self.say(format!("保存失败：{e}"), false),
                        },
                        InputKind::Rename(key) => {
                            let Some(s) = self.all.iter().find(|s| s.key() == key).cloned() else {
                                return;
                            };
                            if s.client.read_only() {
                                return self.say(READ_ONLY, false);
                            }
                            match ops::rename(&s, &v) {
                                Ok(()) => {
                                    self.say(format!("已改名：{v}"), true);
                                    self.rescan();
                                }
                                Err(e) => self.say(format!("改名失败：{e}"), false),
                            }
                        }
                    }
                }
                _ => {}
            },
            Modal::Search {
                query,
                ran,
                hits,
                sel,
                busy,
            } => match k.code {
                KeyCode::Esc => {
                    self.modals.pop();
                }
                KeyCode::Up => *sel = sel.saturating_sub(1),
                KeyCode::Down => *sel = (*sel + 1).min(hits.len().saturating_sub(1)),
                KeyCode::Backspace => {
                    query.pop();
                }
                KeyCode::Char(c) => query.push(c),
                KeyCode::Enter => {
                    if *busy {
                        return;
                    }
                    if query.trim() == ran.trim() && !hits.is_empty() {
                        let h = hits[*sel].clone();
                        let Some(s) = self.all.iter().find(|s| s.key() == h.key).cloned() else {
                            return;
                        };
                        self.modals.clear();
                        self.open_viewer_at(s, true, Some(h.msg));
                        return;
                    }
                    if query.trim().is_empty() {
                        return;
                    }
                    *busy = true;
                    let q = query.trim().to_string();
                    let all = self.all.clone();
                    let root = self.cur_project().map(|p| p.path.clone());
                    let reg = self.reg.clone();
                    let tx = self.tx.clone();
                    self.busy = Some(format!("搜索「{q}」…"));
                    std::thread::spawn(move || {
                        let which: Vec<usize> = (0..all.len())
                            .filter(|&i| {
                                all[i].has_transcript()
                                    && reg
                                        .find(&all[i].meta.cwd)
                                        .is_some_and(|pi| root.as_ref().is_none_or(|r| *r == reg.projects[pi].path))
                            })
                            .collect();
                        let hs = ops::search(&all, &which, &q, 200);
                        let _ = tx.send(Bg::Searched(q, hs));
                    });
                }
                _ => {}
            },
            Modal::Pack(pv) => {
                let page = pv.height.saturating_sub(2).max(1);
                match k.code {
                    KeyCode::Up | KeyCode::Char('k') => pv.scroll = pv.scroll.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => pv.scroll += 1,
                    KeyCode::PageUp => pv.scroll = pv.scroll.saturating_sub(page),
                    KeyCode::PageDown | KeyCode::Char(' ') => pv.scroll += page,
                    KeyCode::Home => pv.scroll = 0,
                    KeyCode::Esc | KeyCode::Char('q') => {
                        self.modals.pop();
                        self.busy = None;
                    }
                    KeyCode::Enter => self.pack_enter(),
                    KeyCode::Char('e') => self.pack_edit(),
                    _ => {}
                }
            }
            Modal::Menu { items, sel, .. }
            | Modal::Info {
                actions: items, sel, ..
            } => {
                let n = items.len();
                match k.code {
                    KeyCode::Up | KeyCode::Char('k') => *sel = if *sel == 0 { n.saturating_sub(1) } else { *sel - 1 },
                    KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => *sel = if n == 0 { 0 } else { (*sel + 1) % n },
                    KeyCode::Home | KeyCode::PageUp => *sel = 0,
                    KeyCode::End | KeyCode::PageDown => *sel = n.saturating_sub(1),
                    KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') | KeyCode::Char('q') => {
                        self.modals.pop();
                    }
                    KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                        if let Some(it) = items.get(*sel) {
                            if it.enabled {
                                let a = it.act.clone();
                                self.act(a);
                            } else {
                                let h = it.hint.clone();
                                self.say(if h.is_empty() { "现在不可用".into() } else { h }, false);
                            }
                        }
                    }
                    KeyCode::Char(c) if c.is_ascii_digit() => {
                        let i = c.to_digit(10).unwrap_or(0) as usize;
                        if i >= 1 && i <= n {
                            *sel = i - 1;
                        }
                    }
                    _ => {}
                }
            }
            Modal::Confirm { sel, act, .. } => match k.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::Up | KeyCode::Down => *sel = 1 - *sel,
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => {
                    self.modals.pop();
                }
                KeyCode::Char('y') => {
                    let a = act.clone();
                    self.act(a);
                }
                KeyCode::Enter => {
                    if *sel == 1 {
                        let a = act.clone();
                        self.act(a);
                    } else {
                        self.modals.pop();
                    }
                }
                _ => {}
            },
        }
    }

    fn key_viewer(&mut self, k: KeyEvent) {
        let Some(v) = self.viewer.as_mut() else { return };
        let page = v.height.saturating_sub(2).max(1);
        let max = v.lines.len().saturating_sub(v.height);
        let cur = v.scroll.min(max);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.viewer = None,
            KeyCode::Up | KeyCode::Char('k') => v.scroll = cur.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => v.scroll = (cur + 1).min(max),
            KeyCode::PageUp | KeyCode::Char('b') => v.scroll = cur.saturating_sub(page),
            KeyCode::PageDown | KeyCode::Char(' ') => v.scroll = (cur + page).min(max),
            KeyCode::Home | KeyCode::Char('g') => v.scroll = 0,
            KeyCode::End | KeyCode::Char('G') => v.scroll = max,
            KeyCode::Left | KeyCode::Char('h') => {
                v.scroll = v.users.iter().rev().find(|&&u| u < cur).copied().unwrap_or(0).min(max);
            }
            KeyCode::Right | KeyCode::Char('l') => {
                v.scroll = v.users.iter().find(|&&u| u > cur).copied().unwrap_or(max).min(max);
            }
            KeyCode::Char('t') | KeyCode::Tab => {
                let tools = !v.tools;
                let key = v.sess.clone();
                if let Some(s) = self.all.iter().find(|s| s.key() == key).cloned() {
                    if let Ok(m) = ops::messages(&s, tools) {
                        let v = self.viewer.as_mut().unwrap();
                        // keep roughly the same place
                        v.anchor = if cur >= max {
                            Some(1.0)
                        } else {
                            Some(cur as f64 / v.lines.len().max(1) as f64)
                        };
                        v.msgs = m;
                        v.tools = tools;
                        v.width = 0;
                    }
                }
            }
            KeyCode::Char('p') => {
                let i = v.current();
                if let Some(m) = v.msgs.get(i).cloned() {
                    if matches!(m.kind.as_str(), "compact_mark") {
                        return;
                    }
                    match pins::toggle(&v.sess, &m.role, m.ts, &m.text) {
                        Ok(on) => {
                            let fp = msg_fp(&m);
                            if on {
                                v.pinned.insert(fp);
                            } else {
                                v.pinned.remove(&fp);
                            }
                            v.anchor = Some(cur as f64 / v.lines.len().max(1) as f64);
                            v.width = 0;
                            self.say(
                                if on {
                                    "已钉住，交接包和压缩钩子都会保留这条"
                                } else {
                                    "已取消钉住"
                                },
                                true,
                            );
                        }
                        Err(e) => self.say(format!("钉住失败：{e}"), false),
                    }
                }
            }
            KeyCode::Char('f') => {
                if v.client.read_only() {
                    return self.say(READ_ONLY, false);
                }
                let i = v.current();
                let turns = v.msgs[..(i + 1).min(v.msgs.len())]
                    .iter()
                    .filter(|m| m.is_user())
                    .count();
                let total = v.msgs.iter().filter(|m| m.is_user()).count();
                if turns == 0 {
                    return self.say("先移到第一条提问之后再分叉", false);
                }
                let key = v.sess.clone();
                let client = v.client;
                let how = if client == Client::OpenCode {
                    "用 OpenCode 自己的 session.fork 分叉".to_string()
                } else if turns >= total {
                    format!("用 {} 自己的分叉命令（全部 {total} 轮）", client.label())
                } else {
                    "复制出一个只到这一轮的新会话（新 ID），原会话不动".to_string()
                };
                self.modals.push(Modal::Confirm {
                    title: "从这里分叉".into(),
                    body: vec![
                        format!("新会话保留前 {turns} 轮提问（共 {total} 轮）以及它们之后的回复，"),
                        "然后在新会话里继续。".into(),
                        String::new(),
                        how,
                    ],
                    yes: "分叉并继续".into(),
                    act: Act::DoFork(key, turns),
                    sel: 1,
                });
            }
            KeyCode::Char('n') => {
                let i = v.current() + 1;
                if let Some(&s) = v.starts.get(i) {
                    v.scroll = s.min(max);
                }
            }
            KeyCode::Char('N') => {
                let i = v.current();
                if i > 0 {
                    v.scroll = v.starts[i - 1].min(max);
                }
            }
            KeyCode::Enter => {
                // A full-text hit can belong to a different client than the selected row.
                let key = v.sess.clone();
                if self.cur_session().is_none_or(|s| s.key() != key) {
                    let Some(row) = self.cur_list().iter().position(|&i| self.all[i].key() == key) else {
                        return self.say("该会话不在当前列表中，请返回列表重新选择", false);
                    };
                    self.sstate.select(Some(row));
                }
                self.focus = Focus::Sessions;
                self.viewer = None;
                self.session_menu();
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ draw

    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        let [head, body, foot] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(5), Constraint::Length(1)]).areas(area);
        self.draw_header(f, head);
        if self.viewer.is_some() {
            self.draw_viewer(f, body);
        } else {
            let left_w = (area.width / 3).clamp(26, 44);
            let [left, right] = Layout::horizontal([Constraint::Length(left_w), Constraint::Min(30)]).areas(body);
            let [plist, act] = Layout::vertical([Constraint::Min(4), Constraint::Length(7)]).areas(left);
            let pv_h = (body.height * 2 / 5).max(6);
            let [slist, prev] = Layout::vertical([Constraint::Min(5), Constraint::Length(pv_h)]).areas(right);
            self.draw_projects(f, plist);
            self.draw_activity(f, act);
            self.draw_sessions(f, slist);
            self.draw_preview(f, prev);
        }
        self.draw_footer(f, foot);
        if let Some(m) = self.modals.last_mut() {
            draw_modal(f, m, area);
        }
        self.draw_toast(f, area);
    }

    fn draw_header(&self, f: &mut Frame, a: Rect) {
        let n_sess: usize = self.lists.iter().map(|l| l.len()).sum();
        let mut l = vec![
            Span::styled(
                " teri ",
                Style::new()
                    .fg(Color::Rgb(24, 24, 37))
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  {} 个项目", self.reg.projects.len()), Style::new().fg(TEXT)),
            Span::raw("    "),
            Span::styled(format!("{n_sess} 个会话"), Style::new().fg(TEXT)),
            Span::raw("    "),
            Span::styled(format!("归档 {}", human_size(self.arch_bytes)), Style::new().fg(TEXT)),
        ];
        if !self.reg.auto_archive {
            l.push(Span::styled("（自动归档已关）", Style::new().fg(MUTED)));
        }
        let (_, _, _, h, mi, s) = local_parts(now_ms());
        let clock = format!("{h:02}:{mi:02}:{s:02} ");
        let mut right = vec![];
        if let Some(b) = &self.busy {
            const SP: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
            right.push(Span::styled(
                format!("{} {b}   ", SP[(self.tick as usize) % 10]),
                Style::new().fg(YELLOW),
            ));
        }
        right.push(Span::styled(clock, Style::new().fg(MUTED)));
        f.render_widget(Paragraph::new(Line::from(l)), a);
        f.render_widget(Paragraph::new(Line::from(right)).alignment(Alignment::Right), a);
    }

    fn draw_projects(&mut self, f: &mut Frame, a: Rect) {
        let focused = self.focus == Focus::Projects && self.viewer.is_none();
        let block = boxed(
            vec![
                Span::styled("¹", Style::new().fg(ACCENT)),
                Span::styled("项目", Style::new().fg(TEXT).bold()),
            ],
            focused,
        );
        if self.reg.projects.is_empty() {
            let t = vec![
                Line::default(),
                Line::styled("还没有项目", Style::new().fg(TEXT).bold()),
                Line::default(),
                Line::styled("在项目目录里运行", Style::new().fg(MUTED)),
                Line::styled("teri", Style::new().fg(ACCENT).bold()),
                Line::styled("就会加入这里", Style::new().fg(MUTED)),
            ];
            f.render_widget(Paragraph::new(t).alignment(Alignment::Center).block(block), a);
            return;
        }
        let inner_w = a.width.saturating_sub(4) as usize;
        let items: Vec<ListItem> = self
            .reg
            .projects
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let list = self.lists.get(i);
                let n = list.map(|l| l.len()).unwrap_or(0);
                let pending = list.is_some_and(|l| l.iter().any(|&j| needs_archive(&self.all[j])));
                let cnt = if self.scanned { format!("{n}") } else { "…".into() };
                let name = fit(&p.name, inner_w.saturating_sub(cnt.len() + 3));
                let pad = inner_w.saturating_sub(str_width(&name) + cnt.len() + 1);
                let mut l1 = vec![
                    Span::styled(name, Style::new().fg(TEXT).bold()),
                    Span::raw(" ".repeat(pad)),
                ];
                l1.push(Span::styled(cnt, Style::new().fg(ACCENT)));
                let dot = if pending {
                    Span::styled("◐", Style::new().fg(YELLOW))
                } else if list.is_some_and(|l| !l.is_empty() && l.iter().all(|&j| self.all[j].client.read_only())) {
                    Span::styled("–", Style::new().fg(MUTED))
                } else {
                    Span::styled("●", Style::new().fg(GREEN))
                };
                let l2 = vec![
                    dot,
                    Span::raw(" "),
                    Span::styled(fit(&tilde(&p.path), inner_w.saturating_sub(2)), Style::new().fg(MUTED)),
                ];
                ListItem::new(vec![Line::from(l1), Line::from(l2)])
            })
            .collect();
        let list = List::new(items)
            .block(block)
            .highlight_style(Style::new().bg(if focused { BG_SEL } else { Color::Rgb(38, 40, 56) }))
            .highlight_symbol(if focused { "▌" } else { " " });
        f.render_stateful_widget(list, a, &mut self.pstate);
    }

    fn draw_activity(&self, f: &mut Frame, a: Rect) {
        let days = a.width.saturating_sub(2) as i64;
        let today = local_day(now_ms());
        let mut data = vec![0u64; days.max(1) as usize];
        if let Some(pi) = self.pstate.selected() {
            for &i in self.lists.get(pi).map(|v| v.as_slice()).unwrap_or(&[]) {
                for &(d, n) in &self.all[i].meta.days {
                    let k = today - d;
                    if k >= 0 && k < days {
                        data[(days - 1 - k) as usize] += n as u64;
                    }
                }
            }
        }
        let total: u64 = data.iter().sum();
        let block = boxed(
            vec![
                Span::styled("²", Style::new().fg(ACCENT)),
                Span::styled("活动", Style::new().fg(TEXT).bold()),
                Span::styled(format!(" 近 {days} 天  {total} 条"), Style::new().fg(MUTED)),
            ],
            false,
        );
        let sp = Sparkline::default()
            .block(block)
            .data(&data)
            .style(Style::new().fg(GREEN));
        f.render_widget(sp, a);
    }

    fn draw_sessions(&mut self, f: &mut Frame, a: Rect) {
        let focused = self.focus == Focus::Sessions && self.viewer.is_none();
        let pname = self.cur_project().map(|p| p.name.clone()).unwrap_or_default();
        let list = self.cur_list();
        let mut title = vec![
            Span::styled("³", Style::new().fg(ACCENT)),
            Span::styled("会话", Style::new().fg(TEXT).bold()),
            Span::styled(format!(" {pname}  {}", list.len()), Style::new().fg(MUTED)),
        ];
        if self.filtering || !self.filter.is_empty() {
            title.push(Span::styled("  / ", Style::new().fg(YELLOW)));
            title.push(Span::styled(self.filter.clone(), Style::new().fg(TEXT).bold()));
            if self.filtering {
                title.push(Span::styled("▏", Style::new().fg(YELLOW)));
            }
        }
        let block = boxed(title, focused);
        if list.is_empty() {
            let msg = if !self.scanned {
                "正在扫描…"
            } else if !self.filter.is_empty() {
                "没有匹配的会话"
            } else if self.reg.projects.is_empty() {
                ""
            } else {
                "这个项目下还没有会话"
            };
            f.render_widget(
                Paragraph::new(vec![Line::default(), Line::styled(msg, Style::new().fg(MUTED))])
                    .alignment(Alignment::Center)
                    .block(block),
                a,
            );
            return;
        }
        let now = now_ms();
        let sel = self.sstate.selected();
        let sel_bg = if focused { BG_SEL } else { Color::Rgb(38, 40, 56) };
        let n = list.len();
        let vis = a.height.saturating_sub(3) as usize;
        let start = window_start(n, vis, sel.unwrap_or(0), self.sstate.offset());
        // Preserve title and disk usage even on narrow terminals.
        let columns = [
            ("", Constraint::Length(4), true),
            ("标题", Constraint::Min(6), true),
            ("消息", Constraint::Length(5), a.width >= 36),
            ("上下文", Constraint::Length(13), a.width >= 50),
            ("更新", Constraint::Length(12), a.width >= 63),
            (
                if self.by_size { "占用 ↓" } else { "占用" },
                Constraint::Length(10),
                true,
            ),
            ("", Constraint::Length(1), true),
        ];
        let rows: Vec<Row> = list[start..]
            .iter()
            .take(vis)
            .enumerate()
            .map(|(ri, &i)| {
                let s = &self.all[i];
                let dim = s.arch == Arch::Only;
                let ts = Style::new().fg(if dim { MUTED } else { TEXT });
                let cells = [
                    Cell::from(Line::from(if self.marked.contains(&s.key()) {
                        vec![Span::styled("✓", Style::new().fg(GREEN).bold()), badge(s.client)]
                    } else {
                        vec![badge(s.client)]
                    })),
                    Cell::from({
                        let mut sp = vec![];
                        if self.marks.get(&s.key()).is_some_and(|m| m.star) {
                            sp.push(Span::styled("★ ", Style::new().fg(YELLOW)));
                        }
                        sp.push(Span::styled(s.title(), ts));
                        if let Some(n) = self.children.get(&s.key()).map(|v| v.len()) {
                            sp.push(Span::styled(format!("  ⑂{n}"), Style::new().fg(MUTED)));
                        }
                        Line::from(sp)
                    }),
                    Cell::from(
                        Line::from(Span::styled(
                            if s.has_transcript() {
                                s.meta.msgs.to_string()
                            } else {
                                "–".into()
                            },
                            Style::new().fg(ACCENT),
                        ))
                        .alignment(Alignment::Right),
                    ),
                    {
                        let (g, c) = gauge(s, 5);
                        let mut sp = vec![Span::styled(g, Style::new().fg(c))];
                        if s.meta.compactions > 0 {
                            sp.push(Span::styled(
                                format!(" ⟳{}", s.meta.compactions.min(9)),
                                Style::new().fg(MAGENTA),
                            ));
                        } else {
                            sp.push(Span::raw("   "));
                        }
                        Cell::from(Line::from(sp))
                    },
                    Cell::from(Span::styled(ago(s.meta.last_ts, now), Style::new().fg(MUTED))),
                    Cell::from(
                        Line::from(Span::styled(
                            s.storage_label(),
                            Style::new().fg(if self.by_size { ACCENT } else { TEXT }),
                        ))
                        .alignment(Alignment::Right),
                    ),
                    Cell::from(if s.client.read_only() {
                        Span::styled("–", Style::new().fg(MUTED))
                    } else {
                        arch_glyph(s.arch)
                    }),
                ];
                Row::new(
                    cells
                        .into_iter()
                        .zip(columns)
                        .filter_map(|(cell, (_, _, show))| show.then_some(cell)),
                )
                // Patch only the row background so each client badge keeps its own colour.
                .style(if sel == Some(start + ri) {
                    Style::new().bg(sel_bg)
                } else {
                    Style::new()
                })
            })
            .collect();
        let visible = columns.into_iter().filter(|(_, _, show)| *show);
        let header = Row::new(visible.clone().map(|(label, _, _)| label))
            .style(Style::new().fg(MUTED).add_modifier(Modifier::UNDERLINED));
        let t = Table::new(rows, visible.map(|(_, width, _)| width))
            .header(header)
            .block(block)
            .column_spacing(1)
            .highlight_symbol(if focused { "▌" } else { " " });
        // The table only sees the viewport. Keyboard navigation uses absolute indices.
        *self.sstate.offset_mut() = start;
        let mut viewport = TableState::default().with_selected(sel.map(|i| i.saturating_sub(start)));
        f.render_stateful_widget(t, a, &mut viewport);
        if n > vis {
            let mut sb = ScrollbarState::new(n.saturating_sub(vis)).position(self.sstate.offset());
            f.render_stateful_widget(
                Scrollbar::new(ScrollbarOrientation::VerticalRight)
                    .begin_symbol(None)
                    .end_symbol(None)
                    .thumb_style(Style::new().fg(ACCENT))
                    .track_style(Style::new().fg(BORDER)),
                a.inner(Margin {
                    vertical: 1,
                    horizontal: 0,
                }),
                &mut sb,
            );
        }
    }

    fn draw_preview(&mut self, f: &mut Frame, a: Rect) {
        let Some(&index) = self.cur_list().get(self.sstate.selected().unwrap_or(0)) else {
            self.preview.deselect();
            f.render_widget(
                boxed(
                    vec![
                        Span::styled("⁴", Style::new().fg(ACCENT)),
                        Span::styled("预览", Style::new().fg(TEXT).bold()),
                    ],
                    false,
                ),
                a,
            );
            return;
        };
        let s = &self.all[index];
        let mut t = vec![
            Span::styled("⁴", Style::new().fg(ACCENT)),
            Span::styled(s.client.label(), Style::new().fg(client_color(s.client)).bold()),
            Span::styled(format!(" {} ", s.short_id()), Style::new().fg(TEXT)),
        ];
        if s.client.read_only() {
            t.push(Span::styled("只读", Style::new().fg(MUTED)));
        }
        if let Some(m) = &s.meta.model {
            t.push(Span::styled(format!("  {m}"), Style::new().fg(MUTED)));
        }
        if let Some(b) = &s.meta.branch {
            t.push(Span::styled(format!("  ⎇ {b}"), Style::new().fg(MUTED)));
        }
        if s.has_transcript() {
            t.push(Span::styled(
                format!("  {} 次工具", s.meta.tools),
                Style::new().fg(MUTED),
            ));
        }
        if s.meta.ctx > 0 {
            let w = context::window_for(s.client, s.meta.window, s.meta.max_ctx);
            let (_, c) = gauge(s, 1);
            t.push(Span::styled(
                format!("  上下文 {}/{}", human_tokens(s.meta.ctx), human_tokens(w)),
                Style::new().fg(c),
            ));
        }
        if s.meta.compactions > 0 {
            t.push(Span::styled(
                format!("  压缩 {} 次", s.meta.compactions),
                Style::new().fg(MAGENTA),
            ));
        }
        if !s.client.read_only() {
            t.push(arch_glyph(s.arch));
            t.push(Span::styled(format!(" {}", arch_text(s.arch)), Style::new().fg(MUTED)));
        }
        let mut sizes = s.storage_breakdown();
        if str_width(&sizes) + 4 > a.width as usize {
            // The total is already in the table above.
            sizes = s.storage_parts();
        }
        let block = boxed(t, false).title_bottom(Line::styled(format!(" {sizes} "), Style::new().fg(ACCENT)));
        let inner = block.inner(a);
        f.render_widget(block, a);
        let note = self
            .marks
            .get(&s.key())
            .map(|m| m.note.clone())
            .filter(|n| !n.is_empty());
        let inner = if let Some(n) = note {
            let [top, rest] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(inner);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" ✎ ", Style::new().fg(YELLOW)),
                    Span::styled(fit(&n, top.width.saturating_sub(4) as usize), Style::new().fg(YELLOW)),
                ])),
                top,
            );
            rest
        } else {
            inner
        };
        if !s.has_transcript() {
            self.preview.deselect();
            f.render_widget(
                Paragraph::new(Line::styled(NO_TRANSCRIPT, Style::new().fg(MUTED))),
                inner,
            );
            return;
        }
        let Some(lines) = self.preview.get(index, s, inner.width) else {
            f.render_widget(
                Paragraph::new(Line::styled("  读取预览…", Style::new().fg(MUTED))),
                inner,
            );
            return;
        };
        let h = inner.height as usize;
        let start = lines.len().saturating_sub(h + 1);
        let mut shown: Vec<Line> = lines[start..].to_vec();
        if shown.last().is_some_and(|l| l.spans.is_empty()) {
            shown.pop();
        }
        f.render_widget(Paragraph::new(shown), inner);
    }

    fn draw_viewer(&mut self, f: &mut Frame, a: Rect) {
        let Some(v) = self.viewer.as_mut() else { return };
        let block = boxed(
            vec![
                Span::styled(v.client.label(), Style::new().fg(client_color(v.client)).bold()),
                Span::styled(format!(" {} ", fit(&v.title, 60)), Style::new().fg(TEXT)),
                Span::styled(if v.tools { " 含工具 " } else { " 只看对话 " }, Style::new().fg(MUTED)),
            ],
            true,
        );
        let inner = block.inner(a).inner(Margin {
            vertical: 0,
            horizontal: 1,
        });
        f.render_widget(block, a);
        let w = inner.width as usize;
        if v.width != w {
            let (l, u, st) = msg_lines(v.client, &v.msgs, w, usize::MAX, &v.pinned);
            v.lines = l;
            v.users = u;
            v.starts = st;
            v.width = w;
        }
        v.height = inner.height as usize;
        let max = v.lines.len().saturating_sub(v.height);
        if let Some(i) = v.jump.take() {
            v.scroll = v.starts.get(i).copied().unwrap_or(0);
        } else if let Some(frac) = v.anchor.take() {
            v.scroll = if frac >= 1.0 {
                max
            } else {
                (frac * v.lines.len() as f64) as usize
            };
        }
        v.scroll = v.scroll.min(max);
        let cur = v.current();
        let mark = v.starts.get(cur).copied();
        let shown: Vec<Line> = v
            .lines
            .iter()
            .enumerate()
            .skip(v.scroll)
            .take(v.height)
            .map(|(i, l)| {
                if Some(i) == mark {
                    // the message `p` acts on
                    let mut l = l.clone();
                    l.spans.insert(0, Span::styled("▸ ", Style::new().fg(ACCENT)));
                    l
                } else {
                    l.clone()
                }
            })
            .collect();
        f.render_widget(Paragraph::new(shown), inner);
        if v.lines.len() > v.height {
            let mut sb = ScrollbarState::new(max).position(v.scroll);
            f.render_stateful_widget(
                Scrollbar::new(ScrollbarOrientation::VerticalRight)
                    .begin_symbol(None)
                    .end_symbol(None)
                    .thumb_style(Style::new().fg(ACCENT))
                    .track_style(Style::new().fg(BORDER)),
                a.inner(Margin {
                    vertical: 1,
                    horizontal: 0,
                }),
                &mut sb,
            );
        }
        let pct = (v.scroll * 100).checked_div(max).unwrap_or(100);
        let turn = v.users.iter().filter(|&&u| u <= v.scroll + 1).count();
        let pos = format!(" 第 {turn}/{} 轮  {pct}% ", v.users.len());
        let pw = str_width(&pos) as u16;
        if a.width > pw + 4 {
            f.render_widget(
                Paragraph::new(Span::styled(pos, Style::new().fg(MUTED))),
                Rect {
                    x: a.x + a.width - pw - 2,
                    y: a.y + a.height - 1,
                    width: pw,
                    height: 1,
                },
            );
        }
    }

    fn draw_footer(&self, f: &mut Frame, a: Rect) {
        let keys: Vec<(&str, &str)> = if let Some(m) = self.modals.last() {
            match m {
                Modal::Confirm { .. } => vec![("←→", "选择"), ("⏎", "确定"), ("Esc", "取消")],
                Modal::Input { .. } => vec![("⏎", "保存"), ("Esc", "取消")],
                Modal::Search { .. } => vec![("⏎", "搜索 / 打开"), ("↑↓", "选择"), ("Esc", "关闭")],
                Modal::Pack(pv) => vec![
                    ("↑↓", "滚动"),
                    ("e", "编辑"),
                    ("⏎", if pv.target.is_some() { "交接" } else { "保存" }),
                    ("Esc", "取消"),
                ],
                Modal::Policy(_) => vec![("↑↓", "选择"), ("←→", "修改"), ("⏎", "保存"), ("Esc", "放弃")],
                Modal::Text { .. } => vec![("↑↓", "滚动"), ("PgUp/PgDn", "翻页"), ("Esc", "关闭")],
                _ => vec![("↑↓", "选择"), ("⏎/→", "确定"), ("Esc/←", "返回")],
            }
        } else if let Some(v) = &self.viewer {
            let mut keys = vec![
                ("↑↓", "滚动"),
                ("←→", "上/下一轮提问"),
                ("PgUp/PgDn", "翻页"),
                ("t", "工具调用"),
                ("p", "钉住"),
            ];
            if !v.client.read_only() {
                keys.push(("f", "从这里分叉"));
            }
            keys.extend([("n/N", "下/上一条"), ("⏎", "操作"), ("Esc", "返回")]);
            keys
        } else if self.filtering {
            vec![("输入", "过滤"), ("⏎", "完成"), ("Esc", "清除")]
        } else {
            match self.focus {
                Focus::Projects => vec![
                    ("↑↓", "选择"),
                    ("→", "会话"),
                    ("⏎", "项目操作"),
                    ("/", "搜索"),
                    ("?", "帮助"),
                    ("Esc", "退出"),
                ],
                Focus::Sessions => vec![
                    ("↑↓", "选择"),
                    match self.cur_session() {
                        Some(s) if !s.has_transcript() && s.can_resume() => ("c", "继续"),
                        Some(s) if !s.has_transcript() => ("s", "星标"),
                        _ => ("→", "全文"),
                    },
                    ("⏎", "操作"),
                    ("←", "项目"),
                    ("b", if self.by_size { "按时间" } else { "按占用" }),
                    ("/", "搜索"),
                    ("?", "帮助"),
                    ("Esc", "返回"),
                ],
            }
        };
        let mut sp = vec![Span::raw(" ")];
        for (k, d) in keys {
            sp.push(Span::styled(
                format!(" {k} "),
                Style::new().fg(Color::Rgb(24, 24, 37)).bg(MUTED),
            ));
            sp.push(Span::styled(format!(" {d}  "), Style::new().fg(MUTED)));
        }
        f.render_widget(Paragraph::new(Line::from(sp)), a);
    }

    fn draw_toast(&mut self, f: &mut Frame, area: Rect) {
        let Some(t) = &self.toast else { return };
        if t.at.elapsed() > Duration::from_secs(if t.ok { 4 } else { 8 }) {
            self.toast = None;
            return;
        }
        let maxw = area.width.saturating_sub(6).min(90) as usize;
        let lines = wrap(&t.text, maxw.saturating_sub(4));
        let w = lines.iter().map(|l| str_width(l)).max().unwrap_or(0) as u16 + 4;
        let h = lines.len() as u16 + 2;
        let r = Rect {
            x: area.x + area.width.saturating_sub(w + 2),
            y: area.y + area.height.saturating_sub(h + 1),
            width: w.min(area.width),
            height: h.min(area.height),
        };
        let c = if t.ok { GREEN } else { RED };
        f.render_widget(Clear, r);
        f.render_widget(
            Paragraph::new(
                lines
                    .into_iter()
                    .map(|l| Line::styled(l, Style::new().fg(TEXT)))
                    .collect::<Vec<_>>(),
            )
            .block(
                Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(c))
                    .padding(ratatui::widgets::Padding::horizontal(1)),
            ),
            r,
        );
    }
}

fn tri(v: Option<bool>) -> String {
    match v {
        None => "默认".into(),
        Some(true) => "开".into(),
        Some(false) => "关".into(),
    }
}

fn pct_label(v: Option<u8>) -> String {
    v.map(|p| format!("{p}%")).unwrap_or_else(|| "默认".into())
}

fn cycle<T: Clone + PartialEq>(opts: &[T], cur: &T, dir: i32) -> T {
    let n = opts.len() as i32;
    let i = opts.iter().position(|o| o == cur).map(|i| i as i32).unwrap_or(0);
    opts[((i + dir).rem_euclid(n)) as usize].clone()
}

const PCTS: [Option<u8>; 6] = [None, Some(50), Some(60), Some(70), Some(80), Some(90)];

fn policy_cycle(pv: &mut PolicyView, dir: i32) {
    let p = &mut pv.new;
    match pv.sel {
        0 => {
            if pv.scopes.len() > 1 {
                pv.scope = (pv.scope + 1) % pv.scopes.len();
                match policy::read(&pv.scopes[pv.scope]) {
                    Ok(x) => {
                        pv.old = x.clone();
                        pv.new = x;
                        pv.err = None;
                    }
                    Err(e) => {
                        pv.old = Policy::default();
                        pv.new = Policy::default();
                        pv.err = Some(e);
                    }
                }
            }
        }
        1 => p.claude_auto = cycle(&[None, Some(true), Some(false)], &p.claude_auto, dir),
        2 => p.claude_pct = cycle(&PCTS, &p.claude_pct, dir),
        3 => p.claude_hooks = !p.claude_hooks,
        4 => p.claude_status = !p.claude_status,
        5 => {
            let mut opts = vec![None, Some(30), Some(90), Some(180), Some(365), Some(3650)];
            if !opts.contains(&p.claude_keep_days) {
                opts.push(p.claude_keep_days);
            }
            p.claude_keep_days = cycle(&opts, &p.claude_keep_days, dir);
        }
        6 => {
            let w = pv.codex_window;
            let mut opts: Vec<Option<u64>> = vec![None];
            opts.extend([50u64, 60, 70, 80, 90].iter().map(|x| Some(w * x / 100)));
            if !opts.contains(&p.codex_limit) {
                opts.push(p.codex_limit);
            }
            p.codex_limit = cycle(&opts, &p.codex_limit, dir);
        }
        7 => p.codex_prompt = !p.codex_prompt,
        8 => p.codex_hooks = !p.codex_hooks,
        9 => p.opencode_auto = cycle(&[None, Some(true), Some(false)], &p.opencode_auto, dir),
        10 => {
            let mut opts = PCTS.to_vec();
            if !opts.contains(&p.opencode_pct) {
                opts.push(p.opencode_pct);
            }
            p.opencode_pct = cycle(&opts, &p.opencode_pct, dir);
        }
        11 => p.opencode_plugin = !p.opencode_plugin,
        _ => {}
    }
}

/// (label, value, hint, changed)
fn policy_rows(pv: &PolicyView) -> Vec<(String, String, String, bool)> {
    let (o, n) = (&pv.old, &pv.new);
    let codex = |v: Option<u64>| match v {
        None => "默认".to_string(),
        Some(t) => format!("{}（窗口的 {}%）", human_tokens(t), t * 100 / pv.codex_window.max(1)),
    };
    let on = |b: bool, yes: &str, no: &str| if b { yes.to_string() } else { no.to_string() };
    vec![
        (
            "范围".into(),
            pv.scopes[pv.scope].label(),
            match &pv.scopes[pv.scope] {
                Scope::Project(p) => tilde(p),
                Scope::Global => "所有项目".into(),
            },
            false,
        ),
        (
            "Claude 自动压缩".into(),
            tri(n.claude_auto),
            "autoCompactEnabled".into(),
            o.claude_auto != n.claude_auto,
        ),
        (
            "Claude 触发点".into(),
            pct_label(n.claude_pct),
            "自动压缩窗口的百分比".into(),
            o.claude_pct != n.claude_pct,
        ),
        (
            "Claude 压缩钩子".into(),
            on(n.claude_hooks, "已安装", "未安装"),
            "快照 + 统一提示词 + 压缩后补回钉住内容".into(),
            o.claude_hooks != n.claude_hooks,
        ),
        (
            "Claude 状态栏".into(),
            if n.claude_status {
                "teri".into()
            } else if n.claude_status_other {
                "其他".into()
            } else {
                "不使用".into()
            },
            if n.claude_status_other && n.claude_status {
                "会替换现有的 statusLine（有备份）".into()
            } else {
                "水位、压缩次数、快满时提醒".into()
            },
            o.claude_status != n.claude_status,
        ),
        (
            "Claude 会话保留".into(),
            match n.claude_keep_days {
                None => "默认".into(),
                Some(d) => format!("{d} 天"),
            },
            "cleanupPeriodDays；默认 30 天后 Claude 自己删掉".into(),
            o.claude_keep_days != n.claude_keep_days,
        ),
        (
            "Codex 触发阈值".into(),
            codex(n.codex_limit),
            format!("窗口 {}", human_tokens(pv.codex_window)),
            o.codex_limit != n.codex_limit,
        ),
        (
            "Codex 统一提示词".into(),
            on(n.codex_prompt, "使用", "不使用"),
            "experimental_compact_prompt_file".into(),
            o.codex_prompt != n.codex_prompt,
        ),
        (
            "Codex 压缩钩子".into(),
            on(n.codex_hooks, "已安装", "未安装"),
            "快照 + 压缩后补回；需在 Codex 里 /hooks 信任".into(),
            o.codex_hooks != n.codex_hooks,
        ),
        (
            "OpenCode 自动压缩".into(),
            tri(n.opencode_auto),
            "compaction.auto".into(),
            o.opencode_auto != n.opencode_auto,
        ),
        (
            "OpenCode 触发点".into(),
            pct_label(n.opencode_pct),
            "写成 compaction.buffer".into(),
            o.opencode_pct != n.opencode_pct,
        ),
        (
            "OpenCode 压缩插件".into(),
            on(n.opencode_plugin, "已安装", "未安装"),
            "原生 compaction 钩子：快照 + 统一提示词 + 钉住内容".into(),
            o.opencode_plugin != n.opencode_plugin,
        ),
        (
            "编辑统一压缩提示词".into(),
            "⏎".into(),
            tilde(&pack::prompt_path().display().to_string()),
            false,
        ),
    ]
}

fn draw_pack(f: &mut Frame, pv: &mut PackView, area: Rect) {
    let r = big_rect(area);
    f.render_widget(Clear, r);
    let title = match pv.target {
        Some(to) if to == pv.from => format!("在 {} 新会话里继续  {}", to.label(), fit(&pv.title, 36)),
        Some(to) => format!("转到 {} 继续  {}", to.label(), fit(&pv.title, 36)),
        None => format!("交接包预览  {}", fit(&pv.title, 40)),
    };
    let b = modal_block(&title);
    let inner = b.inner(r).inner(Margin {
        vertical: 0,
        horizontal: 1,
    });
    f.render_widget(b, r);
    let [stats, sep, body] =
        Layout::vertical([Constraint::Length(2), Constraint::Length(1), Constraint::Min(3)]).areas(inner);
    if let Some(Ok(p)) = &pv.pack {
        let mut l = vec![Span::styled(
            format!(
                "当前上下文约 {} → 交接包约 {} token",
                human_tokens(p.source_tokens),
                human_tokens(p.tokens)
            ),
            Style::new().fg(GREEN),
        )];
        if p.native_summary && pv.edited.is_none() {
            l.push(Span::styled("  含原生摘要", Style::new().fg(MAGENTA)));
        }
        if p.redactions > 0 {
            l.push(Span::styled(
                format!("  已遮盖 {} 处密钥", p.redactions),
                Style::new().fg(YELLOW),
            ));
        }
        let info = if pv.edit_error.is_some() {
            "请修正编辑文件后再继续".to_string()
        } else if pv.edited.is_some() {
            "已编辑，请核对下方内容".to_string()
        } else {
            p.coverage()
        };
        let st = vec![Line::from(l), Line::styled(info, Style::new().fg(MUTED))];
        f.render_widget(Paragraph::new(st), stats);
    }
    f.render_widget(
        Paragraph::new(Line::styled("─".repeat(sep.width as usize), Style::new().fg(BORDER))),
        sep,
    );
    pv.height = body.height as usize;
    let w = body.width as usize;
    if !matches!(&pv.wrapped, Some((width, _)) if *width == w) {
        let lines = match (&pv.pack, &pv.edit_error) {
            (_, Some(e)) => vec![format!("编辑失败：{e}"), "请按 e 重新编辑，或按 Esc 退出".into()],
            (None, _) => vec!["生成交接包…".into()],
            (Some(Err(e)), _) => vec![format!("生成交接包失败：{e}")],
            (Some(Ok(p)), _) => wrap(&p.text, w.saturating_sub(1)),
        };
        pv.wrapped = Some((w, lines));
    }
    let text = &pv.wrapped.as_ref().unwrap().1;
    let max = text.len().saturating_sub(pv.height);
    pv.scroll = pv.scroll.min(max);
    let out: Vec<Line> = text
        .iter()
        .skip(pv.scroll)
        .take(pv.height)
        .map(|l| {
            let st = if l.starts_with('#') {
                Style::new().fg(ACCENT).bold()
            } else if l.starts_with('>') {
                Style::new().fg(MUTED)
            } else {
                Style::new().fg(TEXT)
            };
            Line::styled(l.as_str(), st)
        })
        .collect();
    f.render_widget(Paragraph::new(out), body);
}

fn draw_policy(f: &mut Frame, pv: &PolicyView, area: Rect) {
    let rows = policy_rows(pv);
    let lw = rows.iter().map(|r| str_width(&r.0)).max().unwrap_or(10) + 2;
    let vw = rows.iter().map(|r| str_width(&r.1)).max().unwrap_or(6) + 7;
    let hw = rows.iter().map(|r| str_width(&r.2)).max().unwrap_or(10);
    let w = (lw + vw + hw + 8) as u16;
    let h = rows.len() as u16 + 8;
    let r = centered(area, w.max(60), h);
    f.render_widget(Clear, r);
    let dirty = pv.old != pv.new;
    let b = modal_block(if dirty {
        "压缩策略（有未保存的改动）"
    } else {
        "压缩策略"
    });
    let inner = b.inner(r);
    f.render_widget(b, r);
    let mut out = vec![];
    for (i, (label, val, hint, changed)) in rows.iter().enumerate() {
        let on = i == pv.sel;
        let bg = if on { BG_SEL } else { Color::Reset };
        let v = if i == POLICY_ROWS - 1 {
            format!("  {val}  ")
        } else {
            format!("‹ {val} ›")
        };
        let pad_l = lw.saturating_sub(str_width(label));
        let pad_v = vw.saturating_sub(str_width(&v) + 2);
        out.push(Line::from(vec![
            Span::styled(if on { "▌" } else { " " }, Style::new().fg(ACCENT).bg(bg)),
            Span::styled(
                format!(" {label}{}", " ".repeat(pad_l)),
                Style::new().fg(if on { Color::White } else { TEXT }).bg(bg),
            ),
            Span::styled(
                v,
                Style::new()
                    .fg(if *changed { YELLOW } else { ACCENT })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{}{}", if *changed { " *" } else { "  " }, " ".repeat(pad_v)),
                Style::new().fg(YELLOW).bg(bg),
            ),
            Span::styled(hint.clone(), Style::new().fg(MUTED).bg(bg)),
        ]));
        if i == 0 || i == 5 || i == 8 || i == 11 {
            out.push(Line::default());
        }
    }
    if let Some(e) = &pv.err {
        out.push(Line::styled(format!(" {e}"), Style::new().fg(RED)));
    } else {
        out.push(Line::styled(
            " ←→ 修改  ⏎ 保存（写入前备份原文件）  Esc 放弃",
            Style::new().fg(MUTED),
        ));
    }
    f.render_widget(Paragraph::new(out), inner);
}

fn open_file_cmd(path: &str, edit: bool) -> Command {
    let var = if edit {
        std::env::var("VISUAL").or_else(|_| std::env::var("EDITOR"))
    } else {
        std::env::var("PAGER")
    };
    #[cfg(windows)]
    {
        match var.ok().filter(|s| !s.trim().is_empty()) {
            Some(prog) if prog.contains(' ') => {
                let mut c = Command::new("cmd");
                c.arg("/C").arg(format!("{prog} \"{path}\""));
                c
            }
            Some(prog) => {
                let mut c = Command::new(prog);
                c.arg(path);
                c
            }
            None => {
                let mut c = Command::new("notepad");
                c.arg(path);
                c
            }
        }
    }
    #[cfg(not(windows))]
    {
        if edit {
            let ed = var.unwrap_or_else(|_| "vi".into());
            let mut c = Command::new("sh");
            c.arg("-c").arg(format!("{ed} \"$1\"")).arg("sh").arg(path);
            c
        } else {
            let viewer = var.unwrap_or_else(|_| "less".into());
            let mut c = Command::new(viewer);
            c.arg(path);
            c
        }
    }
}

fn tilde(p: &str) -> String {
    let h = home().to_string_lossy().into_owned();
    if h != "/" {
        if let Some(rest) = rel_within(p, &h) {
            return format!("~{rest}");
        }
    }
    clean_path_str(p)
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn modal_block(title: &str) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(ACCENT))
        .title(Line::from(vec![
            Span::raw("┤"),
            Span::styled(format!(" {title} "), Style::new().fg(TEXT).bold()),
            Span::raw("├"),
        ]))
        .style(Style::new().bg(Color::Rgb(30, 30, 46)))
}

fn menu_lines(items: &[Item], sel: usize, w: usize) -> Vec<Line<'static>> {
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let on = i == sel;
            let fg = if !it.enabled {
                MUTED
            } else if on {
                Color::White
            } else {
                TEXT
            };
            let label = format!(" {} {}", it.icon, it.label);
            let pad = w.saturating_sub(str_width(&label) + str_width(&it.hint) + 2);
            let mut st = Style::new().fg(fg);
            if on {
                st = st.bg(BG_SEL).add_modifier(Modifier::BOLD);
            }
            Line::from(vec![
                Span::styled(
                    if on { "▌" } else { " " },
                    Style::new().fg(ACCENT).bg(if on { BG_SEL } else { Color::Reset }),
                ),
                Span::styled(label, st),
                Span::styled(" ".repeat(pad), st),
                Span::styled(
                    format!("{} ", it.hint),
                    if on {
                        Style::new().fg(MUTED).bg(BG_SEL)
                    } else {
                        Style::new().fg(MUTED)
                    },
                ),
            ])
        })
        .collect()
}

fn big_rect(area: Rect) -> Rect {
    let w = (area.width as u32 * 9 / 10).clamp(40, 130) as u16;
    let h = area.height.saturating_sub(4).max(10);
    centered(area, w, h)
}

fn report_line(l: &str) -> Line<'static> {
    if l.is_empty() {
        return Line::default();
    }
    if !l.starts_with(' ') {
        return Line::styled(format!(" {l}"), Style::new().fg(ACCENT).bold());
    }
    // colour the bar part of "  ████░░  42%  …"
    let t = l.trim_start();
    if t.starts_with('█') || t.starts_with('░') {
        let end = t.find(|c| c != '█' && c != '░').unwrap_or(t.len());
        let (b, rest) = t.split_at(end);
        let full = b.chars().take_while(|c| *c == '█').collect::<String>();
        let empty = &b[full.len()..];
        return Line::from(vec![
            Span::raw("   "),
            Span::styled(full, Style::new().fg(GREEN)),
            Span::styled(empty.to_string(), Style::new().fg(BORDER)),
            Span::styled(rest.to_string(), Style::new().fg(TEXT)),
        ]);
    }
    Line::styled(format!(" {l}"), Style::new().fg(TEXT))
}

fn draw_modal(f: &mut Frame, m: &mut Modal, area: Rect) {
    match m {
        Modal::Text {
            title, lines, scroll, ..
        } => {
            let r = big_rect(area);
            f.render_widget(Clear, r);
            let b = modal_block(title);
            let inner = b.inner(r).inner(Margin {
                vertical: 0,
                horizontal: 1,
            });
            f.render_widget(b, r);
            let out: Vec<Line> = lines
                .iter()
                .skip(*scroll)
                .take(inner.height as usize)
                .map(|l| report_line(l))
                .collect();
            f.render_widget(Paragraph::new(out), inner);
        }
        Modal::Pack(pv) => draw_pack(f, pv, area),
        Modal::Policy(pv) => draw_policy(f, pv, area),
        Modal::Input { title, hint, value, .. } => {
            let w = (str_width(hint).max(str_width(value) + 4).max(50) + 6) as u16;
            let r = centered(area, w, 6);
            f.render_widget(Clear, r);
            let b = modal_block(title);
            let inner = b.inner(r);
            f.render_widget(b, r);
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(vec![
                        Span::styled(" › ", Style::new().fg(ACCENT)),
                        Span::styled(value.clone(), Style::new().fg(TEXT).bold()),
                        Span::styled("▏", Style::new().fg(YELLOW)),
                    ]),
                    Line::default(),
                    Line::styled(format!(" {hint}"), Style::new().fg(MUTED)),
                    Line::styled(" ⏎ 保存  Esc 取消  Ctrl+U 清空", Style::new().fg(MUTED)),
                ]),
                inner,
            );
        }
        Modal::Search {
            query,
            ran,
            hits,
            sel,
            busy,
        } => {
            let r = big_rect(area);
            f.render_widget(Clear, r);
            let b = modal_block("全文搜索：本项目所有会话（含工具输出）");
            let inner = b.inner(r).inner(Margin {
                vertical: 0,
                horizontal: 1,
            });
            f.render_widget(b, r);
            let w = inner.width as usize;
            let mut out = vec![
                Line::from(vec![
                    Span::styled(" 搜索 ", Style::new().fg(MUTED)),
                    Span::styled(query.clone(), Style::new().fg(TEXT).bold()),
                    Span::styled("▏", Style::new().fg(YELLOW)),
                ]),
                Line::styled(
                    if *busy {
                        " 搜索中…".to_string()
                    } else if ran.is_empty() {
                        " 输入关键词，⏎ 搜索".to_string()
                    } else if hits.is_empty() {
                        format!(" 没有找到「{ran}」")
                    } else if query.trim() != ran.trim() {
                        " ⏎ 重新搜索".to_string()
                    } else {
                        format!(" 「{ran}」{} 条  ↑↓ 选择  ⏎ 打开原文", hits.len())
                    },
                    Style::new().fg(MUTED),
                ),
                Line::default(),
            ];
            let room = (inner.height as usize).saturating_sub(3) / 2;
            let top = sel.saturating_sub(room.saturating_sub(1));
            for (i, h) in hits.iter().enumerate().skip(top).take(room) {
                let on = i == *sel;
                let bg = if on { BG_SEL } else { Color::Reset };
                let who = match (h.kind.as_str(), h.role.as_str()) {
                    ("message", "user") => "你",
                    ("message", _) => "答",
                    ("tool_call", _) => "调用",
                    ("tool_result", _) => "输出",
                    _ => "其他",
                };
                out.push(Line::from(vec![
                    Span::styled(if on { "▌" } else { " " }, Style::new().fg(ACCENT).bg(bg)),
                    badge(h.client),
                    Span::styled(
                        format!(
                            " {}  {}  {}",
                            fit(&h.title, 40),
                            h.ts.map(|t| ago(t, now_ms())).unwrap_or_default(),
                            who
                        ),
                        Style::new().fg(MUTED).bg(bg),
                    ),
                ]));
                out.push(Line::styled(
                    format!("    {}", fit(&h.snippet, w.saturating_sub(5))),
                    Style::new().fg(if on { Color::White } else { TEXT }).bg(bg),
                ));
            }
            f.render_widget(Paragraph::new(out), inner);
        }
        Modal::Menu { title, items, sel } => {
            let w = items
                .iter()
                .map(|i| str_width(&i.label) + str_width(&i.hint) + 8)
                .max()
                .unwrap_or(20)
                .max(str_width(title) + 8)
                .max(36);
            let r = centered(
                area,
                w as u16 + 2,
                items.len().saturating_add(2).min(u16::MAX as usize) as u16,
            );
            f.render_widget(Clear, r);
            let mut b = modal_block(title);
            let inner = b.inner(r);
            let h = inner.height as usize;
            let start = window_start(items.len(), h, *sel, sel.saturating_sub(h / 2));
            if h < items.len() {
                b = b.title_bottom(Line::styled(
                    format!(" ↑↓ {}/{} ", *sel + 1, items.len()),
                    Style::new().fg(ACCENT),
                ));
            }
            f.render_widget(b, r);
            let visible = &items[start..(start + h).min(items.len())];
            f.render_widget(
                Paragraph::new(menu_lines(visible, *sel - start, inner.width as usize)),
                inner,
            );
        }
        Modal::Info {
            title,
            lines,
            actions,
            sel,
        } => {
            let w = lines
                .iter()
                .map(|l| str_width(l))
                .chain(actions.iter().map(|i| str_width(&i.label) + str_width(&i.hint) + 6))
                .max()
                .unwrap_or(20)
                .max(36)
                + 4;
            let h = lines.len() + actions.len() + 3;
            let r = centered(area, w as u16 + 2, h as u16 + 1);
            f.render_widget(Clear, r);
            let b = modal_block(title);
            let inner = b.inner(r);
            f.render_widget(b, r);
            let mut out: Vec<Line> = lines
                .iter()
                .enumerate()
                .map(|(i, l)| Line::styled(format!(" {l}"), Style::new().fg(if i == 0 { ACCENT } else { TEXT })))
                .collect();
            out.push(Line::default());
            out.extend(menu_lines(actions, *sel, inner.width as usize));
            let top = (lines.len() + 2 + *sel).saturating_sub(inner.height as usize);
            f.render_widget(Paragraph::new(out).scroll((top as u16, 0)), inner);
        }
        Modal::Confirm {
            title, body, yes, sel, ..
        } => {
            let w = body.iter().map(|l| str_width(l)).max().unwrap_or(20).max(40) + 6;
            let r = centered(area, w as u16, body.len() as u16 + 5);
            f.render_widget(Clear, r);
            let b = modal_block(title);
            let inner = b.inner(r);
            f.render_widget(b, r);
            let mut out: Vec<Line> = body
                .iter()
                .map(|l| Line::styled(format!(" {l}"), Style::new().fg(TEXT)))
                .collect();
            out.push(Line::default());
            let btn = |label: &str, on: bool, danger: bool| {
                let st = if on {
                    Style::new()
                        .fg(Color::Rgb(24, 24, 37))
                        .bg(if danger { RED } else { ACCENT })
                        .bold()
                } else {
                    Style::new().fg(MUTED)
                };
                Span::styled(format!("  {label}  "), st)
            };
            out.push(
                Line::from(vec![
                    btn("取消", *sel == 0, false),
                    Span::raw("    "),
                    btn(yes, *sel == 1, true),
                ])
                .alignment(Alignment::Center),
            );
            f.render_widget(Paragraph::new(out), inner);
        }
        Modal::Help => {
            let rows: Vec<(&str, &str)> = vec![
                ("↑ ↓", "选择"),
                ("→", "进入：项目 → 会话 → 全文"),
                ("←", "返回上一层"),
                ("⏎", "打开操作菜单（继续、交接、导出、归档…）"),
                ("Esc", "返回 / 关闭 / 退出"),
                ("", ""),
                ("/", "按标题、ID、客户端或备注搜索"),
                ("b", "会话列表按磁盘占用降序排列，再按恢复最近更新"),
                ("c", "继续选中的会话"),
                ("t", "转到另一个产品继续"),
                ("z", "只生成交接包"),
                ("i", "上下文分析"),
                ("p", "全文里钉住当前消息，交接时保留"),
                ("f", "全文里：从当前这一轮分叉出新会话"),
                ("S", "搜索本项目中可读取的会话正文"),
                ("s", "加 / 取消星标（搜索 ★ 只看星标）"),
                ("空格", "会话列表里多选，再从菜单合并交接"),
                ("e", "导出"),
                ("a", "立即归档"),
                ("d", "删除（先归档）"),
                ("r", "重新扫描"),
                ("Tab", "切换项目 / 会话面板"),
                ("q", "退出"),
                ("", ""),
                ("●", "已归档    ◐ 有新内容未归档"),
                ("○", "未归档    ◌ 原文件已不在，仅剩归档"),
                ("–", "只读会话，不参与归档"),
                ("▰▱", "上下文用量    ⟳n 已原生压缩 n 次"),
            ];
            let r = centered(area, 60, rows.len() as u16 + 2);
            f.render_widget(Clear, r);
            let b = modal_block("帮助（按任意键关闭）");
            let inner = b.inner(r);
            f.render_widget(b, r);
            let out: Vec<Line> = rows
                .into_iter()
                .map(|(k, d)| {
                    Line::from(vec![
                        Span::styled(format!(" {k:<6}"), Style::new().fg(ACCENT).bold()),
                        Span::styled(d.to_string(), Style::new().fg(TEXT)),
                    ])
                })
                .collect();
            f.render_widget(Paragraph::new(out), inner);
        }
    }
}

// ---------------------------------------------------------------- loop

pub fn run(reg: Registry, start: Option<usize>, toast: Option<String>) -> R<()> {
    let mut term: DefaultTerminal = ratatui::try_init().ctx("初始化终端")?;
    let _ = execute!(std::io::stdout(), ratatui::crossterm::event::EnableMouseCapture);
    let mut app = App::new(reg, start, toast);
    app.rescan();
    let res = event_loop(&mut term, &mut app);
    let _ = execute!(std::io::stdout(), ratatui::crossterm::event::DisableMouseCapture);
    ratatui::restore();
    res
}

fn event_loop(term: &mut DefaultTerminal, app: &mut App) -> R<()> {
    let mut last = Instant::now();
    loop {
        app.poll_bg();
        term.draw(|f| app.draw(f)).ctx("draw")?;
        if app.quit {
            return Ok(());
        }
        if let Some((launch, banner)) = app.pending.take() {
            let _ = execute!(std::io::stdout(), ratatui::crossterm::event::DisableMouseCapture);
            ratatui::restore();
            if !banner.is_empty() {
                println!("\x1b[1;38;2;137;180;250m{banner}\x1b[0m\n");
            }
            let mut cmd = launch();
            let st = cmd.status();
            *term = ratatui::try_init().ctx("初始化终端")?;
            let _ = execute!(std::io::stdout(), ratatui::crossterm::event::EnableMouseCapture);
            term.clear().ctx("clear")?;
            if let Some(Modal::Pack(pv)) = app.modals.last_mut() {
                pv.finish_edit(st.as_ref().is_ok_and(|status| status.success()));
            }
            match st {
                Ok(s) if s.success() => {}
                Ok(s) => app.say(format!("命令退出码 {}", s.code().unwrap_or(-1)), false),
                Err(e) => app.say(format!("无法启动 {:?}：{e}", cmd.get_program()), false),
            }
            app.rescan();
            continue;
        }
        // Both previews arrive on the background channel. Waiting a full busy
        // animation tick makes even a ready handoff feel slow.
        let loading_pack = matches!(app.modals.last(), Some(Modal::Pack(pv)) if pv.pack.is_none());
        let timeout = Duration::from_millis(if loading_pack || (app.viewer.is_none() && app.preview.pending()) {
            18
        } else if app.busy.is_some() {
            80
        } else {
            250
        });
        if event::poll(timeout).ctx("poll")? {
            match event::read().ctx("read")? {
                Event::Key(k) if k.kind == KeyEventKind::Press => app.key(k),
                Event::Mouse(m) => match m.kind {
                    MouseEventKind::ScrollUp => app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
                    MouseEventKind::ScrollDown => app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
                    _ => {}
                },
                _ => {}
            }
        }
        if last.elapsed() >= Duration::from_millis(80) {
            app.tick += 1;
            last = Instant::now();
        }
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    fn session(id: &str, size: u64, arch: Arch, arch_size: u64) -> Session {
        Session {
            client: Client::Claude,
            path: (arch != Arch::Only).then(|| PathBuf::from(id)),
            meta: Meta {
                id: id.into(),
                cwd: "/demo".into(),
                title: id.into(),
                user_msgs: 1,
                ..Meta::default()
            },
            size,
            mtime: 0,
            arch,
            arch_size,
        }
    }

    fn app() -> App {
        let mut reg = Registry::default();
        reg.add("/demo");
        let mut app = App::new(reg, Some(0), None);
        app.all = vec![
            session("newest", 900, Arch::None, 0),
            session("largest", 800, Arch::Stale, 300),
            session("archived", 9000, Arch::Only, 400),
        ];
        app.rebuild();
        app
    }

    fn menu_items(app: &App) -> &[Item] {
        let Some(Modal::Menu { items, .. }) = app.modals.last() else {
            panic!("expected menu");
        };
        items
    }

    fn screen_text(term: &Terminal<TestBackend>) -> String {
        // Wide glyphs occupy a second blank cell in the test backend.
        term.backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol().trim())
            .collect()
    }

    #[test]
    fn launch_and_handoff_menus_offer_the_same_clients() {
        let mut app = app();
        app.project_menu();
        let launched: Vec<_> = menu_items(&app)
            .iter()
            .filter_map(|it| match it.act {
                Act::ProjNew(c) => Some(c),
                _ => None,
            })
            .collect();
        assert!(launched.starts_with(&[Client::Claude, Client::Codex, Client::OpenCode]));
        for client in [Client::Gemini, Client::Antigravity] {
            assert_eq!(launched.contains(&client), client.installed());
        }
        app.session_menu();
        let targets: Vec<_> = menu_items(&app)
            .iter()
            .filter_map(|it| match it.act {
                Act::Continue(c) => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(targets.first(), Some(&Client::Codex));
        assert_eq!(targets.len(), launched.len());
        assert!(launched.iter().all(|c| targets.contains(c)));
        app.act(Act::MergeMenu);
        for client in launched {
            assert!(menu_items(&app)
                .iter()
                .any(|it| matches!(it.act, Act::Merge(Some(c)) if c == client)));
        }
    }

    #[test]
    fn read_only_sessions_support_handoff_and_safe_exports() {
        for client in [Client::Gemini, Client::Antigravity] {
            let mut app = app();
            app.all[0].client = client;
            app.all[0].meta.msgs = 2;
            app.filter = client.label().to_string();
            app.rebuild();
            assert_eq!(app.cur_list(), &[0]);
            assert!(!needs_archive(&app.all[0]));
            app.session_menu();
            let items = menu_items(&app);
            assert!(items.iter().any(|it| matches!(it.act, Act::Continue(Client::Codex))));
            assert!(items.iter().any(|it| matches!(it.act, Act::PackOnly)));
            assert!(!items.iter().any(|it| matches!(
                it.act,
                Act::Delete | Act::Restore | Act::Archive | Act::MoveMenu | Act::CopyMenu | Act::Slim | Act::RenameAsk
            )));
            app.act(Act::ExportMenu);
            let exports = menu_items(&app);
            assert!(exports.iter().any(|it| matches!(it.act, Act::Export(ExportKind::Chat))));
            assert!(!exports.iter().any(|it| matches!(it.act, Act::Export(ExportKind::Raw))));
            app.modals.clear();
            for key in [KeyCode::Char('a'), KeyCode::Char('d'), KeyCode::Delete] {
                app.key(KeyEvent::new(key, KeyModifiers::NONE));
                assert_eq!(app.toast.take().unwrap().text, READ_ONLY);
                assert!(app.modals.is_empty());
            }
        }
    }

    #[test]
    fn actions_from_a_search_hit_use_the_viewed_sessions_permissions() {
        let mut app = app();
        app.all[1].client = Client::Gemini;
        app.viewer = Some(Viewer {
            sess: app.all[1].key(),
            client: Client::Gemini,
            title: String::new(),
            tools: false,
            msgs: vec![],
            lines: vec![],
            users: vec![],
            starts: vec![],
            pinned: HashSet::new(),
            width: 0,
            scroll: 0,
            height: 20,
            anchor: None,
            jump: None,
        });
        app.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        assert_eq!(app.toast.take().unwrap().text, READ_ONLY);
        assert!(app.modals.is_empty());
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.cur_session().unwrap().client, Client::Gemini);
        assert!(!menu_items(&app).iter().any(|it| matches!(it.act, Act::Delete)));
    }

    #[test]
    fn metadata_only_antigravity_keeps_only_native_cli_resume_and_local_marks() {
        let mut app = app();
        app.all[0].client = Client::Antigravity;
        app.all[0].meta.user_msgs = 0;
        app.all[0].meta.msgs = 0;
        app.filter = "agy".into();
        app.rebuild();
        assert_eq!(app.cur_list(), &[0]);
        assert!(app.cur_session().is_some_and(|s| !s.has_transcript()));
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        term.draw(|f| app.draw(f)).unwrap();
        assert!(screen_text(&term).contains(NO_TRANSCRIPT));
        assert!(!app.preview.pending());
        for key in ['t', 'z', 'e', 'i', ' '] {
            app.key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
            assert_eq!(app.toast.take().unwrap().text, NO_TRANSCRIPT);
            assert!(app.modals.is_empty());
        }
        assert!(app.marked.is_empty());
        for (root, cli) in [
            ("antigravity", false),
            ("antigravity-ide", false),
            ("antigravity-cli", true),
        ] {
            app.all[0].path = Some(PathBuf::from(format!(
                "/__teri_test__/.gemini/{root}/conversations/newest.pb"
            )));
            let cli = cli && Client::Antigravity.installed();
            app.session_menu();
            let items = menu_items(&app);
            assert!(items
                .iter()
                .all(|it| matches!(it.act, Act::Resume | Act::Star | Act::NoteAsk)));
            assert!(items
                .iter()
                .any(|it| matches!(it.act, Act::Resume) && it.enabled == cli));
            app.modals.clear();
            app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
            assert_eq!(app.pending.take().is_some(), cli);
        }
    }

    #[test]
    fn small_terminal_menu_follows_the_selection() {
        let mut app = app();
        app.session_menu();
        let mut term = Terminal::new(TestBackend::new(70, 12)).unwrap();
        for (key, expected) in [(KeyCode::End, "先归档再删"), (KeyCode::Home, "继续这个会话")] {
            app.key(KeyEvent::new(key, KeyModifiers::NONE));
            term.draw(|f| app.draw(f)).unwrap();
            assert!(screen_text(&term).contains(expected), "missing {expected}");
        }
    }

    #[test]
    fn pack_shortcuts_open_one_scrollable_preview() {
        let mut app = app();
        for (key, target) in [('t', Some(Client::Codex)), ('z', None)] {
            app.key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
            let request = app.pack_request;
            for code in [KeyCode::Down, KeyCode::Right, KeyCode::Tab, KeyCode::Char('3')] {
                app.key(KeyEvent::new(code, KeyModifiers::NONE));
            }
            let Some(Modal::Pack(pv)) = app.modals.last() else {
                panic!("missing preview")
            };
            assert_eq!(pv.target, target);
            assert_eq!(pv.scroll, 1);
            assert_eq!(pv.request, request);
            assert!(app.pending.is_none());
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            assert!(app.modals.is_empty());
            assert!(app.busy.is_none());
        }
    }

    #[test]
    fn earlier_pack_cannot_replace_a_new_preview_of_the_same_session() {
        let mut app = app();
        app.open_pack(None);
        let old = app.pack_request;
        app.open_pack(Some(Client::Codex));
        app.tx.send(Bg::Pack(old, Err("STALE".to_string()))).unwrap();
        app.poll_bg();
        let Some(Modal::Pack(pv)) = app.modals.last() else {
            panic!("missing preview")
        };
        assert_ne!(old, pv.request);
        assert!(!matches!(&pv.pack, Some(Err(e)) if e == "STALE"));
    }

    #[test]
    fn only_counts_data_still_present() {
        let mut s = session("live", 2048, Arch::Current, 1024);
        assert_eq!(s.storage_breakdown(), "原生 2 KB  归档 1 KB  合计 3 KB");
        s.client = Client::OpenCode;
        assert_eq!(s.storage_label(), "≈3 KB");
        s.path = None;
        s.arch = Arch::Only;
        assert_eq!(s.storage_breakdown(), "原生 —  归档 1 KB  合计 1 KB");
    }

    #[test]
    fn toggle_size_then_rescan_preserves_selected_session() {
        let mut app = app();
        let key = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE);
        app.key(key);
        assert_eq!(app.cur_list(), &[1, 0, 2]);
        assert_eq!(app.cur_session().unwrap().meta.id, "largest");
        let mut updated = app.all.clone();
        updated.insert(0, session("another", 2000, Arch::None, 0));
        app.tx.send(Bg::Scanned(updated, 700)).unwrap();
        app.poll_bg();
        assert_eq!(app.cur_session().unwrap().meta.id, "largest");
        app.key(key);
        assert_eq!(app.cur_list(), &[0, 1, 2, 3]);
        app.act(Act::Largest);
        assert_eq!(app.cur_list(), &[0, 2, 1, 3]);
    }

    #[test]
    fn changed_session_needs_a_new_confirmation() {
        let mut app = app();
        app.act(Act::Delete);
        app.all[0].size += 1;
        app.key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.modals.is_empty());
        assert_eq!(app.toast.unwrap().text, "所选会话已变更，请重新选择");
    }

    #[test]
    fn disk_column_and_breakdown_fit_small_and_large_screens() {
        for width in [60, 80, 100, 132] {
            let mut app = app();
            app.sort_sessions(true);
            let mut term = Terminal::new(TestBackend::new(width, 24)).unwrap();
            term.draw(|f| app.draw(f)).unwrap();
            let buf = term.backend().buffer();
            let text: String = buf.content.iter().map(|c| c.symbol()).collect();
            assert!(text.contains("1 KB"), "missing size at {width}");
            assert!(
                text.contains("800 B") && text.contains("300 B"),
                "missing details at {width}"
            );
        }
    }
}
