mod antigravity;
mod codex_handoff;
mod context;
mod gemini;
mod hook;
mod marks;
mod memory;
mod model;
mod native_handoff;
mod opencode;
mod ops;
mod pack;
mod parse;
mod pins;
mod policy;
mod prune;
mod tui;
mod util;

use model::*;
use util::*;

const USAGE: &str = r#"teri — 本地 Claude Code / Codex / OpenCode / Gemini CLI / Antigravity 会话管理

  teri                 把当前目录加入管理名单（已在名单里则跳过），打开界面
  teri open            只打开界面，不加入当前目录
  teri add [目录]      加入管理名单
  teri rm [目录]       移出管理名单（不删除任何文件）
  teri ls              列出项目和会话数
  teri sessions [目录] [--all] [--sort size] 列出会话，按占用排序时显示原生和归档明细
  teri archive [--all] 归档当前项目（或全部项目）有新内容的会话，适合放进 cron
  teri ctx <会话ID>    上下文分析：用量、构成、压缩记录、能省下的
  teri slim <会话ID>   瘦身：复制出一个大段工具输出换成一行说明的新会话
  teri pack <会话ID>... [--to 目标]
                       本地生成交接包，打印路径。多个 ID 合并为一份
  teri handoff <会话ID> <目标客户端>
                       按目标端最高保真路径交接（Codex/Claude/OpenCode 原生多轮转换，Antigravity/Gemini 单文件）
  teri fork <会话ID> [--turn N]
                       分叉：保留前 N 轮（默认全部），打印继续新会话的命令
  teri stats [目录] [--all] [--days N]
                       用量统计：各客户端的会话、消息、token（含子代理）、费用（OpenCode 自己记的）
  teri rename <会话ID> <新标题>
                       改名：写各客户端自己的标题记录，在 Claude / Codex / OpenCode 里也能看到
  teri memory [目录] [--link]
                       项目记忆文件状态；--link 让 CLAUDE.md 用 @AGENTS.md 引用 AGENTS.md
  teri brief [目录] [--write]
                       用 claude / codex 从最近的会话提炼项目简报；--write 写进 AGENTS.md 的 teri 区块
  teri grep <关键词> [--all] [--in 目录]
                       全文搜索：在会话的对话、工具调用和输出里找（不区分大小写）
  teri prune [--days N] [--max-size 2G] [--all] [--yes]
                       按天数或原生会话总大小清理，最旧优先。可组合使用，默认预览，--yes 才归档后删除
  teri statusline      Claude 状态栏：上下文水位、压缩次数、快满时提醒（由压缩策略面板安装）
  teri help / version

界面里：↑↓ 选择，→ 进入，← 返回，⏎ 操作菜单，Esc 返回或退出，? 帮助

数据：~/.local/share/teri（项目名单、索引缓存、archive/ 归档、packs/ 交接包）
导出：~/teri-exports/<项目>/
环境变量：TERI_HOME、TERI_EXPORT_DIR、TERI_CLAUDE_BIN、TERI_CODEX_BIN、
          TERI_OPENCODE_BIN、TERI_OPENCODE_DB、TERI_SUMMARIZER、
          TERI_GEMINI_BIN、TERI_GEMINI_HOME、TERI_ANTIGRAVITY_BIN、TERI_ANTIGRAVITY_HOME、
          TERI_CLAUDE_WINDOW、TERI_CODEX_WINDOW、TERI_OPENCODE_WINDOW、
          TERI_GEMINI_WINDOW、TERI_ANTIGRAVITY_WINDOW、
          TERI_PACK_PCT、TERI_STATUSLINE_WARN
