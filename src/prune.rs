//! Native session budgets exclude teri's own archives and exports.
use crate::model::*;
use crate::ops;
use crate::util::*;
use std::collections::HashSet;

fn parse_size(raw: &str) -> R<u64> {
    let invalid = "大小应为正整数，可带 B、K、M、G、T 单位，例如 512M 或 2G";
    let s = raw.trim();
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let factor = match unit.to_ascii_uppercase().as_str() {
        "" | "B" => 1,
        "K" | "KB" | "KIB" => 1 << 10,
        "M" | "MB" | "MIB" => 1 << 20,
        "G" | "GB" | "GIB" => 1 << 30,
        "T" | "TB" | "TIB" => 1 << 40,
        _ => return Err(invalid.into()),
    };
    n.parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(factor))
        .filter(|&n| n > 0)
        .ok_or_else(|| invalid.into())
}

pub fn usage(reg: &Registry, project: usize, all: &[Session]) -> Vec<String> {
    let mut lines = vec![];
    let mut total = 0;
    let mut archives = 0;
    for c in CLIENTS {
        let mut count = 0;
        let mut bytes = 0;
        for s in all
            .iter()
            .filter(|s| s.client == c && reg.find(&s.meta.cwd) == Some(project))
        {
            archives += s.arch_size;
            if s.path.is_some() {
                count += 1;
                bytes += s.size;
            }
        }
        lines.push(format!(
            "{:<10} {count:>4} 个原生会话   {}",
            c.label(),
            human_size(bytes)
        ));
        total += bytes;
    }
    lines.extend([
        format!(
            "原生合计 {}（含子会话）  当前归档 {}",
            human_size(total),
            human_size(archives)
        ),
        "≈ 表示 OpenCode 消息和内容的估算大小。".into(),
        "会话列表按 b 切换排序，可管理的会话按 d 归档后删除。".into(),
    ]);
    lines
}

struct Plan<'a> {
    total: u64,
    remaining: u64,
    selected: Vec<&'a Session>,
}

fn plan<'a>(
    reg: &Registry,
    project: Option<usize>,
    all: &'a [Session],
    cutoff: Option<i64>,
    cap: Option<u64>,
) -> Plan<'a> {
    let mut live: Vec<_> = all
        .iter()
        // Read-only histories must never cause other clients to lose sessions.
        .filter(|s| !s.client.read_only())
        .filter(|s| s.path.is_some() && reg.find(&s.meta.cwd).is_some_and(|i| project.is_none_or(|p| p == i)))
        .collect();
    let total = live.iter().map(|s| s.size).sum();
    // A parent delete can cascade. Apply the same protection in the preview
    // as at deletion time, including children outside this project's scope.
    let parents: HashSet<&str> = all
        .iter()
        .filter(|s| s.client == Client::OpenCode && s.path.is_some())
        .filter_map(|s| s.meta.parent.as_deref())
        .collect();
    // Count protected sessions towards the limit too. Never remove an undated session.
    live.retain(|s| {
        (s.client != Client::OpenCode || !parents.contains(s.meta.id.as_str()))
            && s.meta.last_ts > 0
            && cutoff.is_none_or(|cut| s.meta.last_ts < cut)
            && (cap.is_none() || s.size > 0)
    });
    live.sort_by_key(|s| (s.meta.last_ts, &s.meta.id, s.client.key()));
    let mut remaining = total;
    let mut selected = vec![];
    for s in live {
        if cap.is_some_and(|max| remaining <= max) {
            break;
        }
        selected.push(s);
        remaining -= s.size;
    }
    Plan {
        total,
        remaining,
        selected,
    }
}

