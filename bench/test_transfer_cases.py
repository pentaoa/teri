"""Offline CLI regressions outside the seven scored handoff fixtures.

Run with TERI_BIN="$HOME/.local/bin/teri" python3 -B bench/test_transfer_cases.py
"""

import json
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
                for _, body, _ in outputs:
                    with self.subTest(source=source):
                        self.assertEqual([v for v in required if v not in body], [], "missing facts")
                        self.assertEqual([v for v in excluded if v in body], [], "unexpected disclosure")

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


@unittest.skipUnless(os.environ.get("TERI_BIN"), "set TERI_BIN to the local teri executable")
class PackCli(unittest.TestCase):
    def setUp(self):
        self.binary = Path(os.environ["TERI_BIN"]).expanduser().resolve(strict=True)
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.cwd = self.home / "project"
        self.cwd.mkdir()
        self.env = dict(HOME=temp.name, TERI_HOME=str(self.home / "data"), PATH=temp.name)
        # Trap both PATH lookups and explicit binary overrides, even on older builds.
        for client in ("claude", "codex", "opencode"):
            stub = self.home / client
            stub.write_text('#!/bin/sh\necho "$0" >> "$HOME/calls"\nexit 1\n')
            stub.chmod(0o700)
            self.env[f"TERI_{client.upper()}_BIN"] = str(stub)
        self.sid = str(uuid.uuid4())
        self.path, self.data = handoff.write_session(self.home, self.cwd, "claude", self.sid, [
            ("user", "Review the tax rules."),
            ("summary", "Discount rounding is half-even."),
            ("user", "Validate invoice Q-931."),
        ])

    def run_pack(self, *args):
        p = subprocess.run([self.binary, "pack", self.sid, *args], cwd=self.cwd, env=self.env,
                           text=True, capture_output=True, timeout=10)
        self.assertFalse((self.home / "calls").exists(), "pack tried to launch a model client")
        return p

    def read_pack(self, *args):
        p = self.run_pack(*args)
        self.assertEqual(p.returncode, 0, p.stderr)
        path, = p.stdout.splitlines()
        return Path(path).read_text(), p.stderr

    def test_default_is_local_and_legacy_options_use_the_same_pack(self):
        body, _ = self.read_pack()
        self.assertIn("Discount rounding is half-even.", body)
        self.assertIn("Validate invoice Q-931.", body)
        for level in ("1", "2", "3"):
            with self.subTest(level=level):
                other, stderr = self.read_pack("--level", level)
                self.assertEqual(other, body)
                if level != "1":
                    self.assertIn("--level", stderr)

    def test_invalid_level_is_rejected(self):
        for args in [("--level", "0"), ("--level", "4"), ("--level=abc",), ("--level",)]:
            with self.subTest(args=args):
                p = self.run_pack(*args)
                self.assertNotEqual(p.returncode, 0)
                self.assertIn("--level", p.stderr)
                self.assertEqual(p.stdout, "")

    def test_pre_compact_saves_the_same_local_pack(self):
        expected, _ = self.read_pack()
        event = dict(session_id=self.sid, transcript_path=str(self.path), cwd=str(self.cwd))
        subprocess.run([self.binary, "hook", "pre-compact", "--client", "claude"],
                       input=handoff.dumps(event), cwd=self.cwd, env=self.env, text=True,
                       capture_output=True, check=True, timeout=10)
        records = (self.home / "data/events.jsonl").read_text().splitlines()
        result = json.loads(records[-1])
        self.assertTrue(result["archived"])
        self.assertEqual(Path(result["pack"]).read_text(), expected)
        self.assertEqual(self.path.read_bytes(), self.data)
        self.assertFalse((self.home / "calls").exists())

    def test_merge_preserves_both_native_summaries_and_recent_turns(self):
        other = str(uuid.uuid4())
        handoff.write_session(self.home, self.cwd, "codex", other, [
            ("user", "Review export formats."),
            ("summary", "Export uses ISO-8859-1."),
            ("user", "Send to the QA queue."),
        ])
        body, _ = self.read_pack(other)
        for fact in ("Discount rounding is half-even.", "Export uses ISO-8859-1.",
                     "Validate invoice Q-931.", "Send to the QA queue."):
            self.assertIn(fact, body)


if __name__ == "__main__":
    unittest.main()
