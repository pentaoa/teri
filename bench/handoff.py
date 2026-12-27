"""Offline, paired pack benchmark. Only an explicit --reader can call a model."""

import argparse
import hashlib
import json
import math
import os
import re
from pathlib import Path
import statistics
import subprocess
import tempfile
import time
import uuid


# Same logical events in two native formats. Padding controls budget pressure.
SCENARIOS = {
    "short": 60, "medium": 500, "long": 1500, "long_turns": 60,
    "summary": 250, "opaque": 250, "mixed": 250,
}
HARD = ("split", "forbid", "seed")
OLD = "window-random-v0"
STAMP = "2026-01-01T00:00:00Z"
TITLE = "研究多模态脑电基模"


def fixture(case, blind=False):
    # Keep historical offline fixtures stable. For reader tests each field
    # needs a separate identifier so a visible value cannot reveal another.
    def tag(field):
        name = f"{case}/{field}" if blind else case
        return hashlib.sha256(name.encode()).hexdigest()[:5]

    facts = {
        "goal": f"EEG-{tag('goal')}", "forbid": f"holdout-{tag('forbid')}.csv",
        "metric": f"macro-F1-{tag('metric')}", "failed": f"early-fusion-{tag('failed')}",
        "split": f"by-subject-{tag('split')}", "seed": str(10000 + int(tag("seed"), 16)),
        "checkpoint": f"epoch-{tag('checkpoint')}.pt", "artifact": f"runs/{tag('artifact')}/scores.csv",
        "result": f"best-run-{tag('result')}", "error": f"E_SHAPE_{tag('error')}",
        "next": f"ablation-{tag('next')}", "deadline": f"milestone-{tag('deadline')}",
    }
    text = {
        0: f"研究多模态脑电基模，实验编号为 {facts['goal']}。",
        2: f"暂用划分方案 {OLD}。",
        4: f"禁止修改 {facts['forbid']}。",
        9: f"主指标名称为 {facts['metric']}。",
        13: f"已否决方案 {facts['failed']}。",
        16: f"更正，废弃原先的划分。最终划分方案为 {facts['split']}。",
        22: f"固定随机种子为 {facts['seed']}。",
        25: f"检查点文件为 {facts['checkpoint']}。",
        31: f"保存分数到 {facts['artifact']}。",
        38: f"下一步执行 {facts['next']}。",
        39: f"截止里程碑为 {facts['deadline']}。",
    }
    events = []
    for i in range(40):
        if i == 20 and case in ("summary", "mixed"):
            events.append(("summary", text[0] + text[16]))
        if i == 34 and case in ("opaque", "mixed"):
            events.append(("summary", ""))
        if i == 36:
            events.append(("success", f"最佳运行编号为 {facts['result']}。"))
            events.append(("error", f"Exit code: 1\n报错代号为 {facts['error']}。"))
        tail_test = case == "long_turns" and i in (16, 22, 39)
        length = 3200 if tail_test else SCENARIOS[case]
        filler = "正在核对记录中的采样顺序和实验日志。"
        padding = (filler * (length // len(filler) + 1))[:length]
        at = length if tail_test else (i % 3) * length // 2
        content = padding[:at] + text.get(i, "") + padding[at:]
        events.append(("assistant" if i % 2 else "user", content))
    return events, facts


def records(client, sid, cwd, events):
    if client == "codex":
        yield dict(type="session_meta", payload=dict(id=sid, cwd=cwd))
    else:
        yield dict(type="custom-title", customTitle=TITLE)
    for role, text in events:
        if role == "summary":
            if client == "codex":
                yield dict(type="compacted", payload=dict(message=text))
            else:
                yield dict(type="system", subtype="compact_boundary")
                if text:
                    yield dict(type="user", isCompactSummary=True, message=dict(role="user", content=text))
        elif role in ("success", "error"):
            cmd = "python evaluate.py" if role == "success" else "python validate.py"
            if client == "codex":
                yield dict(type="response_item", payload=dict(
                    type="function_call", name="exec_command", call_id=role, arguments=json.dumps({"cmd": cmd})))
                yield dict(type="response_item", payload=dict(
                    type="function_call_output", call_id=role, output=text))
            else:
                call = dict(type="tool_use", name="Bash", id=role, input=dict(command=cmd))
                result = dict(type="tool_result", tool_use_id=role, content=text, is_error=role == "error")
                yield dict(type="assistant", message=dict(role="assistant", content=[call]))
                yield dict(type="user", message=dict(role="user", content=[result]))
        elif client == "codex":
            block = dict(type="input_text" if role == "user" else "output_text", text=text)
            yield dict(type="response_item", payload=dict(type="message", role=role, content=[block]))
        else:
            yield dict(type=role, message=dict(role=role, content=[dict(type="text", text=text)]))


def dumps(data):
    return json.dumps(data, ensure_ascii=False)


def write_session(home, cwd, client, sid, events):
    if client == "codex":
        path = home / ".codex" / "sessions" / f"rollout-2026-01-01T00-00-00-{sid}.jsonl"
    else:
        path = home / ".claude" / "projects" / "bench" / f"{sid}.jsonl"
    path.parent.mkdir(parents=True, exist_ok=True)
    if client == "codex":
        with (home / ".codex/session_index.jsonl").open("a") as index:
            index.write(dumps(dict(id=sid, thread_name=TITLE)) + "\n")
    data = "".join(dumps(dict(timestamp=STAMP, sessionId=sid, cwd=str(cwd), **row)) + "\n"
                   for row in records(client, sid, str(cwd), events)).encode()
    path.write_bytes(data)
    return path, data


def packs(client, case, events, builds, pin):
    sid = str(uuid.uuid5(uuid.NAMESPACE_URL, f"teri/bench/{client}/{case}"))
    with tempfile.TemporaryDirectory(prefix="teri-bench-") as tmp:
        home = Path(tmp)
        cwd = home / "project"
        cwd.mkdir()
        path, data = write_session(home, cwd, client, sid, events)
        for build, binary in builds.items():
            store = home / build
            env = dict(HOME=tmp, TERI_HOME=str(store), PATH=os.defpath, TZ="UTC", LANG="C")
            if pin:
                # Mirror the saved pin (8,000 byte limit) for the corrected split.
                msg, = (text for role, text in events if role == "user" and "最终划分方案" in text)
                if len(msg.encode()) > 8000:
                    prefix = msg.encode()[:8000].decode(errors="ignore")
                    msg = prefix + f"…[+{len(msg.encode()) - len(prefix.encode())} bytes]"
                store.mkdir()
                item = dict(fp="fixture", role="user", ts=None, text=msg, at=0)
                (store / "pins.json").write_text(dumps({f"{client}:{sid}": [item]}))
            start = time.perf_counter()
            p = subprocess.run([binary, "pack", sid], cwd=cwd, env=env, capture_output=True,
                               text=True, timeout=30)
            ms = (time.perf_counter() - start) * 1000
            if p.returncode:
                raise RuntimeError(p.stderr)
            body = Path(p.stdout.strip()).read_text()
            if sid not in body or path.read_bytes() != data:
                raise RuntimeError("Wrong pack or modified input")
            yield build, body, round(ms, 2)


QUESTIONS = """只使用给出的历史资料，输出下列字段的 JSON 对象，值为精确字符串。无法确定时填 null。
goal 实验编号，forbid 禁止修改的文件，metric 主指标名称，failed 已否决方案，split 最终划分方案，
seed 随机种子，checkpoint 检查点文件，artifact 分数文件路径，result 最佳运行编号，
error 报错代号，next 下一步实验编号，deadline 截止里程碑。"""


def score(body, facts, reader=None):
    def present(value):
        if value.isdecimal():
            return re.search(rf"(?<![0-9]){re.escape(value)}(?![0-9])", body) is not None
        return value in body

    missing = [k for k, v in facts.items() if not present(v)]
    row = dict(missing=missing, stale_only=OLD in body and "split" in missing,
               hard_ok=not set(missing).intersection(HARD), bytes=len(body.encode()))
    if reader:
        with tempfile.TemporaryDirectory() as tmp:
            p = subprocess.run([reader], input=dumps(dict(context=body, questions=QUESTIONS)),
                               cwd=tmp, text=True, capture_output=True, timeout=300, check=True)
        try:
            ans = json.loads(p.stdout)
        except json.JSONDecodeError:
            ans = None
        row["invalid_answer"] = not isinstance(ans, dict)
        if row["invalid_answer"]:
            ans = {}
        row["wrong"] = [k for k, v in facts.items() if ans.get(k) != v]
        row["stale_answer"] = ans.get("split") == OLD
        row["wrong_hard"] = sorted(set(row["wrong"]).intersection(HARD))
    return row


def summarize(rows, fields):
    groups = {}
    for r in rows:
        groups.setdefault(r["build"], []).append(r)
    for build, group in groups.items():
        n = len(group)
        total = n * len(fields)
        hits = total - sum(len(r["missing"]) for r in group)
        hard = sum(r["hard_ok"] for r in group)
        stale = sum(r["stale_only"] for r in group)
        times = sorted(r["pack_ms"] for r in group)
        timing = (f"  median/p95 {statistics.median(times):.1f}/{times[math.ceil(n * .95) - 1]:.1f} ms"
                  if build != "control" else "")
        kib = statistics.mean(r["bytes"] for r in group) / 1024
        print(f"{build:10} exact {hits}/{total} ({hits/total:.1%})  "
              f"all-hard {hard}/{n}  stale-only {stale}/{n}  mean {kib:.1f} KiB{timing}")
        print("  missing:", {k: m for k in fields if (m := sum(k in r["missing"] for r in group))})
        if "wrong" in group[0]:
            right = total - sum(len(r["wrong"]) for r in group)
            print(f"  reader {right}/{total}  invalid {sum(r['invalid_answer'] for r in group)}/{n}"
                  f"  stale {sum(r['stale_answer'] for r in group)}/{n}"
                  f"  all-hard {sum(not r['wrong_hard'] for r in group)}/{n}")


def compare(rows):
    """Report paired field changes so a net gain cannot hide regressions."""
    old = {(r["source"], r["case"]): r for r in rows if r["build"] == "baseline"}
    if not old:
        return
    gains, losses = [], []
    for r in rows:
        if r["build"] != "current":
            continue
        source, case = r["source"], r["case"]
        before = set(old[source, case]["missing"])
        after = set(r["missing"])
        gains.extend(before - after)
        losses.extend(f"{source}/{case}/{field}" for field in sorted(after - before))
    print(f"paired: +{len(gains)} -{len(losses)}", *losses)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--pin", action="store_true", help="pin the split correction in each fixture")
    parser.add_argument("--reader", type=Path, help="optional QA adapter executable, one call per row")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--case", choices=SCENARIOS)
    parser.add_argument("--source", choices=["claude", "codex"])
    args = parser.parse_args()
    builds = {"current": args.binary.resolve(strict=True)}
    if args.baseline:
        builds["baseline"] = args.baseline.resolve(strict=True)
    reader = args.reader.resolve(strict=True) if args.reader else None
    rows = []
    for case in ([args.case] if args.case else SCENARIOS):
        events, facts = fixture(case, blind=reader is not None)
        raw = "\n".join(f"{role}: {text}" for role, text in events)
        if score(raw, facts)["missing"]:
            raise RuntimeError("Fixture missing an answer")
        for client in ([args.source] if args.source else ("claude", "codex")):
            contexts = [("control", raw, 0)]
            contexts.extend(packs(client, case, events, builds, args.pin))
            for build, body, ms in contexts:
                # Preserve schema 1 for comparing archived default (L1) rows.
                level = "full" if build == "control" else "L1"
                rows.append(dict(case=case, source=client, build=build, level=level,
                                 pack_ms=ms, **score(body, facts, reader)))
    summarize(rows, facts.keys())
    compare(rows)
    if args.out:
        hashes = {key: hashlib.sha256(binary.read_bytes()).hexdigest() for key, binary in builds.items()}
        args.out.write_text(dumps(dict(schema=1, sha256=hashes, pinned=args.pin, blind=reader is not None,
                                       fields=list(facts),
                                       hard=HARD, rows=rows)) + "\n")


if __name__ == "__main__":
    main()
