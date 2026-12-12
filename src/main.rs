mod model;
mod opencode;
mod ops;
mod parse;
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
  teri help | version

界面里：↑↓ 选择 · → 进入 · ← 返回 · ⏎ 操作菜单 · Esc 返回/退出 · ? 帮助

数据：~/.local/share/teri（项目名单、索引缓存、archive/ 归档、packs/ 压缩包）
导出：~/teri-exports/<项目>/
环境变量：TERI_HOME、TERI_EXPORT_DIR、TERI_CLAUDE_BIN、TERI_CODEX_BIN、
          TERI_OPENCODE_BIN、TERI_OPENCODE_DB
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
        println!(
            "{a} {:<8} {:<36}  {:>4} 条  {:<12} {:>8}  {}",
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
