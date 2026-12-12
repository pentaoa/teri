//! The interactive manager. Arrow keys, Enter and Esc drive everything:
//!   ↑↓ move · → go deeper (project → sessions → full text) · ← back
//!   ⏎ action menu for the selected item · Esc back / close / quit
use crate::model::*;
use crate::ops::{self, ExportKind, Msg};
use crate::util::*;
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

fn client_color(c: Client) -> Color {
    match c {
        Client::Claude => CLAUDE,
        Client::Codex => CODEX,
        Client::OpenCode => OPENCODE,
    }
}

fn badge(c: Client) -> Span<'static> {
    let t = match c {
        Client::Claude => " CL ",
        Client::Codex => " CX ",
        Client::OpenCode => " OC ",
    };
    Span::styled(
        t,
        Style::new()
            .fg(Color::Rgb(24, 24, 37))
            .bg(client_color(c))
            .add_modifier(Modifier::BOLD),
    )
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

/// Render messages as styled lines; returns the lines and the index of each user turn's header.
fn msg_lines(c: Client, msgs: &[Msg], width: usize, max_body: usize) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut lines: Vec<Line<'static>> = vec![];
    let mut users = vec![];
    for m in msgs {
        let (fg, label) = match (m.kind.as_str(), m.role.as_str()) {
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
        lines.push(Line::from(vec![
            Span::styled(label, Style::new().fg(fg).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {ts}"), Style::new().fg(MUTED)),
        ]));
        let body_style = match m.kind.as_str() {
            "tool_result" | "reasoning" => Style::new().fg(MUTED),
            "tool_call" => Style::new().fg(Color::Rgb(186, 176, 140)),
            _ => Style::new().fg(TEXT),
        };
        let text = if m.kind == "tool_call" {
            ops::tool_summary(&m.text)
        } else {
            m.text.clone()
        };
        let mut body = wrap(text.trim(), width.saturating_sub(2));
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
    (lines, users)
}

// ---------------------------------------------------------------- state

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Projects,
    Sessions,
}

#[derive(Clone, Debug)]
enum Act {
    Resume,
    View,
    Continue(Client),
    PackOnly,
    ExportMenu,
    Export(ExportKind),
    CopyMenu,
    MoveMenu,
    CopyTo(usize),
    MoveTo(usize),
    Archive,
    Restore,
    Delete,
    DoDelete,
    ProjSessions,
    ProjNew(Client),
    ProjArchiveAll,
    ProjAutoArchive,
    ProjRemove,
    DoProjRemove,
    OpenPath(String),
    Close,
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
    Help,
}

struct Viewer {
    sess: String,
    client: Client,
    title: String,
    tools: bool,
    msgs: Vec<Msg>,
    lines: Vec<Line<'static>>,
    users: Vec<usize>,
    width: usize,
    scroll: usize,
    height: usize,
    /// after re-rendering, jump to this fraction of the text
    anchor: Option<f64>,
}

enum Bg {
    Scanned(Vec<Session>, u64),
    Progress(String),
    Done(String, bool),
}

struct Toast {
    text: String,
    ok: bool,
    at: Instant,
}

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
    preview: Option<(String, u64, Vec<Msg>)>,
    pending: Option<(Command, String)>,
    arch_bytes: u64,
    quit: bool,
    tick: u64,
    auto_archived: bool,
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
            preview: None,
            pending: None,
            arch_bytes: 0,
            quit: false,
            tick: 0,
            auto_archived: false,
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

    fn rebuild(&mut self) {
        let keep_key = self.cur_session().map(|s| s.key());
        let f = self.filter.to_lowercase();
        let mut lists: Vec<Vec<usize>> = vec![vec![]; self.reg.projects.len()];
        for (i, s) in self.all.iter().enumerate() {
            if s.meta.user_msgs == 0 && s.arch != Arch::Only {
                continue;
            }
            if s.meta.cwd.is_empty() {
                continue;
            }
            let Some(pi) = self.reg.find(&s.meta.cwd) else { continue };
            if !f.is_empty() {
                let hay = format!(
                    "{} {} {} {}",
                    s.meta.title,
                    s.meta.id,
                    s.client.key(),
                    s.meta.model.clone().unwrap_or_default()
                )
                .to_lowercase();
                if !f.split_whitespace().all(|w| hay.contains(w)) {
                    continue;
                }
            }
            lists[pi].push(i);
        }
        self.lists = lists;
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
    fn cur_list(&self) -> Vec<usize> {
        self.pstate
            .selected()
            .and_then(|i| self.lists.get(i))
            .cloned()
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
                    self.all = s;
                    self.arch_bytes = b;
                    self.scanned = true;
                    self.busy = None;
                    self.preview = None;
                    self.rebuild();
                    if !self.auto_archived && self.reg.auto_archive {
                        self.auto_archived = true;
                        self.archive_many(None, true);
                    }
                }
                Bg::Progress(t) => self.busy = Some(t),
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
            .flat_map(|(_, l)| l.iter().map(|&i| self.all[i].clone()))
            .filter(|s| s.path.is_some() && s.arch != Arch::Current)
            .collect();
        if todo.is_empty() {
            if !quiet {
                self.say("全部会话都已归档，没有新内容", true);
            }
            return;
        }
        let tx = self.tx.clone();
        let n = todo.len();
        self.busy = Some(format!("归档 0/{n}"));
        std::thread::spawn(move || {
            let (mut ok, mut err) = (0, vec![]);
            for (k, s) in todo.iter().enumerate() {
                let _ = tx.send(Bg::Progress(format!("归档 {}/{n} · {}", k + 1, s.short_id())));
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

    fn ensure_preview(&mut self) {
        let Some(s) = self.cur_session() else {
            self.preview = None;
            return;
        };
        let key = s.key();
        if let Some((k, sz, _)) = &self.preview {
            if *k == key && *sz == s.size {
                return;
            }
        }
        let msgs = ops::tail(s, 14).unwrap_or_default();
        self.preview = Some((key, s.size, msgs));
    }

    fn open_viewer(&mut self) {
        let Some(s) = self.cur_session().cloned() else { return };
        match ops::messages(&s, false) {
            Ok(msgs) => {
                self.viewer = Some(Viewer {
                    sess: s.key(),
                    client: s.client,
                    title: s.title(),
                    tools: false,
                    msgs,
                    lines: vec![],
                    users: vec![],
                    width: 0,
                    scroll: usize::MAX,
                    height: 20,
                    anchor: None,
                });
            }
            Err(e) => self.say(format!("读取失败：{e}"), false),
        }
    }

    // ------------------------------------------------------------ menus

    fn session_menu(&mut self) {
        let Some(s) = self.cur_session().cloned() else { return };
        let only = s.arch == Arch::Only;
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
                enabled: !only,
                ..item(
                    "▶",
                    format!("继续这个会话（{}）", s.client.label()),
                    if only {
                        "先从归档恢复".to_string()
                    } else {
                        "原生恢复".to_string()
                    },
                    Act::Resume,
                )
            },
            item("≡", "查看全文", "→", Act::View),
        ];
        // one handoff entry per other product, the default target first
        let mut targets: Vec<Client> = CLIENTS.into_iter().filter(|c| *c != s.client).collect();
        targets.sort_by_key(|c| *c != s.client.other());
        for c in targets {
            items.push(item(
                "⇄",
                format!("压缩后转到 {} 继续", c.label()),
                "跨产品交接",
                Act::Continue(c),
            ));
        }
        items.extend([
            item(
                "↻",
                format!("压缩后开新的 {} 会话", s.client.label()),
                "上下文太长时用",
                Act::Continue(s.client),
            ),
            item("✎", "只生成压缩包", "不启动会话", Act::PackOnly),
            item("⇩", "导出…", "Markdown / JSONL", Act::ExportMenu),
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
        let title = format!("{} · {}", s.client.label(), fit(&s.title(), 40));
        self.modals.push(Modal::Menu { title, items, sel: 0 });
    }

    fn project_menu(&mut self) {
        let Some(p) = self.cur_project().cloned() else { return };
        let auto = self.reg.auto_archive;
        let items = vec![
            item("≡", "查看会话", "→", Act::ProjSessions),
            item("+", "新建 Claude 会话", "在项目目录启动", Act::ProjNew(Client::Claude)),
            item("+", "新建 Codex 会话", "在项目目录启动", Act::ProjNew(Client::Codex)),
            item(
                "+",
                "新建 OpenCode 会话",
                "在项目目录启动",
                Act::ProjNew(Client::OpenCode),
            ),
            item("▣", "归档全部会话", "只处理有新内容的", Act::ProjArchiveAll),
            item(
                "⚙",
                format!("自动归档：{}", if auto { "开" } else { "关" }),
                "启动 teri 时归档有新内容的会话",
                Act::ProjAutoArchive,
            ),
            item("✕", "移出管理名单", "不删除任何文件", Act::ProjRemove),
        ];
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
        self.pending = Some((cmd, banner));
    }

    fn act(&mut self, a: Act) {
        let sess = self.cur_session().cloned();
        let proj = self.cur_project().cloned();
        let proj_dir = proj.as_ref().map(|p| p.path.clone()).unwrap_or_else(|| ".".into());
        match a {
            Act::Close => {
                self.modals.pop();
            }
            Act::OpenPath(p) => {
                self.modals.clear();
                let viewer = std::env::var("PAGER").unwrap_or_else(|_| "less".into());
                let mut c = Command::new(viewer);
                c.arg(&p);
                self.run_cmd(c, String::new());
            }
            Act::Resume => {
                let Some(s) = sess else { return };
                self.modals.clear();
                let c = ops::resume_cmd(&s, &proj_dir);
                self.run_cmd(c, format!("teri › {} 继续会话 {}", s.client.label(), s.short_id()));
            }
            Act::View => {
                self.modals.clear();
                self.open_viewer();
            }
            Act::Continue(to) => {
                let Some(s) = sess else { return };
                self.modals.clear();
                match ops::write_pack(&s, &proj_dir) {
                    Ok((path, text, _)) => {
                        let prompt = ops::seed_prompt(s.client, to, &path, &text);
                        let c = ops::new_cmd(to, &proj_dir, Some(&prompt));
                        let banner = format!(
                            "teri › 把 {} 会话 {} 压缩为 {}，在 {} 新会话里继续",
                            s.client.label(),
                            s.short_id(),
                            human_size(text.len() as u64),
                            to.label()
                        );
                        self.run_cmd(c, banner);
                    }
                    Err(e) => self.say(format!("生成压缩包失败：{e}"), false),
                }
            }
            Act::PackOnly => {
                let Some(s) = sess else { return };
                self.modals.clear();
                match ops::write_pack(&s, &proj_dir) {
                    Ok((path, text, n)) => self.info_with_open(
                        "压缩包已生成",
                        vec![
                            format!("{}（原会话 {}）", human_size(text.len() as u64), human_size(s.size)),
                            if n > 0 {
                                format!("已遮盖 {n} 处疑似密钥")
                            } else {
                                "未发现疑似密钥".into()
                            },
                        ],
                        path.display().to_string(),
                    ),
                    Err(e) => self.say(format!("生成失败：{e}"), false),
                }
            }
            Act::ExportMenu => {
                let c = sess.as_ref().map(|s| s.client).unwrap_or(Client::Claude);
                let items = [ExportKind::Chat, ExportKind::Full, ExportKind::Raw, ExportKind::Pack]
                    .into_iter()
                    .map(|k| item("⇩", k.label_for(c), "", Act::Export(k)))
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
                                format!("{} · {}", k.label_for(s.client), human_size(size)),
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
                self.modals.push(Modal::Confirm {
                    title: "删除会话".into(),
                    body: vec![
                        fit(&s.title(), 50),
                        format!("{} · {} · {}", s.client.label(), s.short_id(), human_size(s.size)),
                        String::new(),
                        "会先完整归档，之后仍可以从归档恢复。".into(),
                    ],
                    yes: "删除".into(),
                    act: Act::DoDelete,
                    sel: 0,
                });
            }
            Act::DoDelete => {
                let Some(s) = sess else { return };
                self.modals.clear();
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
                if let Some(Modal::Menu { sel, .. }) = self.modals.last_mut() {
                    *sel = 5;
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
            KeyCode::Char('a') if self.focus == Focus::Sessions => self.act(Act::Archive),
            KeyCode::Char('e') if self.focus == Focus::Sessions => self.act(Act::ExportMenu),
            KeyCode::Char('c') if self.focus == Focus::Sessions => self.act(Act::Resume),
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
            KeyCode::Enter => {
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
        if let Some(m) = self.modals.last() {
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
            Span::styled("  ·  ", Style::new().fg(BORDER)),
            Span::styled(format!("{n_sess} 个会话"), Style::new().fg(TEXT)),
            Span::styled("  ·  ", Style::new().fg(BORDER)),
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
                let pending = list
                    .map(|l| {
                        l.iter()
                            .filter(|&&j| matches!(self.all[j].arch, Arch::Stale | Arch::None))
                            .count()
                    })
                    .unwrap_or(0);
                let cnt = if self.scanned { format!("{n}") } else { "…".into() };
                let name = fit(&p.name, inner_w.saturating_sub(cnt.len() + 3));
                let pad = inner_w.saturating_sub(str_width(&name) + cnt.len() + 1);
                let mut l1 = vec![
                    Span::styled(name, Style::new().fg(TEXT).bold()),
                    Span::raw(" ".repeat(pad)),
                ];
                l1.push(Span::styled(cnt, Style::new().fg(ACCENT)));
                let dot = if pending > 0 {
                    Span::styled("◐", Style::new().fg(YELLOW))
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
                Span::styled(format!(" 近 {days} 天 · {total} 条"), Style::new().fg(MUTED)),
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
            Span::styled(format!(" {pname} · {}", list.len()), Style::new().fg(MUTED)),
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
                "这个项目下还没有 Claude / Codex / OpenCode 会话"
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
        let rows: Vec<Row> = list
            .iter()
            .enumerate()
            .map(|(ri, &i)| {
                let s = &self.all[i];
                let dim = s.arch == Arch::Only;
                let ts = Style::new().fg(if dim { MUTED } else { TEXT });
                Row::new(vec![
                    Cell::from(Line::from(vec![badge(s.client)])),
                    Cell::from(Span::styled(s.title(), ts)),
                    Cell::from(
                        Line::from(Span::styled(format!("{}", s.meta.msgs), Style::new().fg(ACCENT)))
                            .alignment(Alignment::Right),
                    ),
                    Cell::from(Span::styled(ago(s.meta.last_ts, now), Style::new().fg(MUTED))),
                    Cell::from(
                        Line::from(Span::styled(human_size(s.size), Style::new().fg(MUTED)))
                            .alignment(Alignment::Right),
                    ),
                    Cell::from(arch_glyph(s.arch)),
                ])
                // patch only the row background, so the CL/CX badge keeps its own colour
                .style(if sel == Some(ri) {
                    Style::new().bg(sel_bg)
                } else {
                    Style::new()
                })
            })
            .collect();
        let header = Row::new(vec!["", "标题", "消息", "更新", "大小", ""])
            .style(Style::new().fg(MUTED).add_modifier(Modifier::UNDERLINED));
        let t = Table::new(
            rows,
            [
                Constraint::Length(4),
                Constraint::Min(10),
                Constraint::Length(5),
                Constraint::Length(12),
                Constraint::Length(8),
                Constraint::Length(1),
            ],
        )
        .header(header)
        .block(block)
        .column_spacing(1)
        .highlight_symbol(if focused { "▌" } else { " " });
        f.render_stateful_widget(t, a, &mut self.sstate);
        let n = list.len();
        let vis = a.height.saturating_sub(3) as usize;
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
        self.ensure_preview();
        let Some(s) = self.cur_session().cloned() else {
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
        let mut t = vec![
            Span::styled("⁴", Style::new().fg(ACCENT)),
            Span::styled(s.client.label(), Style::new().fg(client_color(s.client)).bold()),
            Span::styled(format!(" {} ", s.short_id()), Style::new().fg(TEXT)),
        ];
        if let Some(m) = &s.meta.model {
            t.push(Span::styled(format!("· {m} "), Style::new().fg(MUTED)));
        }
        if let Some(b) = &s.meta.branch {
            t.push(Span::styled(format!("· ⎇ {b} "), Style::new().fg(MUTED)));
        }
        t.push(Span::styled(
            format!("· {} 次工具 ", s.meta.tools),
            Style::new().fg(MUTED),
        ));
        t.push(arch_glyph(s.arch));
        t.push(Span::styled(format!(" {}", arch_text(s.arch)), Style::new().fg(MUTED)));
        let block = boxed(t, false);
        let inner = block.inner(a);
        f.render_widget(block, a);
        let msgs = self.preview.as_ref().map(|p| p.2.clone()).unwrap_or_default();
        let (lines, _) = msg_lines(s.client, &msgs, inner.width as usize, 12);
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
                Span::styled(
                    if v.tools { "· 含工具 " } else { "· 只看对话 " },
                    Style::new().fg(MUTED),
                ),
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
            let (l, u) = msg_lines(v.client, &v.msgs, w, usize::MAX);
            v.lines = l;
            v.users = u;
            v.width = w;
        }
        v.height = inner.height as usize;
        let max = v.lines.len().saturating_sub(v.height);
        if let Some(frac) = v.anchor.take() {
            v.scroll = if frac >= 1.0 {
                max
            } else {
                (frac * v.lines.len() as f64) as usize
            };
        }
        v.scroll = v.scroll.min(max);
        let shown: Vec<Line> = v.lines.iter().skip(v.scroll).take(v.height).cloned().collect();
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
        let pos = format!(" 第 {turn}/{} 轮 · {pct}% ", v.users.len());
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
                _ => vec![("↑↓", "选择"), ("⏎/→", "确定"), ("Esc/←", "返回")],
            }
        } else if self.viewer.is_some() {
            vec![
                ("↑↓", "滚动"),
                ("←→", "上/下一轮提问"),
                ("PgUp/PgDn", "翻页"),
                ("t", "工具调用"),
                ("⏎", "操作"),
                ("Esc", "返回"),
            ]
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
                    ("→", "全文"),
                    ("⏎", "操作"),
                    ("←", "项目"),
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

fn tilde(p: &str) -> String {
    let h = home().to_string_lossy().into_owned();
    if within(p, &h) && h != "/" {
        format!("~{}", &p[h.len()..])
    } else {
        p.to_string()
    }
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

fn draw_modal(f: &mut Frame, m: &Modal, area: Rect) {
    match m {
        Modal::Menu { title, items, sel } => {
            let w = items
                .iter()
                .map(|i| str_width(&i.label) + str_width(&i.hint) + 8)
                .max()
                .unwrap_or(20)
                .max(str_width(title) + 8)
                .max(36);
            let r = centered(area, w as u16 + 2, items.len() as u16 + 2);
            f.render_widget(Clear, r);
            let b = modal_block(title);
            let inner = b.inner(r);
            f.render_widget(b, r);
            f.render_widget(Paragraph::new(menu_lines(items, *sel, inner.width as usize)), inner);
        }
        Modal::Info {
            title,
            lines,
            actions,
            sel,
        } => {
            let w = lines.iter().map(|l| str_width(l)).max().unwrap_or(20).max(36) + 4;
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
            f.render_widget(Paragraph::new(out), inner);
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
                ("⏎", "打开操作菜单（继续、转移、压缩、导出、归档…）"),
                ("Esc", "返回 / 关闭 / 退出"),
                ("", ""),
                ("/", "搜索会话标题和 ID"),
                ("c", "继续选中的会话"),
                ("t", "压缩后转到另一个产品继续"),
                ("e", "导出"),
                ("a", "立即归档"),
                ("d", "删除（先归档）"),
                ("r", "重新扫描"),
                ("Tab", "切换项目 / 会话面板"),
                ("q", "退出"),
                ("", ""),
                ("●", "已归档    ◐ 有新内容未归档"),
                ("○", "未归档    ◌ 原文件已不在，仅剩归档"),
            ];
            let r = centered(area, 60, rows.len() as u16 + 2);
            f.render_widget(Clear, r);
            let b = modal_block("帮助 · 按任意键关闭");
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
        if let Some((mut cmd, banner)) = app.pending.take() {
            let _ = execute!(std::io::stdout(), ratatui::crossterm::event::DisableMouseCapture);
            ratatui::restore();
            if !banner.is_empty() {
                println!("\x1b[1;38;2;137;180;250m{banner}\x1b[0m\n");
            }
            let st = cmd.status();
            *term = ratatui::try_init().ctx("初始化终端")?;
            let _ = execute!(std::io::stdout(), ratatui::crossterm::event::EnableMouseCapture);
            term.clear().ctx("clear")?;
            match st {
                Ok(s) if s.success() => {}
                Ok(s) => app.say(format!("命令退出码 {}", s.code().unwrap_or(-1)), false),
                Err(e) => app.say(format!("无法启动 {:?}：{e}", cmd.get_program()), false),
            }
            app.rescan();
            continue;
        }
        let timeout = Duration::from_millis(if app.busy.is_some() { 80 } else { 250 });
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