"#;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cmd = argv.first().cloned().unwrap_or_default();
    // Keep Rust's broken-pipe handling where we write to a client via stdin.
    // A client closing its pipe must allow handoff to fall back to a file.
    #[cfg(unix)]
    if !matches!(cmd.as_str(), "" | "open" | "brief") {
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }
    let args = Args::parse(argv.get(1..).unwrap_or(&[]));
    let res = match cmd.as_str() {
        "" => here(),
        "open" => Registry::load().and_then(|r| {
            let cwd = canon(".");
            let start = r.find(&cwd);
            tui::run(r, start, None)
        }),
        "add" => add(&args),
        "rm" | "remove" => rm(&args),
        "ls" | "list" => ls(),
        "sessions" => sessions(&args),
        "archive" => archive_cmd(&args),
        "ctx" => ctx_cmd(&args),
        "pack" => pack_cmd(&args),
        "handoff" => handoff_cli_cmd(&args),
        "slim" => find_session(&args).and_then(|s| {
            let (id, path, saved) = ops::slim_copy(&s)?;
            eprintln!("新会话 {id}，省下约 {} token", human_tokens(saved));
            println!("{}", path.display());
            Ok(())
        }),
        "statusline" => hook::statusline(),
        "stats" => stats_cmd(&args),
        "prune" => prune::run(&args),
        "grep" | "search" => grep_cmd(&args),
        "brief" => brief_cmd(&args),
        "memory" => memory_cmd(&args),
        "rename" => {
            let title = args.pos.get(1..).map(|v| v.join(" ")).unwrap_or_default();
            find_session(&args)
                .and_then(|s| ops::rename(&s, &title))
                .map(|_| println!("已改名：{title}"))
        }
        "fork" => find_session(&args).and_then(|s| {
            let turns = match args.opt("turn") {
                Some(t) => t.parse().map_err(|_| "--turn 要是数字")?,
                None => s.meta.user_msgs as usize,
            };
            let (c, what) = ops::fork_at(&s, turns, ".")?;
            eprintln!("{what}");
            let prog = c.get_program().to_string_lossy().into_owned();
            let args: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
            println!("{prog} {}", args.join(" "));
            Ok(())
        }),
        // run by the compaction hooks teri installs; reads the hook JSON on stdin
        "hook" => hook::run(
            args.pos.first().map(|s| s.as_str()).unwrap_or(""),
            args.opt("client").unwrap_or("claude"),
        ),
        "version" | "--version" | "-V" => {
            println!("teri {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(())
        }
        other => Err(format!("不认识的命令 `{other}`，运行 teri help 查看用法")),
    };
    if let Err(e) = res {
        eprintln!("teri: {e}");
        std::process::exit(1);
    }
}

fn here() -> R<()> {
    let mut reg = Registry::load()?;
    let cwd = canon(".");
    let (start, toast) = match reg.find(&cwd) {
        Some(i) => (i, None),
        None => {
            let (i, _) = reg.add(&cwd);
            reg.save()?;
            (i, Some(format!("已把 {} 加入管理名单", reg.projects[i].name)))
        }
    };
    tui::run(reg, Some(start), toast)
}

fn dir_arg(args: &Args) -> String {
    canon(args.pos.first().map(|s| s.as_str()).unwrap_or("."))
}

fn add(args: &Args) -> R<()> {
    let mut reg = Registry::load()?;
    let d = dir_arg(args);
    if !std::path::Path::new(&d).is_dir() {
        return Err(format!("{d} 不是目录"));
    }
    let (i, new) = reg.add(&d);
    reg.save()?;
    println!(
        "{} {}  {}",
        if new { "已加入" } else { "已在名单里" },
        reg.projects[i].name,
        d
    );
    Ok(())
}

fn rm(args: &Args) -> R<()> {
    let mut reg = Registry::load()?;
    let d = dir_arg(args);
    let Some(i) = reg.projects.iter().position(|p| p.path == d) else {
        return Err(format!("{d} 不在名单里"));
    };
    let p = reg.projects.remove(i);
    reg.save()?;
    println!("已移出 {}  {}（文件和归档都没动）", p.name, p.path);
    Ok(())
}

