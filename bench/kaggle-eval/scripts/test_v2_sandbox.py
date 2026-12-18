#!/usr/bin/env python3
"""Unit tests for v2 sandbox tools, security guards, and mutated workspace builds."""

import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tasks"))

import engram_eval_v2 as v2  # noqa: E402


def main() -> int:
    bdir, doc = v2.load_bundle()
    eg_bin = v2.resolve_eg_bin(bdir)
    samples = doc["samples"]
    assert len(samples) == 40, f"expected 40 samples, got {len(samples)}"

    rc_row = next(s for s in samples if s["sample_id"] == "rootcause-01")
    workdir, gdir = v2.materialize_workspace(bdir, rc_row, eg_bin)
    try:
        sb = v2.SandboxTools(workdir, gdir, eg_bin, allow_eg=True)
        # 1. Security checks
        assert "forbidden" in sb.dispatch("read_file", {"path": ".engram/memory.db"})
        assert "invalid path" in sb.dispatch("read_file", {"path": "../secret.txt"})
        assert "invalid path" in sb.dispatch("grep_search", {"pattern": "x", "path": "/etc/passwd"})

        # 2. Filesystem tools + 150-line cap
        rf = sb.dispatch("read_file", {"path": "src/cattrs/dispatch.py", "start_line": 1, "end_line": 250})
        assert "150:" in rf and "151:" not in rf, "read_file must cap at 150 lines"
        gs = sb.dispatch("grep_search", {"pattern": "FunctionDispatch", "path": "src"})
        assert "src/cattrs/dispatch.py:" in gs
        ff = sb.dispatch("find_files", {"pattern": "*.py", "path": "src/cattrs/preconf"})
        assert "src/cattrs/preconf/json.py" in ff

        # 3. All 10 eg_* tools
        assert "src.cattrs.dispatch" in sb.dispatch("eg_search", {"terms": "FunctionDispatch"})
        assert "FunctionDispatch" in sb.dispatch("eg_context", {"names": ["src.cattrs.dispatch.FunctionDispatch"], "body": True})
        assert "src/cattrs/dispatch.py" in sb.dispatch("eg_symbols", {"path": "src/cattrs/dispatch.py"})
        assert "eg" in sb.dispatch("eg_imports", {"file": "tests/test_function_dispatch.py"})
        assert "src/" in sb.dispatch("eg_impact", {"file": "src/cattrs/fns.py", "depth": 1})
        assert "src.cattrs." in sb.dispatch("eg_callers", {"name": "src.cattrs._compat.is_subclass"})
        assert len(sb.dispatch("eg_callees", {"name": "tests.test_function_dispatch.test_function_clears_cache_after_function_added", "depth": 2})) > 0
        assert "duplication" in sb.dispatch("eg_reuse", {"limit": 5})
        mem_q = sb.dispatch("eg_mem_query", {"terms": "FunctionDispatch register order"})
        assert "mem.dispatch-prepend-wins" in mem_q and "mem.dispatch-append-wins" not in mem_q
        assert "mem.detailed-validation-default" in sb.dispatch("eg_mem_get", {"key": "mem.detailed-validation-default"})

        # 3b. v2.1: symbol-scoped impact with test/production split + seq trace
        assert len(v2.EG_TOOLS_DOC) + len(v2.ROUTING_DOC) <= 750
        scoped = sb.dispatch(
            "eg_impact",
            {"file": "src/cattrs/dispatch.py", "symbol": "FunctionDispatch.register", "split_tests": True},
        )
        assert "symbol resolved" in scoped, scoped[:200]
        sym_only = sb.dispatch(
            "eg_impact",
            {"file": "", "symbol": "FunctionDispatch.register", "split_tests": True},
        )
        assert "symbol resolved" in sym_only, sym_only[:200]
        assert sb.seq[-1] == "eg_impact", sb.seq
        assert "eg_search" in sb.seq and "eg_context" in sb.seq, sb.seq

        # 4. Mutation reflected in materialized workspace
        mut_txt = (workdir / "src/cattrs/dispatch.py").read_text()
        assert "self._handler_pairs.append(" in mut_txt

        # 5. baseline-fs rejects eg_* tools
        sb_base = v2.SandboxTools(workdir, gdir, eg_bin, allow_eg=False)
        assert "not available" in sb_base.dispatch("eg_search", {"terms": "FunctionDispatch"})
    finally:
        shutil.rmtree(gdir.parent, ignore_errors=True)

    print("test_v2_sandbox: ALL PASSED", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
