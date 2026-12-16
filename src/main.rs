mod context;
mod hook;
mod model;
mod opencode;
mod ops;
mod pack;
mod parse;
mod pins;
mod policy;
mod tui;
mod util;

use model::*;
use util::*;

const USAGE: &str = r#"teri — 本地 Claude Code / Codex / OpenCode 会话管理

  teri                 把当前目录加入管理名单（已在名单里则跳过），打开界面
  teri open            只打开界面，不加入当前目录
  teri add [目录]      加入管理名单
  teri rm [目录]       移出管理名单（不删除任何文件）
  teri ls              列出项目和会话数
  teri sessions [目录] 列出项目下的会话
  teri archive [--all] 归档当前项目（或全部项目）有新内容的会话，适合放进 cron
  teri ctx <会话ID>    上下文分析：用量、构成、压缩记录、能省下的
  teri slim <会话ID>   瘦身：复制出一个大段工具输出换成一行说明的新会话
  teri pack <会话ID> [--level 1|2|3]
                       生成压缩包，打印路径（3 = 调用 claude / codex 写摘要）
  teri help | version

界面里：↑↓ 选择 · → 进入 · ← 返回 · ⏎ 操作菜单 · Esc 返回/退出 · ? 帮助

数据：~/.local/share/teri（项目名单、索引缓存、archive/ 归档、packs/ 压缩包）
导出：~/teri-exports/<项目>/
环境变量：TERI_HOME、TERI_EXPORT_DIR、TERI_CLAUDE_BIN、TERI_CODEX_BIN、
          TERI_OPENCODE_BIN、TERI_OPENCODE_DB、TERI_SUMMARIZER、
          TERI_CLAUDE_WINDOW、TERI_CODEX_WINDOW、TERI_OPENCODE_WINDOW
"#;

fn main() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cmd = argv.first().cloned().unwrap_or_default();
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
        "slim" => find_session(&args).and_then(|s| {
            let (id, path, saved) = ops::slim_copy(&s)?;
            eprintln!("新会话 {id}，省下约 {} token", human_tokens(saved));
            println!("{}", path.display());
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
        if s.meta.user_msgs == 0 && s.arch != Arch::Only {
            continue;
        }
        if let Some(pi) = reg.find(&s.meta.cwd) {
            g[pi].push(i);
        }
    }
    g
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
            .filter(|&&i| matches!(all[i].arch, Arch::Stale | Arch::None))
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
    let Some(pi) = reg.find(&d) else {
        return Err(format!("{d} 不在名单里"));
    };
    let all = scan();
    let g = group(&reg, &all);
    let now = now_ms();
    for &i in &g[pi] {
        let s = &all[i];
        let a = match s.arch {
            Arch::Current => "●",
            Arch::Stale => "◐",
            Arch::None => "○",
            Arch::Only => "◌",
        };
        let ctx = if s.meta.ctx > 0 {
            let w = context::window_for(s.client, s.meta.window, s.meta.max_ctx);
            format!("{:>3}%", s.meta.ctx * 100 / w.max(1))
        } else {
            "   ·".into()
        };
        println!(
            "{a} {:<8} {:<36}  {:>4} 条  {ctx}  {:<12} {:>8}  {}",
            s.client.key(),
            s.meta.id,
            s.meta.msgs,
            ago(s.meta.last_ts, now),
            human_size(s.size),
            one_line(&s.title(), 60)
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
    println!("{} · {} · {}\n", s.client.label(), s.meta.id, s.title());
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

fn pack_cmd(args: &Args) -> R<()> {
    let s = find_session(args)?;
    let lv = match args.opt("level").unwrap_or("1") {
        "2" => pack::Level::State,
        "3" => pack::Level::Ai,
        _ => pack::Level::Brief,
    };
    let reg = Registry::load()?;
    let project = reg
        .find(&s.meta.cwd)
        .map(|i| reg.projects[i].path.clone())
        .unwrap_or_else(|| s.meta.cwd.clone());
    let p = pack::build(&s, &project, lv)?;
    let path = pack::write(&s, &p)?;
    eprintln!(
        "{} · 约 {} token（原上下文约 {}）{}",
        p.level.label(),
        human_tokens(p.tokens),
        human_tokens(p.source_tokens),
        if p.redactions > 0 {
            format!(" · 遮盖 {} 处密钥", p.redactions)
        } else {
            String::new()
        }
    );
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
            if s.path.is_none() || s.arch == Arch::Current {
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