fn group(reg: &Registry, all: &[Session]) -> Vec<Vec<usize>> {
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

fn stats_cmd(args: &Args) -> R<()> {
    let reg = Registry::load()?;
    let all = scan();
    let now = now_ms();
    let days: Option<i64> = args.opt("days").and_then(|d| d.parse().ok());
    let since = days.map(|d| now - d * 86_400_000).unwrap_or(0);
    let roots: Vec<String> = if args.flag("all") {
        reg.projects.iter().map(|p| p.path.clone()).collect()
    } else {
        let d = dir_arg(args);
        let pi = reg.find(&d).ok_or_else(|| format!("{d} 不在名单里（或者用 --all）"))?;
        vec![reg.projects[pi].path.clone()]
    };
    let picked: Vec<&Session> = all
        .iter()
        .filter(|s| s.meta.last_ts >= since)
        .filter(|s| {
            reg.find(&s.meta.cwd)
                .is_some_and(|i| roots.contains(&reg.projects[i].path))
        })
        .collect();
    let scope = if args.flag("all") {
        format!("全部 {} 个项目", roots.len())
    } else {
        roots[0].replace(&home().display().to_string(), "~")
    };
    println!(
        "{scope}  {}\n",
        days.map(|d| format!("近 {d} 天")).unwrap_or_else(|| "全部时间".into())
    );
    let row = |cells: [String; 8]| {
        let w = [8usize, 7, 7, 9, 9, 9, 9, 8];
        let mut o = String::new();
        for (i, c) in cells.iter().enumerate() {
            let pad = " ".repeat(w[i].saturating_sub(unicode_width::UnicodeWidthStr::width(c.as_str())));
            if i == 0 {
                o.push_str(&format!("{c}{pad}"));
            } else {
                o.push_str(&format!(" {pad}{c}"));
            }
        }
        println!("{o}");
    };
    row(["客户端", "会话", "消息", "输入", "缓存读", "输出", "合计", "费用"].map(String::from));
    let mut tot = model::Spent::default();
    let (mut ts, mut tm, mut tc, mut cost_all) = (0usize, 0u64, 0u32, 0f64);
    for c in CLIENTS {
        let ss: Vec<&&Session> = picked.iter().filter(|s| s.client == c).collect();
        if ss.is_empty() {
            continue;
        }
        let mut sp = model::Spent::default();
        let mut msgs = 0u64;
        let mut cost = 0f64;
        let mut top = 0usize;
        for s in &ss {
            sp.add(&s.meta.spent);
            msgs += s.meta.msgs as u64;
            cost += s.meta.cost.unwrap_or(0.0);
            tc += s.meta.compactions;
            if s.meta.parent.is_none() {
                top += 1;
            }
        }
        let kids = ss.len() - top;
        row([
            c.label().to_string(),
            if kids > 0 {
                format!("{top}+{kids}")
            } else {
                top.to_string()
            },
            msgs.to_string(),
            human_tokens(sp.input),
            human_tokens(sp.cached),
            human_tokens(sp.output),
            human_tokens(sp.total()),
            if cost > 0.0 {
                format!("${cost:.2}")
            } else {
                "—".into()
            },
        ]);
        tot.add(&sp);
        ts += ss.len();
        tm += msgs;
        cost_all += cost;
    }
    row([
        "合计".to_string(),
        ts.to_string(),
        tm.to_string(),
        human_tokens(tot.input),
        human_tokens(tot.cached),
        human_tokens(tot.output),
        human_tokens(tot.total()),
        if cost_all > 0.0 {
            format!("${cost_all:.2}")
        } else {
            "—".into()
        },
    ]);
    println!("\n会话数里 a+b 表示 a 个主会话、b 个子代理会话；原生压缩共 {tc} 次。");
    println!("token 取自各客户端自己的记录；费用只有 OpenCode 记录，Claude / Codex 不记，teri 也不估算。");
    // daily messages, last 14 days
    let mut per_day: std::collections::HashMap<i64, u32> = std::collections::HashMap::new();
    for s in &picked {
        for (d, n) in &s.meta.days {
            *per_day.entry(*d).or_default() += n;
        }
    }
    let today = local_day(now);
    let row: Vec<u32> = (0..14)
        .rev()
        .map(|i| *per_day.get(&(today - i)).unwrap_or(&0))
        .collect();
    let mx = row.iter().copied().max().unwrap_or(0).max(1);
    let bars: String = row
        .iter()
        .map(|&n| {
            let lv = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
            if n == 0 {
                lv[0]
            } else {
                lv[1 + (n as usize * 7 / mx as usize).min(7)]
            }
        })
        .collect();
    println!("\n近 14 天每天的消息  {bars}  （最多 {mx} 条/天）");
    let mut big: Vec<&&Session> = picked.iter().filter(|s| s.meta.spent.total() > 0).collect();
    big.sort_by_key(|s| std::cmp::Reverse(s.meta.spent.total()));
    if !big.is_empty() {
        println!("\n最耗 token 的会话");
        for s in big.iter().take(5) {
            println!(
                "  {:>8}  {:<8} {}  {}",
                human_tokens(s.meta.spent.total()),
                s.client.key(),
                s.short_id(),
                one_line(&s.title(), 50)
            );
        }
    }
    Ok(())
}

fn project_arg(args: &Args) -> R<String> {
    let reg = Registry::load()?;
    let d = dir_arg(args);
    let pi = reg.find(&d).ok_or_else(|| format!("{d} 不在名单里"))?;
    Ok(reg.projects[pi].path.clone())
}

fn memory_cmd(args: &Args) -> R<()> {
    let project = project_arg(args)?;
    if args.flag("link") {
        let p = memory::link_claude(&project)?;
        println!("已在 {} 里加上 @AGENTS.md（改动前的文件有备份）", p.display());
        return Ok(());
    }
    let st = memory::status(&project);
    let show = |p: &Option<std::path::PathBuf>| {
        p.as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "（没有）".into())
    };
    println!("AGENTS.md  {}  ← Codex、OpenCode 原生读取", show(&st.agents));
    println!("CLAUDE.md  {}  ← Claude Code 原生读取", show(&st.claude));
    println!(
        "Claude 是否读到 AGENTS.md：{}",
        if st.linked {
            "是（CLAUDE.md 里有 @AGENTS.md）"
        } else if st.agents.is_some() {
            "否 —— 运行 teri memory --link"
        } else {
            "—"
        }
    );
    println!(
        "teri 项目简报：{}",
        if st.brief {
            "已写入 AGENTS.md"
        } else {
            "没有 —— 运行 teri brief --write"
        }
    );
    Ok(())
}

