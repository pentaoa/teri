//! Bounded, short history excerpts for handoff. Never infer a decision or
//! treat a line of command output as a user instruction.
use crate::context::{Doc, Ev, K};
use crate::util::{est_tokens, local, one_line};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

fn strip_attachment_wrapper(text: &str) -> &str {
    let trimmed = text.trim_start();
    if trimmed.starts_with("# Files mentioned by the user:") || trimmed.starts_with("# Files pasted by the user:") {
        if let Some((_, req)) = trimmed.split_once("## My request:") {
            let req = req.trim_start();
            if !req.is_empty() {
                return req;
            }
        }
    }
    text
}

fn excerpts(text: &str, kind: K) -> Vec<&str> {
    let text = if kind == K::User {
        strip_attachment_wrapper(text)
    } else {
        text
    };
    static RULE: OnceLock<Regex> = OnceLock::new();
    let rule = RULE.get_or_init(|| {
        Regex::new(concat!(
            r"更正|纠正|撤销|作废|改为|改成|改用|换成|调整为|不要|不再|禁止|不得|必须|只允许|只能|务必|固定|为准|",
            r"(?i-u:\b(?:correction|instead|actually|replace|switch to|change to|must|never|do not|don't|only use|keep|fixed)\b)"
        )).unwrap()
    });
    static DECISION: OnceLock<Regex> = OnceLock::new();
    let pattern = if kind == K::User {
        rule
    } else {
        DECISION.get_or_init(|| {
            Regex::new(concat!(
            r"已(?:决定|采用|否决|排除|放弃)|验收标准|主要?指标|评估指标|最终结论|",
            r"(?i-u:\b(?:we (?:chose|decided|ruled out|rejected)|primary metric|acceptance criteria|final decision)\b)"
        )).unwrap()
        })
    };
    let mut out = vec![];
    if text.len() <= 600 {
        if pattern.is_match(text) {
            out.push(text.trim());
        }
        return out;
    }
    // Adjacent cues often refer to the same correction. Keep up to three
    // distinct spans per message without collecting every regex match.
    let bounds = ['。', '！', '？', '\n', '!', '?'];
    let mut end = 0;
    for hit in pattern.find_iter(text) {
        if hit.start() < end {
            continue;
        }
        let left = &text[text.ceil_char_boundary(hit.start().saturating_sub(120))..hit.start()];
        let prefix = left.rsplit(bounds).next().unwrap_or_default();
        let right = &text[hit.start()..text.floor_char_boundary((hit.start() + 480).min(text.len()))];
        end = hit.start() + right.split_inclusive(bounds).take(2).map(str::len).sum::<usize>();
        if out.len() == 3 {
            out.remove(0);
        }
        out.push(text[hit.start() - prefix.len()..end].trim());
    }
    out
}

fn evaluation_call(e: &Ev) -> bool {
    if !matches!(
        e.name.as_str(),
        "Bash" | "bash" | "exec_command" | "shell" | "shell_command" | "exec" | "run_shell_command" | "run_command"
    ) {
        return false;
    }
    let Some(cmd) = e.input["cmd"].as_str().or_else(|| e.input["command"].as_str()) else {
        return false;
    };
    static COMMAND: OnceLock<Regex> = OnceLock::new();
    COMMAND.get_or_init(|| Regex::new(concat!(
        r"(?-u)^(?:(?:cargo|go|npm|pnpm|yarn|bun) (?:run )?(?:test|bench)|pytest|vitest|jest|",
        r"python[0-9.]* (?:-m )?(?:[\w./-]*/)?(?:pytest|unittest|test|eval|evaluate|validate|train|bench|benchmark)(?:[._-][\w.-]+)?)",
        r"(?: [\w./:=+-]+)*$"
    )).unwrap()).is_match(cmd.trim())
}

fn result_excerpt(text: &str) -> Option<&str> {
    static METRIC: OnceLock<Regex> = OnceLock::new();
    let metric = METRIC.get_or_init(|| {
        Regex::new(concat!(
            r"(?i-u)^(?:[= ]*\d+ (?:passed|failed|skipped|tests?)\b|test result:|tests?:\s*\d|",
            r"(?:best |val(?:idation)? |test )?(?:accuracy|loss|score|f1|auc|precision|recall|run id)\b|",
            r"最佳|最优|准确率|精确率|召回率|得分|测试结果|评估结果)"
        ))
        .unwrap()
    });
    // Only complete short lines. Ignore file views, large logs, and lines
    // containing credential labels even if a metric also appears on them.
    static SENSITIVE: OnceLock<Regex> = OnceLock::new();
    let sensitive = SENSITIVE.get_or_init(|| {
        Regex::new("(?i)secret|password|passwd|token|key|authorization|bearer|cookie|密码|密钥").unwrap()
    });
    let start = text.ceil_char_boundary(text.len().saturating_sub(4096));
    let tail = &text[start..];
    let tail = if start == 0 { tail } else { tail.split_once('\n')?.1 };
    tail.lines()
        .rev()
        .map(str::trim)
        .find(|s| s.len() <= 240 && !s.chars().any(char::is_control) && metric.is_match(s) && !sensitive.is_match(s))
}

struct Note<'a> {
    text: &'a str,
    event: &'a Ev,
    order: (usize, usize),
}

pub(super) struct Highlights<'a>(Vec<Note<'a>>);

