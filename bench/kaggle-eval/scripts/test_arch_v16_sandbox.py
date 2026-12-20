#!/usr/bin/env python3
"""Offline parity checks for the local and standalone Track C tasks."""

import os
import runpy
import shutil
import sys
import tarfile
import tempfile
import unittest
from contextlib import nullcontext
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]


class TrackCSandboxTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        bundle = Path(scratch.name)
        source = bundle / "source"
        source.mkdir()
        (source / "a.ts").write_text("export const answer = 42;\n")
        (source / ".env").write_text("private\n")
        (source / "link").symlink_to(".env")
        with tarfile.open(bundle / "corpus_sample.pack", "w:gz") as archive:
            archive.add(source, arcname=".")
        for stem in ("arch_smells", "arch_v16_features"):
            (bundle / f"{stem}.json").write_text('{"tasks": []}')
        for repo in ("cattrs", "clap", "engram", "zod"):
            (bundle / f"churn_{repo}.json").write_text("{}")
        stub = SimpleNamespace(task=lambda **kwargs: lambda task: task)
        with patch.dict(sys.modules, kaggle_benchmarks=stub), patch.dict(
            os.environ, ARCH_BUNDLE_DIR=str(bundle), EG_BIN="true"
        ):
            remote = runpy.run_path(str(ROOT / "tasks/engram_eval_arch_v16.py"))
        local = runpy.run_path(str(ROOT / "scripts/track_c_arch_agentic.py"))
        task = {"repo": "sample", "id": "sample", "git_diff_mutations": {"b.ts": "export const value = 7;\n"}}
        repo, global_dir = remote["materialize_sandbox"](bundle, task, "true")
        self.addCleanup(shutil.rmtree, global_dir.parent)
        local_repo = bundle / "local"
        with patch.dict(local["materialize_sandbox"].__globals__, CORPUS_DIR=bundle):
            source.rename(bundle / "sample")
            local["materialize_sandbox"](task, local_repo)
        self.runners = [
            (remote, remote["Sandbox"](repo, global_dir, "true", "baseline-fs", {})),
            (local, local["Sandbox"](local_repo, "true", "baseline-fs")),
        ]

    def test_sandbox(self):
        for code, sandbox in self.runners:
            with self.subTest(script=code["__file__"]):
                self.assertFalse((sandbox.root / ".env").exists())
                self.assertIn("+export const value", sandbox.call("git_diff", {}))
                result = sandbox.call("grep_search", {"path": "a.ts", "pattern": "answer"})
                self.assertEqual(result, "a.ts:1: export const answer = 42;")
                self.assertNotIn("private", sandbox.call("grep_search", {"pattern": "private"}))
                self.assertNotIn("{category}", code["PROMPT_TMPL"])
                self.assertIn("drspaces", code["ARCH_TOOLS_DESC"])
                self.assertNotIn("eg_arch", code["tools_desc_for_arm"]("baseline-fs", True))

    def test_blank_model_response_retries_once(self):
        code, sandbox = self.runners[0]
        evaluate = code["engram_eval_arch_v16"]
        assert_true = Mock()
        kaggle = SimpleNamespace(
            chats=SimpleNamespace(new=lambda _: nullcontext()),
            assertions=SimpleNamespace(assert_true=assert_true),
        )
        task = {"repo": "sample", "question": "Inspect the sandbox", "category": "decoy"}
        llm = SimpleNamespace(prompt=Mock(side_effect=["", '{"tool":"find_files"}', ""]))
        with (
            patch.dict(
                evaluate.__globals__,
                TASK_MAP={"sample": task},
                CHURN_MAPS={"sample": {}},
                kbench=kaggle,
                materialize_sandbox=lambda *_: (sandbox.root, sandbox.root / ".engram"),
            ),
            patch("shutil.rmtree"),
        ):
            self.assertEqual(evaluate(llm, "sample", "c1", "baseline-fs"), 0.0)
        self.assertEqual(llm.prompt.call_count, 3)
        self.assertEqual(llm.prompt.call_args_list[0], llm.prompt.call_args_list[1])
        self.assertIn("blank_retry=True", assert_true.call_args.kwargs["expectation"])

    def test_file_cycle_requires_exact_pair(self):
        left, right = "src/query/arch.rs", "src/query/arch/cycles.rs"
        task = {
            "expected_verdict": "present",
            "is_decoy": False,
            "expected_file_pairs": [[left, right]],
        }
        for code, _ in self.runners:
            grade = code["grade_answer"]
            for files, expected in (
                ([right, left], True),
                ([left], False),
                ([left, left], False),
                ([left, "cycles.rs"], False),
                ([left, right, "src/query/ppr.rs"], False),
            ):
                with self.subTest(script=code["__file__"], files=files):
                    self.assertEqual(grade(task, {"verdict": "present", "target_files": files}), expected)

    def test_hotspot_metrics_are_available_in_both_remote_arms(self):
        code, sandbox = self.runners[0]
        rows = [
            {"path": f"src/{index:02d}.ts", "churn": 2, "degree": 3, "max_cc": 4}
            for index in range(41)
        ]
        sandbox.hotspot_metrics = rows
        for arm in ("baseline-fs", "engram-arch"):
            sandbox.arm = arm
            self.assertIn("hotspot_metrics", code["tools_desc_for_arm"](arm, hotspot_metrics=True))
            first_page = sandbox.call("hotspot_metrics", {})
            self.assertIn("next_offset=40", first_page)
            self.assertNotIn("src/40.ts", first_page)
            self.assertIn("src/40.ts\t2\t3\t4", sandbox.call("hotspot_metrics", {"offset": 40}))
            self.assertIn("offset must be", sandbox.call("hotspot_metrics", {"offset": -1}))

    def test_grade_answer_rejects_empty_bare_and_missing_symbol(self):
        task = {
            "expected_verdict": "present",
            "is_decoy": False,
            "category": "hub",
            "question": "Find the hub with target_sym in src/foo/lib.rs",
            "expected_files_any": ["src/foo/lib.rs"],
            "expected_symbol": "target_sym",
        }
        for code, _ in self.runners:
            grade = code["grade_answer"]
            with self.subTest(script=code["__file__"]):
                self.assertFalse(grade(task, {"verdict": "present", "target_files": ["."], "target_symbol": "target_sym"}))
                self.assertFalse(grade(task, {"verdict": "present", "target_files": ["lib.rs"], "target_symbol": "target_sym"}))
                self.assertFalse(grade(task, {"verdict": "present", "target_files": ["src/foo/lib.rs"], "target_symbol": None}))
                self.assertTrue(grade(task, {"verdict": "present", "target_files": ["src/foo/lib.rs"], "target_symbol": "target_sym"}))

    def test_resolve_eg_bin_switches_on_sha256(self):
        remote, _ = self.runners[0]
        resolve = remote["resolve_eg_bin"]
        with tempfile.TemporaryDirectory() as tmp1, tempfile.TemporaryDirectory() as tmp2:
            b1, b2 = Path(tmp1), Path(tmp2)
            (b1 / "eg-linux-x86_64").write_bytes(b"binary-one")
            (b2 / "eg-linux-x86_64").write_bytes(b"binary-two")
            with patch.dict(os.environ, {}, clear=False), patch.object(sys, "platform", "linux"):
                os.environ.pop("EG_BIN", None)
                resolve.__globals__["_RUNTIME_EG_BIN"] = None
                p1 = resolve(b1)
                resolve.__globals__["_RUNTIME_EG_BIN"] = None
                p2 = resolve(b2)
            self.assertNotEqual(p1, p2)
            self.assertEqual(Path(p1).read_bytes(), b"binary-one")
            self.assertEqual(Path(p2).read_bytes(), b"binary-two")


if __name__ == "__main__":
    unittest.main()