fn brief_cmd(args: &Args) -> R<()> {
    let project = project_arg(args)?;
    let all = scan();
    eprintln!("正在用最近的会话提炼简报…");
    let (who, text) = memory::brief(&all, &project)?;
    println!("{text}");
    if args.flag("write") {
        let p = memory::write_brief(&project, &text)?;
        eprintln!(
            "\n已写入 {}（{} 生成，teri 区块；改动前的文件有备份）",
            p.display(),
            who.label()
        );
        let st = memory::status(&project);
        if !st.linked {
            eprintln!("Claude 还读不到 AGENTS.md：运行 teri memory --link");
        }
    }
    Ok(())
}

fn grep_cmd(args: &Args) -> R<()> {
    let q = args.pos.join(" ");
    if q.trim().is_empty() {
        return Err("要给出搜索的词".into());
    }
    let reg = Registry::load()?;
    let all = scan();
    let root = if args.flag("all") {
        None
    } else {
        let d = args.opt("in").map(canon).unwrap_or_else(|| canon("."));
        let pi = reg.find(&d).ok_or_else(|| format!("{d} 不在名单里（或者用 --all）"))?;
        Some(reg.projects[pi].path.clone())
    };
    let which: Vec<usize> = (0..all.len())
        .filter(|&i| {
            let s = &all[i];
            reg.find(&s.meta.cwd)
                .is_some_and(|pi| root.as_ref().is_none_or(|r| *r == reg.projects[pi].path))
        })
        .collect();
    let limit: usize = args.opt("limit").and_then(|n| n.parse().ok()).unwrap_or(50);
    let hits = ops::search(&all, &which, &q, limit);
    if hits.is_empty() {
        println!("没有找到「{q}」");
        return Ok(());
    }
    for h in &hits {
        let s = &all[h.sess];
        let who = match (h.kind.as_str(), h.role.as_str()) {
            ("message", "user") => "你",
            ("message", _) => "答",
            ("tool_call", _) => "调用",
            ("tool_result", _) => "输出",
            _ => "其他",
        };
        println!(
            "{:<8} {}  {:<12} {:<4} {}",
            s.client.key(),
            s.short_id(),
            h.ts.map(|t| ago(t, now_ms())).unwrap_or_default(),
            who,
            h.snippet
        );
    }
    if hits.len() == limit {
        println!("（只显示前 {limit} 条，用 --limit 调整）");
    }
    Ok(())
}