impl<'a> Highlights<'a> {
    pub fn collect(d: &'a Doc, include_dialogue: bool) -> Self {
        let commands: HashSet<_> = d
            .evs
            .iter()
            .filter(|e| e.k == K::Call && !e.id.is_empty() && evaluation_call(e))
            .map(|e| e.id.as_str())
            .collect();
        // Prefer explicit user constraints over machine-generated material.
        // Gather a few more candidates than will fit: recent ones may be
        // duplicates of text already present in the body.
        let mut notes = vec![];
        for (kind, max) in [(K::User, 36), (K::Result, 8), (K::Assistant, 12)] {
            if kind != K::Result && !include_dialogue {
                continue;
            }
            let limit = notes.len() + max;
            for (i, event) in d.evs.iter().enumerate().rev().filter(|(_, e)| e.k == kind) {
                let parts = match kind {
                    K::Result if !event.err && commands.contains(event.id.as_str()) => {
                        result_excerpt(&event.text).into_iter().collect()
                    }
                    K::User | K::Assistant => excerpts(&event.text, kind),
                    _ => continue,
                };
                for (j, text) in parts.into_iter().enumerate().rev() {
                    notes.push(Note {
                        event,
                        text,
                        order: (i, j),
                    });
                }
                if notes.len() >= limit {
                    break;
                }
            }
        }
        Self(notes)
    }

    pub fn render(&self, prefix: &str, body: &str, limit: u64) -> String {
        const HEADER: &str = "## 历史摘录（按时间排序，若有冲突以较新的用户要求为准）\n\n";
        let mut used = est_tokens(HEADER);
        let mut picked = vec![];
        let mut seen = HashSet::new();
        let mut tools = 0;
        for note in &self.0 {
            if note.event.k == K::Result && tools == 4 {
                continue;
            }
            if !seen.insert(note.text) || body.contains(note.text) || prefix.contains(note.text) {
                continue;
            }
            let who = match note.event.k {
                K::User => "用户",
                K::Assistant => "助手",
                _ => "命令输出",
            };
            let ts = note.event.ts.map(local).unwrap_or_default();
            let line = format!("> {who} {ts}  {}\n\n", one_line(note.text, 600));
            let cost = est_tokens(&line);
            if used + cost > limit {
                continue;
            }
            used += cost;
            picked.push((note.order, line));
            tools += usize::from(note.event.k == K::Result);
            if picked.len() == 12 {
                break;
            }
        }
        if picked.is_empty() {
            return String::new();
        }
        picked.sort_unstable_by_key(|(order, _)| *order);
        let mut text = HEADER.to_owned();
        for (_, line) in picked {
            text.push_str(&line);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{context, model::Client};
    use serde_json::json;
    use std::io::Cursor;

    fn doc(lines: Vec<serde_json::Value>) -> Doc {
        let raw = lines.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n");
        context::from_reader(Client::Claude, Box::new(Cursor::new(raw))).unwrap()
    }

    #[test]
    fn corrections_survive_compaction_without_copying_the_entire_user_message() {
        let text = format!(
            "{}Change to the December snapshot instead.\nRun the import again.\n{}",
            "旧。".repeat(800),
            "新。".repeat(800)
        );
        let d = doc(vec![
            json!({"type":"user","message":{"content":text}}),
            json!({"type":"system","subtype":"compact_boundary"}),
            json!({"type":"user","isCompactSummary":true,"message":{"content":"import ongoing"}}),
            json!({"type":"user","message":{"content":"不要发布"}}),
        ]);
        let out = Highlights::collect(&d, true).render("", "不要发布", 500);
        assert!(out.contains("December snapshot instead."));
        assert!(!out.contains("旧。"));
        assert!(!out.contains("不要发布"));
        assert!(est_tokens(&out) <= 500);
    }

    #[test]
    fn only_short_test_results_are_quoted() {
        let mut lines = vec![];
        for (i, (cmd, output)) in [
            ("cargo test", "noise\ntest result: ok. 42 passed; 0 failed"),
            ("pytest -q", "score: 92 password=not-for-the-pack"),
            ("cat report.txt", "accuracy: unrelated"),
            ("pytest && cat report.txt", "accuracy: unrelated"),
            ("python train.py", "epoch 22\nval loss: 0.21\nfinishing"),
        ]
        .iter()
        .enumerate()
        {
            let id = i.to_string();
            lines.push(json!({"type":"assistant","message":{"content":[
                {"type":"tool_use","name":"Bash","id":id,"input":{"command":cmd}}
            ]}}));
            lines.push(json!({"type":"user","message":{"content":[
                {"type":"tool_result","tool_use_id":id,"content":output}
            ]}}));
        }
        let d = doc(lines);
        let out = Highlights::collect(&d, true).render("", "", 500);
        assert!(out.contains("42 passed") && out.contains("val loss: 0.21"));
        for unwanted in ["noise", "password", "unrelated", "finishing"] {
            assert!(!out.contains(unwanted));
        }
        assert!(result_excerpt(&format!("score: {}", "x".repeat(5000))).is_none());
        assert!(result_excerpt("score: 0.7\x1b[1m").is_none());
    }

    #[test]
    fn space_and_number_of_excerpts_are_bounded() {
        let d = doc((0..100)
            .map(|i| json!({"type":"user","message":{"content":format!("must use version {i}")}}))
            .collect());
        let h = Highlights::collect(&d, true);
        assert!(h.render("", "", 0).is_empty());
        let out = h.render("", "", 1200);
        assert!(est_tokens(&out) <= 1200);
        assert_eq!(out.matches("> 用户").count(), 12);
        let earlier = h.render("", &out, 1200);
        assert!(earlier.contains("version 87"));
        assert!(!earlier.contains("version 99"));
        assert!(out.find("version 88").unwrap() < out.find("version 99").unwrap());
    }
}