pub fn run(args: &Args) -> R<()> {
    args.check_options(&["days", "max-size"], &["yes", "all"])?;
    if args.pos.len() > 1 || (args.flag("all") && !args.pos.is_empty()) {
        return Err("只能指定一个目录或使用 --all".into());
    }
    let cap = args.opt("max-size").map(parse_size).transpose()?;
    let cutoff = match args.opt("days") {
        Some(raw) => {
            let ms = raw
                .parse::<i64>()
                .ok()
                .filter(|&n| n > 0)
                .and_then(|n| n.checked_mul(86_400_000))
                .ok_or("--days 要是正整数且不能过大")?;
            Some(now_ms() - ms)
        }
        None if cap.is_some() => None,
        None => return Err("请指定 --days N 或 --max-size 2G".into()),
    };
    let reg = Registry::load()?;
    let project = if args.flag("all") {
        None
    } else {
        let d = crate::dir_arg(args);
        Some(reg.find(&d).ok_or_else(|| format!("{d} 不在名单里（或者用 --all）"))?)
    };
    let all = scan();
    let plan = plan(&reg, project, &all, cutoff, cap);
    if let Some(max) = cap {
        println!(
            "{}  原生会话 {}  上限 {}  预计剩余 {}",
            project
                .map(|i| reg.projects[i].path.as_str())
                .unwrap_or("所有已管理项目合计"),
            human_size(plan.total),
            human_size(max),
            human_size(plan.remaining)
        );
        println!("只读会话不计入清理上限。归档另占空间。OpenCode 按消息和内容估算，实际磁盘用量可能不同。");
        if plan.remaining > max {
            println!("受时间条件、缺失时间记录或 OpenCode 子会话限制，无法降至上限。");
        }
    }
    if plan.selected.is_empty() {
        println!("没有需要清理的会话");
        return Ok(());
    }
    let now = now_ms();
    for s in &plan.selected {
        println!(
            "{:<8} {}  {:<12} {:>8}  {}",
            s.client.key(),
            s.short_id(),
            ago(s.meta.last_ts, now),
            human_size(s.size),
            one_line(&s.title(), 50)
        );
    }
    println!(
        "共 {} 个会话，{}。",
        plan.selected.len(),
        human_size(plan.total - plan.remaining)
    );
    if !args.flag("yes") {
        println!("这只是预览。加 --yes 才会执行：每个会话先完整归档并核对，然后从原位置删除；之后可以在 teri 里恢复。");
        return Ok(());
    }
    let mut bad = 0;
    for s in &plan.selected {
        if let Err(e) = ops::delete(s) {
            bad += 1;
            eprintln!("{} {}：{e}", s.client.key(), s.short_id());
        }
    }
    println!("已归档并删除 {} 个", plan.selected.len() - bad);
    if bad > 0 {
        return Err(format!("{bad} 个会话清理失败"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_binary_and_checked() {
        assert_eq!(parse_size("2G").unwrap(), 2 << 30);
        assert_eq!(parse_size("512mib").unwrap(), 512 << 20);
        assert_eq!(parse_size("2048").unwrap(), 2048);
        for invalid in ["-1", "", "0", "1.5GB", "3x", "18446744073709551615T"] {
            assert!(parse_size(invalid).is_err());
        }
    }

    fn session(cwd: &str, ts: i64, size: u64) -> Session {
        Session {
            client: Client::Claude,
            path: Some("log".into()),
            size,
            mtime: 0,
            arch: Arch::None,
            arch_size: 0,
            meta: Meta {
                id: ts.to_string(),
                cwd: cwd.into(),
                last_ts: ts,
                ..Meta::default()
            },
        }
    }

    #[test]
    fn cap_stops_at_limit_and_respects_project_boundaries() {
        let mut reg = Registry::default();
        reg.add("/p");
        reg.add("/p/sub");
        let mut archived = session("/p", 1, 100);
        archived.path = None;
        archived.arch = Arch::Only;
        let all = [
            session("/p", 4, 20),
            session("/p", 2, 8),
            session("/p/sub", 3, 10),
            session("/outside", 1, 90),
            archived,
        ];
        let p = plan(&reg, reg.find("/p"), &all, None, Some(20));
        assert_eq!((p.total, p.remaining, p.selected.len()), (28, 20, 1));
        assert_eq!(p.selected[0].meta.last_ts, 2);
        let p = plan(&reg, None, &all, None, Some(20));
        assert_eq!((p.total, p.remaining, p.selected.len()), (38, 20, 2));
        assert!(plan(&reg, None, &all, None, Some(38)).selected.is_empty());
    }

    #[test]
    fn opencode_parent_is_protected_even_if_child_belongs_to_another_project() {
        let mut reg = Registry::default();
        reg.add("/p");
        let mut parent = session("/p", 1, 50);
        parent.client = Client::OpenCode;
        let mut child = session("/other", 2, 1);
        child.client = Client::OpenCode;
        child.meta.parent = Some(parent.meta.id.clone());
        let all = [parent, child];
        let p = plan(&reg, None, &all, None, Some(10));
        assert_eq!(p.remaining, 50);
        assert!(p.selected.is_empty());
    }

    #[test]
    fn age_and_unknown_dates_are_protected_even_above_cap() {
        let mut reg = Registry::default();
        reg.add("/p");
        let all = [session("/p", 0, 10), session("/p", 1, 20), session("/p", 2, 30)];
        let p = plan(&reg, None, &all, Some(2), Some(5));
        assert_eq!((p.total, p.remaining, p.selected.len()), (60, 40, 1));
        assert_eq!(plan(&reg, None, &all, Some(3), None).selected.len(), 2);
    }
}