fn ls() -> R<()> {
    let reg = Registry::load()?;
    if reg.projects.is_empty() {
        println!("还没有项目。在项目目录里运行 teri 即可加入。");
        return Ok(());
    }
    let all = scan();
    let g = group(&reg, &all);
    for (p, l) in reg.projects.iter().zip(&g) {
        let pending = l
            .iter()
            .filter(|&&i| !all[i].client.read_only() && matches!(all[i].arch, Arch::Stale | Arch::None))
            .count();
        let last = l.iter().map(|&i| all[i].meta.last_ts).max().unwrap_or(0);
        println!(
            "{:<24} {:>4} 个会话  {:>3} 个待归档  最近 {:<12} {}",
            p.name,
            l.len(),
            pending,
            ago(last, now_ms()),
            p.path
        );
    }
    Ok(())
}

fn sessions(args: &Args) -> R<()> {
    let reg = Registry::load()?;
    let d = dir_arg(args);
    let pi = if args.flag("all") {
        None
    } else {
        Some(reg.find(&d).ok_or_else(|| format!("{d} 不在名单里"))?)
    };
    if args.flag("sort") || args.opt("sort").is_some_and(|v| v != "size") {
        return Err("按占用排序请用 --sort size".into());
    }
    let all = scan();
    if args.opt("sort") == Some("size") {
        let mut sessions: Vec<_> = all
            .iter()
            .filter(|s| pi.is_none_or(|p| reg.find(&s.meta.cwd) == Some(p)))
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.storage_bytes()));
        for s in sessions {
            let prefix = if s.meta.parent.is_some() { "⑂ " } else { "" };
            println!(
                "{:<8} {:<36}  {}  {prefix}{}",
                s.client.key(),
                s.meta.id,
                s.storage_breakdown(),
                one_line(&s.title(), 60)
            );
        }
        return Ok(());
    }
    let selected: Vec<usize> = if let Some(pi) = pi {
        group(&reg, &all).swap_remove(pi)
    } else {
        (0..all.len()).collect()
    };
    let now = now_ms();
    let keys: std::collections::HashSet<String> = all.iter().map(|s| s.key()).collect();
    let parent_key = |s: &Session| {
        s.meta
            .parent
            .as_ref()
            .map(|p| format!("{}:{p}", s.client.key()))
            .filter(|k| keys.contains(k))
    };
    // Index children once. Listing all projects must stay linear in the
    // number of top-level sessions, including histories with no children.
    let mut children: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in all.iter().enumerate() {
        if let Some(key) = parent_key(s) {
            children.entry(key).or_default().push(i);
        }
    }
    let mut order: Vec<(usize, bool)> = vec![];
    for i in selected {
        if parent_key(&all[i]).is_some() {
            continue;
        }
        order.push((i, false));
        if let Some(mut kids) = children.remove(&all[i].key()) {
            kids.sort_by_key(|&j| all[j].meta.first_ts);
            order.extend(kids.into_iter().map(|j| (j, true)));
        }
    }
    for (i, child) in order {
        let s = &all[i];
        let a = if s.client.read_only() {
            "–"
        } else {
            match s.arch {
                Arch::Current => "●",
                Arch::Stale => "◐",
                Arch::None => "○",
                Arch::Only => "◌",
            }
        };
        let ctx = if s.meta.ctx > 0 {
            let w = context::window_for(s.client, s.meta.window, s.meta.max_ctx);
            format!("{:>3}%", s.meta.ctx * 100 / w.max(1))
        } else {
            "    ".into()
        };
        println!(
            "{a} {:<8} {:<36}  {:>4} 条  {ctx}  {:<12} {:>8}  {}",
            s.client.key(),
            s.meta.id,
            s.meta.msgs,
            ago(s.meta.last_ts, now),
            s.storage_label(),
            if !s.has_transcript() {
                format!("[仅索引] {}", one_line(&s.title(), 60))
            } else if child {
                format!("  ⑂ {}", one_line(s.meta.agent.as_deref().unwrap_or("subagent"), 56))
            } else {
                one_line(&s.title(), 60)
            }
        );
    }
    Ok(())
}

