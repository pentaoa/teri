import json
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import handoff


class BenchmarkTests(unittest.TestCase):
    def test_every_fixture_contains_all_answers_in_both_formats(self):
        for case in handoff.SCENARIOS:
            events, facts = handoff.fixture(case)
            self.assertEqual(len(set(facts.values())), 12)
            for source in ("claude", "codex"):
                with self.subTest(case=case, source=source):
                    raw = handoff.dumps(list(handoff.records(source, "id", "/bench", events)))
                    self.assertEqual(handoff.score(raw, facts)["missing"], [])
                    self.assertIn(handoff.OLD, raw)

    def test_reader_fixtures_do_not_share_identifiers_across_fields(self):
        for case in handoff.SCENARIOS:
            events, facts = handoff.fixture(case, blind=True)
            ids = [v.split("/")[-2] if k == "artifact" else v.split(".")[0][-5:]
                   for k, v in facts.items() if k != "seed"]
            self.assertEqual(len(set(ids)), 11)
            self.assertEqual(handoff.score(handoff.dumps(events), facts)["missing"], [])

    def test_seed_must_not_match_inside_another_number(self):
        _, facts = handoff.fixture("short")
        seed = facts["seed"]
        for value in (seed + "0", "1" + seed):
            self.assertIn("seed", handoff.score(value, facts)["missing"])
        self.assertNotIn("seed", handoff.score(f"种子为{seed}。", facts)["missing"])

    def test_revision_is_not_the_same_as_missing_both_values(self):
        _, facts = handoff.fixture("long_turns")
        self.assertFalse(handoff.score("", facts)["stale_only"])
        self.assertTrue(handoff.score(handoff.OLD, facts)["stale_only"])
        both = handoff.OLD + " " + facts["split"]
        self.assertFalse(handoff.score(both, facts)["stale_only"])
        self.assertFalse(handoff.score(both, facts)["hard_ok"])

    @patch("handoff.subprocess.run")
    def test_default_pack_runs_once_per_build(self, run):
        def pack(args, cwd, **kwargs):
            binary, operation, sid = args
            self.assertEqual(operation, "pack")
            path = cwd / (binary + ".md")
            path.write_text(sid)
            return SimpleNamespace(stdout=str(path), returncode=0)

        run.side_effect = pack
        events, _ = handoff.fixture("short")
        builds = {"current": "new", "baseline": "old"}
        packs = list(handoff.packs("codex", "short", events, builds, False))
        self.assertEqual(run.call_count, 2)
        self.assertEqual([build for build, _, _ in packs], list(builds))
        self.assertEqual(packs[0][1], packs[1][1])

    @patch("builtins.print")
    def test_paired_changes_report_losses_even_when_total_unchanged(self, output):
        rows = [dict(source="claude", case="short", build=build, missing=[missing])
                for build, missing in [("current", "next"), ("baseline", "result")]]
        handoff.compare(rows)
        output.assert_called_once_with("paired: +1 -1", "claude/short/next")

    @patch("handoff.subprocess.run")
    def test_reader_never_receives_the_answer_key(self, run):
        _, facts = handoff.fixture("short")
        run.return_value = SimpleNamespace(stdout=json.dumps({**facts, "split": handoff.OLD}))
        row = handoff.score("partial", facts, reader="adapter")
        request = json.loads(run.call_args.kwargs["input"])
        self.assertEqual(request, {"context": "partial", "questions": handoff.QUESTIONS})
        self.assertEqual(row["wrong_hard"], ["split"])
        self.assertTrue(row["stale_answer"])
        run.return_value = SimpleNamespace(stdout="malformed")
        row = handoff.score("partial", facts, reader="adapter")
        self.assertTrue(row["invalid_answer"])
        self.assertEqual(row["wrong"], list(facts))
