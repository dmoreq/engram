#!/usr/bin/env python3
"""Sandbox checks for a scale corpus bundle (default: clap).

Mirrors `test_v2_sandbox.py` but asserts the scale-corpus layout, the v2.1
symbol-scoped impact, and the `key=` memory header. Set `V2_BUNDLE_DIR` to
test another bundle.
"""

import os
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tasks"))
os.environ.setdefault("V2_BUNDLE_DIR", str(ROOT / "results" / "v2-scale-clap.kaggle-dataset"))

import engram_eval_v2 as v2  # noqa: E402


def main() -> int:
    bdir, doc = v2.load_bundle()
    assert doc["meta"]["name"] == "clap", doc["meta"]
    eg_bin = v2.resolve_eg_bin(bdir)
    samples = doc["samples"]
    assert len(samples) == 40, f"expected 40 samples, got {len(samples)}"
    assert {s["category"] for s in samples} == set(v2.CATEGORIES)

    rc_row = next(s for s in samples if s["sample_id"] == "rootcause-01")
    workdir, gdir = v2.materialize_workspace(bdir, rc_row, eg_bin)
    try:
        sb = v2.SandboxTools(workdir, gdir, eg_bin, allow_eg=True)

        # Security + filesystem caps.
        assert "forbidden" in sb.dispatch("read_file", {"path": ".engram/memory.db"})
        assert "invalid path" in sb.dispatch("read_file", {"path": "../secret.txt"})
        rf = sb.dispatch(
            "read_file",
            {"path": "clap_builder/src/builder/arg.rs", "start_line": 1, "end_line": 250},
        )
        assert "of " in rf and "-150 of " in rf, rf.splitlines()[0]
        assert "151:" not in rf, "read_file must cap at 150 lines"
        assert "arg.rs" in sb.dispatch("grep_search", {"pattern": "fn long", "path": "clap_builder/src"})
        assert "clap_lex/src" in sb.dispatch("find_files", {"pattern": "*.rs", "path": "clap_lex/src"})

        # Graph tools on the Rust workspace.
        assert len(v2.EG_TOOLS_DOC) + len(v2.ROUTING_DOC) <= 750
        assert "clap_builder" in sb.dispatch("eg_search", {"terms": "Command arg", "limit": 10})
        assert sb.dispatch("eg_context", {"names": ["clap_builder/src/builder/arg.rs:1"]}).strip()
        assert "arg" in sb.dispatch("eg_symbols", {"path": "clap_builder/src/builder/arg.rs", "limit": 20})
        scoped = sb.dispatch(
            "eg_impact",
            {
                "file": "clap_builder/src/util/str_to_bool.rs",
                "symbol": "str_to_bool",
                "split_tests": True,
            },
        )
        assert "symbol resolved" in scoped, scoped[:200]
        indices_impact = sb.dispatch(
            "eg_impact",
            {
                "file": "",
                "symbol": "clap_builder.src.parser.matches.arg_matches.ArgMatches.indices_of",
                "split_tests": True,
                "depth": 2,
            },
        )
        for expected_file in ("examples/find.rs", "tests/builder/action.rs", "tests/builder/indices.rs"):
            assert expected_file in indices_impact, f"missing {expected_file} in:\n{indices_impact}"
        assert sb.seq[-1] == "eg_impact", sb.seq
        assert sb.dispatch("eg_callers", {"name": "clap_builder::builder::command::Command::arg"}).strip()

        # Memory rows carry the `key=` prefix and zero broken-ref.
        mem_out = sb.dispatch("eg_mem_query", {"terms": "parser", "limit": 5})
        assert "key=" in mem_out
        assert "[broken-ref]" not in mem_out, mem_out

        # Mutation applied to the materialized workspace.
        edit = rc_row["mutation"]["edits"][0]
        assert edit["new"] in (workdir / edit["file"]).read_text(encoding="utf-8")

        sb_base = v2.SandboxTools(workdir, gdir, eg_bin, allow_eg=False)
        assert "not available" in sb_base.dispatch("eg_search", {"terms": "Command"})
    finally:
        shutil.rmtree(gdir.parent, ignore_errors=True)

    print("test_v2_scale_sandbox: ALL PASSED", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