/// A session by id or unique id prefix.
fn find_session(args: &Args) -> R<Session> {
    let q = args.pos.first().ok_or("要给出会话 ID（或它的开头几位）")?;
    let all = scan();
    let hits: Vec<&Session> = all.iter().filter(|s| s.meta.id.starts_with(q.as_str())).collect();
    match hits.len() {
        0 => Err(format!("没有找到会话 {q}")),
        1 => Ok(hits[0].clone()),
        n => Err(format!("{q} 匹配到 {n} 个会话，多给几位")),
    }
}

fn ctx_cmd(args: &Args) -> R<()> {
    let s = find_session(args)?;
    let d = context::load(&s)?;
    println!("{}  {}  {}\n", s.client.label(), s.meta.id, s.title());
    for l in context::report(&s, &d) {
        println!("{l}");
    }
    let n = d.compactions().count();
    if n > 0 {
        println!("\n压缩记录");
        for e in d.compactions() {
            println!(
                "  {}  {}",
                e.ts.map(local).unwrap_or_default(),
                parse::compact_mark_text(Some(e.name.as_str()), e.pre_tokens)
            );
        }
    }
    Ok(())
}

fn parse_target_client(raw: &str) -> R<Client> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude" | "cl" => Ok(Client::Claude),
        "codex" | "cx" => Ok(Client::Codex),
        "opencode" | "oc" => Ok(Client::OpenCode),
        "gemini" | "gm" => Ok(Client::Gemini),
        "antigravity" | "agy" | "ag" => Ok(Client::Antigravity),
        other => Err(format!(
            "未知目标客户端 `{other}`（可选 claude / codex / opencode / gemini / antigravity）"
        )),
    }
}

fn handoff_cli_cmd(args: &Args) -> R<()> {
    args.check_options(&[], &[])?;
    let target_raw = args
        .pos
        .get(1)
        .ok_or("用法：teri handoff <会话ID> <codex|claude|opencode|antigravity|gemini>")?;
    let to = parse_target_client(target_raw)?;
    let s = find_session(args)?;
    if !s.has_transcript() {
        return Err("这个会话只有索引，没有可读取的正文".into());
    }
    let reg = Registry::load()?;
    let project = if s.meta.cwd.is_empty() {
        ".".into()
    } else {
        reg.find(&s.meta.cwd)
            .map(|i| reg.projects[i].path.clone())
            .unwrap_or_else(|| s.meta.cwd.clone())
    };
    let title = ops::handoff_title(&s);
    let p = pack::build(&s, &project, Some(to))?;
    if native_handoff::supports(to) && !p.turns.is_empty() {
        let nh = native_handoff::create(to, &project, &title, &p)?;
        let where_str = nh
            .path
            .as_ref()
            .map(|p| format!("，文件 {}", p.display()))
            .unwrap_or_default();
        eprintln!(
            "已原生转为 {} 会话 {}（{} 轮，约 {} token，{}{where_str}）",
            to.label(),
            nh.id,
            nh.turns,
            human_tokens(p.tokens),
            p.coverage()
        );
        let prog = nh.cmd.get_program().to_string_lossy().into_owned();
        let argv: Vec<String> = nh.cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        println!("{prog} {}", argv.join(" "));
        return Ok(());
    }
    let path = pack::write_for(&s, &p, Some(to))?;
    eprintln!(
        "已生成 {} 高保真单文件交接包（约 {} token，{}）",
        to.label(),
        human_tokens(p.tokens),
        p.coverage()
    );
    println!("{}", path.display());
    Ok(())
}

