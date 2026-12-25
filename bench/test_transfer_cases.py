"""Offline CLI regressions outside the seven scored handoff fixtures.

Run with TERI_BIN="$HOME/.local/bin/teri" python3 -B bench/test_transfer_cases.py
"""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest
import uuid
from unittest.mock import patch

import handoff


@unittest.skipUnless(os.environ.get("TERI_BIN"), "set TERI_BIN to the local teri executable")
class TransferCases(unittest.TestCase):
    def check_packs(self, title, events, *, required, excluded=()):
        binary = Path(os.environ["TERI_BIN"]).expanduser().resolve(strict=True)
        # packs() uses a fresh HOME for each source and checks the original bytes.
        with patch.object(handoff, "TITLE", title):
            for source in ("claude", "codex"):
                outputs = handoff.packs(source, title, events, {"test": binary}, False)
                for _, level, body, _ in outputs:
                    with self.subTest(source=source, level=level):
                        self.assertEqual([v for v in required if v not in body], [], "missing facts")
                        self.assertEqual([v for v in excluded if v in body], [], "unexpected disclosure")

    def test_summary_cache_is_scoped_to_current_inputs(self):
        # A tiny local stand-in records inputs. It cannot run a model.
        binary = Path(os.environ["TERI_BIN"]).expanduser().resolve(strict=True)
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            store = home / "data"
            cwd = home / "project"
            cwd.mkdir()
            stub = home / "stub"
            stub.write_text('#!/bin/sh\ncat > "$HOME/input"\necho call >> "$HOME/calls"\n'
                            'echo "Synthetic summary about the migrated conversation password=synthetic123456789"\n')
            stub.chmod(0o700)
            env = dict(HOME=tmp, TERI_HOME=str(store), PATH=os.defpath, TERI_SUMMARIZER="claude",
                       TERI_CLAUDE_BIN=str(stub))
            sid = str(uuid.uuid4())
            path = home / ".claude" / "projects" / "bench" / f"{sid}.jsonl"
            path.parent.mkdir(parents=True)
            path.write_text("".join(
                handoff.dumps(dict(timestamp=handoff.STAMP, sessionId=sid, cwd=str(cwd), **row)) + "\n"
                for row in handoff.records("claude", sid, str(cwd), [("user", "task-alpha")])))

            def pack(count):
                output = subprocess.check_output([binary, "pack", sid, "--level", "3"], cwd=cwd,
                                                 env=env, text=True, stderr=subprocess.PIPE, timeout=10)
                self.assertEqual(len((home / "calls").read_text().splitlines()), count)
                self.assertIn("Synthetic summary", Path(output.strip()).read_text())
                return output

            self.assertNotEqual(pack(1), pack(1))
            cached, = (store / "summaries").glob("*.md")
            self.assertNotIn("synthetic123456789", cached.read_text())
            mtime = path.stat().st_mtime + 2
            path.write_text(path.read_text().replace("task-alpha", "task-bravo"))
            os.utime(path, (mtime, mtime))
            pack(2)
            self.assertIn("task-bravo", (home / "input").read_text())
            (store / "compact-prompt.md").write_text("Summarize the decisions.")
            pack(3)
            pin = dict(fp="test", role="user", ts=None, text="pinned rule", at=0)
            (store / "pins.json").write_text(handoff.dumps({f"claude:{sid}": [pin]}))
            pack(4)
            self.assertIn("pinned rule", (home / "input").read_text())
            pack(4)

    def test_two_corrections_before_lossy_summary(self):
        # The first correction is far from both ends of a single user request.
        notes = "\n".join(f"核对发票 {i} 的月份和含税金额。" for i in range(120))
        request = (
            f"{notes}\n更正，发票文件改用 gb18030-2022。\n"
            f"{notes}\n不要动已锁定的账期 EOM-JAN-17。"
        )
        self.check_packs("财务对账单导出", [
            ("user", "把发票导出给财务。"),
            ("assistant", "要用什么编码？"),
            ("user", "暂用 UTF-8。"),
            ("assistant", "好的，准备核对数据。"),
            ("user", request),
            ("summary", "已写完导出流程，准备审核。"),
            ("user", "可以开始检查了。"),
        ], required=["gb18030-2022", "EOM-JAN-17"])

    def test_results_and_constraints_across_opaque_compaction(self):
        self.check_packs("Parcel routing validation", [
            ("user", "Validate the routing rules with the previous export."),
            ("summary", "Routing validation in progress."),
            ("user", "Run against the station list in depots-2026.csv."),
            ("success", "parcel address: PRIVATE_STREET_73\n"
                        "23 passed in 0.9s\nscore: 70 password=NO_METRIC_DISCLOSURE"),
            ("summary", ""),
            ("error", "Exit code: 1\nRouting table mismatch for parcel ZP-821."),
            ("user", "Which routes need review?"),
        ], required=["depots-2026.csv", "23 passed", "ZP-821"],
           excluded=["NO_METRIC_DISCLOSURE", "PRIVATE_STREET_73"])

    def test_untitled_session_cannot_leak_a_shortened_secret_in_the_header(self):
        self.check_packs("", [
            ("user", "X" * 103 + "password=PARTIALSECRETTEST"),
            ("assistant", "Continuing the task."),
        ], required=["[REDACTED:assignment]", "Continuing the task."], excluded=["PARTIAL"])

    def test_credential_spanning_tail_boundary(self):
        # A head/tail cut can separate the assignment label from the secret.
        secret_suffix = "PRIVATE37SUFFIX"
        log = ("log events: updated\n" * 8000
               + "password=" + "X" * 24 + secret_suffix + "\n"
               + "log event\n" * 49)
        self.check_packs("Deployment investigation", [
            ("user", "Investigate deploy DPL-913. Log follows.\n" + log),
            ("assistant", "No service restart was observed."),
        ], required=["DPL-913", "No service restart"], excluded=[secret_suffix])


if __name__ == "__main__":
    unittest.main()
