"""Offline recording, handoff and read-only checks for Gemini CLI and Antigravity."""

import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import unittest
import uuid

import handoff


def jsonl(path, *records):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(v, ensure_ascii=False) + "\n" for v in records))


@unittest.skipUnless(os.environ.get("TERI_BIN"), "set TERI_BIN to the local teri executable")
class GoogleClients(unittest.TestCase):
    def setUp(self):
        self.binary = Path(os.environ["TERI_BIN"]).expanduser().resolve(strict=True)
        temp = tempfile.TemporaryDirectory(prefix="teri #?% ")
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.cwd = self.home / "项目 A+B"
        self.cwd.mkdir()
        self.env = dict(HOME=str(self.home), TERI_HOME=str(self.home / "data"), PATH=str(self.home))
        self.gemini = self.home / ".gemini"
        self.agy = self.gemini / "antigravity-cli"
        self.gid, self.aid, self.index = (str(uuid.uuid4()) for _ in range(3))
        self.cli("add")
        self.chat = self.gemini / "tmp/demo/chats/session-demo.jsonl"
        jsonl(self.chat,
              dict(sessionId=self.gid, summary="Gemini 分组方案"),
              dict(type="user", id="a", content=[dict(text="只用受试者编号分组")]),
              dict(type="gemini", id="b", content="已划分验证集"),
              dict(type="user", id="c", content="obsolete-prompt"),
              {"$rewindTo": "c"})
        (self.chat.parents[1] / ".project_root").write_text(str(self.cwd))
        self.log = self.agy / "brain" / self.aid / ".system_generated/logs/transcript_full.jsonl"
        jsonl(self.log,
              dict(type="USER_INPUT", created_at="2026-03-19T04:35:00Z", step_index=0,
                   content="<USER_REQUEST>请检查脑电基模</USER_REQUEST>private-metadata"),
              dict(type="PLANNER_RESPONSE", created_at="2026-03-19T04:36:00Z", step_index=1,
                   model="test", content="复核完毕", thinking="private-thought",
                   tool_calls=[dict(name="run_command", args=dict(CommandLine='"cargo test --test check_eeg"')),
                               dict(name="run_command", args=dict(CommandLine="git status"))]),
              dict(type="GENERIC", source="MODEL", content="test result: ok. 9 passed"),
              dict(type="ERROR_MESSAGE", source="SYSTEM", error="example-stderr"))
        with self.log.open("a") as f:
            f.write('{"type":')
        simple = self.log.with_name("transcript.jsonl")
        jsonl(simple, dict(type="USER_INPUT", content="truncated-version"))
        os.utime(simple, (0, 0))
        (self.agy / "conversations").mkdir()
        (self.agy / "conversations" / (self.index + ".pb")).write_bytes(b"private-binary" * 256)
        db = sqlite3.connect(self.agy / "conversation_summaries.db")
        db.execute("PRAGMA journal_mode=WAL")
        db.execute("CREATE TABLE conversation_summaries(conversation_id TEXT, title TEXT, workspace_uris TEXT,"
                   "preview TEXT, last_modified_time DATETIME)")
        db.executemany("INSERT INTO conversation_summaries VALUES(?,?,?,?,?)", [
            (sid, title, json.dumps([self.cwd.as_uri()]), "private-preview", "2026-03-19 04:37:00.054860331+00:00")
            for sid, title in [(self.aid, "脑电研究"), (self.index, "只有索引")]])
        db.commit()
        db.close()
        self.before = self.snapshot()

    def snapshot(self):
        return {f: (f.read_bytes(), f.stat().st_mtime_ns) for f in self.gemini.rglob("*") if f.is_file()}

    def cli(self, *args, ok=True):
        result = subprocess.run([self.binary, *args], cwd=self.cwd, env=self.env,
                                capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode == 0, ok, (args, result.stdout, result.stderr))
        return result.stdout if ok else result.stderr

    def test_list_search_and_pack(self):
        listing = self.cli("sessions")
        for word in ["脑电研究", "Gemini 分组方案", "[仅索引] 只有索引", self.gid, self.aid, self.index]:
            self.assertEqual(listing.count(word), 1, listing)
        self.assertIn(self.index, self.cli("sessions", "--sort", "size"))
        for word in ["check_eeg", "git status", "9 passed", "example-stderr", "复核完毕", "受试者编号"]:
            self.assertNotIn("没有找到", self.cli("grep", word))
        for word in ["private-", "obsolete-prompt", "truncated-version"]:
            self.assertIn("没有找到", self.cli("grep", word))
        body = Path(self.cli("pack", self.gid, self.aid).strip()).read_text()
        for word in ["脑电研究", "Gemini 分组方案", "受试者编号", "已划分验证集", "请检查脑电基模", "复核完毕"]:
            self.assertIn(word, body)
        for word in ["private-", "obsolete-prompt", "truncated-version"]:
            self.assertNotIn(word, body)
        self.assertIn("正文", self.cli("pack", self.index, ok=False))
        self.cli("pack", self.gid, self.index, ok=False)
        self.assertEqual(self.snapshot(), self.before)

    def test_handoff_facts_against_shared_offline_scenarios(self):
        # Use the same 12 checks as bench/handoff.py. Omit fixtures requiring
        # provider-specific compaction records that these CLI logs don't have.
        for case in ("short", "medium", "long", "long_turns"):
            events, facts = handoff.fixture(case)
            gem = [dict(sessionId=self.gid, summary=handoff.TITLE)]
            ag = []
            for i, (role, text) in enumerate(events):
                if role in ("success", "error"):
                    cmd = "python evaluate.py" if role == "success" else "python validate.py"
                    call = dict(id=role, name="run_shell_command", args=dict(command=cmd),
                                status=role, result=[dict(functionResponse=dict(response=dict(output=text)))])
                    gem.append(dict(id=str(i), type="gemini", content="", toolCalls=[call]))
                    ag.append(dict(type="PLANNER_RESPONSE", step_index=i, tool_calls=[
                        dict(name="run_command", args=dict(CommandLine=cmd))]))
                    if role == "success":
                        ag.append(dict(type="GENERIC", source="MODEL", content=text))
                    else:
                        ag.append(dict(type="ERROR_MESSAGE", source="SYSTEM", error=text))
                else:
                    gem.append(dict(id=str(i), type="user" if role == "user" else "gemini", content=[dict(text=text)]))
                    ag.append(dict(type="USER_INPUT" if role == "user" else "PLANNER_RESPONSE", content=text))
            for sid, path, rows in [(self.gid, self.chat, gem), (self.aid, self.log, ag)]:
                with self.subTest(case=case, path=path.name):
                    jsonl(path, *rows)
                    before = path.read_bytes()
                    body = Path(self.cli("pack", sid).strip()).read_text()
                    self.assertEqual(handoff.score(body, facts)["missing"], [])
                    self.assertEqual(path.read_bytes(), before)

    def test_no_native_mutation_or_cleanup(self):
        for sid in [self.gid, self.aid, self.index]:
            for action in [("rename", sid, "other"), ("fork", sid), ("slim", sid)]:
                self.cli(*action, ok=False)
        self.cli("archive", "--all")
        self.cli("prune", "--all", "--max-size", "1", "--yes")
        self.assertEqual(self.snapshot(), self.before)
        self.assertFalse(any((self.home / "data/archive").rglob("*.gz")))
        path, data = handoff.write_session(self.home, self.cwd, "claude", str(uuid.uuid4()), [("user", "hello")])
        self.cli("prune", "--max-size", str(len(data) + 1), "--yes")
        self.assertEqual(path.read_bytes(), data)

    def test_fallback_project_mapping_and_unregistered_sessions(self):
        (self.agy / "conversation_summaries.db").unlink()
        (self.agy / "cache").mkdir()
        (self.agy / "cache/last_conversations.json").write_text(json.dumps({str(self.cwd): self.index}))
        jsonl(self.agy / "history.jsonl", dict(conversationId=self.aid, workspace=str(self.cwd)))
        listing = self.cli("sessions")
        self.assertIn(self.index, listing)
        self.assertIn("请检查脑电基模", listing)
        self.assertNotIn("private-metadata", listing)
        for root in ["antigravity", "antigravity-ide"]:
            sid = str(uuid.uuid4())
            path = self.gemini / root / "brain" / sid / ".system_generated/logs/transcript.jsonl"
            jsonl(path, dict(type="USER_INPUT", content="Unregistered workspace"))
            self.assertNotIn(sid, self.cli("sessions"))
            self.assertIn(sid, self.cli("sessions", "--all"))
            self.assertIn("Unregistered workspace", Path(self.cli("pack", sid).strip()).read_text())

    def test_cached_log_uses_latest_database_title(self):
        self.assertIn("脑电研究", self.cli("sessions"))
        db = sqlite3.connect(self.agy / "conversation_summaries.db")
        try:
            db.execute("UPDATE conversation_summaries SET title='新标题' WHERE conversation_id=?", (self.aid,))
            db.commit()
            self.assertIn("新标题", self.cli("sessions"))
        finally:
            db.close()


if __name__ == "__main__":
    unittest.main()