fn pack_cmd(args: &Args) -> R<()> {
    fn project(reg: &Registry, s: &Session) -> String {
        if s.meta.cwd.is_empty() {
            return "(未关联项目)".into();
        }
        reg.find(&s.meta.cwd)
            .map(|i| reg.projects[i].path.clone())
            .unwrap_or_else(|| s.meta.cwd.clone())
    }
    // Keep old scripts working, without exposing a mode selector or invoking a model.
    args.check_options(&["level", "to"], &[])?;
    let target = match args.opt("to") {
        Some(t) => Some(parse_target_client(t)?),
        None => None,
    };
    match args.opt("level") {
        None | Some("1") => {}
        Some("2" | "3") => eprintln!("teri › --level 已停用，将生成默认交接包。"),
        Some(_) => return Err("无效的 --level 参数，请直接使用 teri pack <会话ID>".into()),
    }
    if args.pos.len() > 1 {
        let all = scan();
        let mut list = vec![];
        for q in &args.pos {
            let hits: Vec<&Session> = all.iter().filter(|s| s.meta.id.starts_with(q.as_str())).collect();
            match hits.len() {
                1 => list.push(hits[0].clone()),
                0 => return Err(format!("没有找到会话 {q}")),
                n => return Err(format!("{q} 匹配到 {n} 个会话，多给几位")),
            }
        }
        let reg = Registry::load()?;
        let project = project(&reg, &list[0]);
        let (text, path) = pack::build_merged(&list, &project, target)?;
        eprintln!(
            "合并 {} 个会话，约 {} token",
            list.len(),
            human_tokens(est_tokens(&text))
        );
        println!("{}", path.display());
        return Ok(());
    }
    let s = find_session(args)?;
    let reg = Registry::load()?;
    let project = project(&reg, &s);
    let p = pack::build(&s, &project, target)?;
    let path = pack::write_for(&s, &p, target)?;
    eprintln!(
        "交接包约 {} token（原上下文约 {}）{}",
        human_tokens(p.tokens),
        human_tokens(p.source_tokens),
        if p.redactions > 0 {
            format!("，遮盖 {} 处密钥", p.redactions)
        } else {
            String::new()
        }
    );
    eprintln!("{}", p.coverage());
    println!("{}", path.display());
    Ok(())
}

fn archive_cmd(args: &Args) -> R<()> {
    let reg = Registry::load()?;
    let all = scan();
    let g = group(&reg, &all);
    let only = if args.flag("all") {
        None
    } else {
        let d = dir_arg(args);
        Some(
            reg.find(&d)
                .ok_or_else(|| format!("{d} 不在名单里（用 --all 归档全部项目）"))?,
        )
    };
    let (mut n, mut fail) = (0, 0);
    for (pi, l) in g.iter().enumerate() {
        if only.is_some_and(|o| o != pi) {
            continue;
        }
        for &i in l {
            let s = &all[i];
            if s.client.read_only() || s.path.is_none() || s.arch == Arch::Current {
                continue;
            }
            match archive(s) {
                Ok(true) => n += 1,
                Ok(false) => {}
                Err(e) => {
                    fail += 1;
                    eprintln!("{} {}: {e}", s.client.key(), s.meta.id);
                }
            }
        }
    }
    if !args.flag("quiet") {
        println!(
            "已归档 {n} 个会话{}，归档共 {}",
            if fail > 0 {
                format!("，失败 {fail} 个")
            } else {
                String::new()
            },
            human_size(archive_bytes())
        );
    }
    if fail > 0 {
        return Err("部分会话归档失败".into());
    }
    Ok(())
}
