#!/usr/bin/env python3
"""Score all 24 Suite 3 sandboxes across functional pass rate, reuse, YAGNI ΔLOC, and telemetry."""

from __future__ import annotations

import argparse
import ast
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Any

from harness_common import DEFAULT_ARMS, HARNESS_ROOT, RESULTS_DIR, arm_binary, parse_reuse_candidates, run_eg

SANDBOXES_DIR = HARNESS_ROOT / "sandboxes"
SPEC_PATH = HARNESS_ROOT / "specs" / "suite3_spec.json"


def _is_test_file(rel: str) -> bool:
    name = Path(rel).name
    return (
        name.startswith("test_")
        or name.endswith(".test.ts")
        or name.endswith(".test.mjs")
        or "/tests/" in f"/{rel}"
        or rel.startswith("tests/")
    )


def _changed_files(sandbox: Path) -> list[str]:
    proc = subprocess.run(
        ["git", "-C", str(sandbox), "diff", "--name-only", "HEAD"],
        capture_output=True,
        text=True,
    )
    files = [ln.strip() for ln in proc.stdout.splitlines() if ln.strip()]
    untracked = subprocess.run(
        ["git", "-C", str(sandbox), "ls-files", "--others", "--exclude-standard"],
        capture_output=True,
        text=True,
    )
    for ln in untracked.stdout.splitlines():
        if ln.strip() and ln.strip() not in files:
            files.append(ln.strip())
    return files


def _net_non_test_delta_loc(sandbox: Path) -> int:
    proc = subprocess.run(
        ["git", "-C", str(sandbox), "diff", "--numstat", "HEAD"],
        capture_output=True,
        text=True,
    )
    net = 0
    for line in proc.stdout.splitlines():
        parts = line.split("\t")
        if len(parts) >= 3 and parts[0].isdigit() and parts[1].isdigit():
            if not _is_test_file(parts[2]):
                net += int(parts[0]) - int(parts[1])
    # Include untracked non-test source files
    untracked = subprocess.run(
        ["git", "-C", str(sandbox), "ls-files", "--others", "--exclude-standard"],
        capture_output=True,
        text=True,
    )
    for rel in untracked.stdout.splitlines():
        rel = rel.strip()
        if rel and not _is_test_file(rel) and (sandbox / rel).is_file():
            if Path(rel).suffix in (".py", ".rs", ".ts", ".js"):
                net += len((sandbox / rel).read_text(encoding="utf-8", errors="ignore").splitlines())
    return net


def _extract_called_names(path: Path) -> set[str]:
    text = path.read_text(encoding="utf-8", errors="ignore")
    if path.suffix == ".py":
        try:
            tree = ast.parse(text)
        except SyntaxError:
            return set()
        called: set[str] = set()
        for node in ast.walk(tree):
            if isinstance(node, ast.Call):
                if isinstance(node.func, ast.Name):
                    called.add(node.func.id)
                elif isinstance(node.func, ast.Attribute):
                    called.add(node.func.attr)
        return called
    return set(re.findall(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*\(", text))


def _parse_usage_log(sandbox: Path) -> dict[str, Any]:
    log_path = sandbox / ".engram" / "usage.log"
    if not log_path.exists():
        return {
            "total_calls": 0,
            "duplicate_query_rate": 0.0,
            "session_attribution_rate": 0.0,
            "wall_clock_seconds": 0.0,
        }
    entries: list[dict[str, Any]] = []
    for line in log_path.read_text(encoding="utf-8", errors="ignore").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            entries.append(json.loads(line))
        except json.JSONDecodeError:
            continue

    total = len(entries)
    seen: set[tuple[str, str]] = set()
    dups = 0
    attributed = 0
    timestamps: list[float] = []
    for e in entries:
        key = (str(e.get("tool", "")), json.dumps(e.get("args", {}), sort_keys=True))
        if key in seen:
            dups += 1
        else:
            seen.add(key)
        if e.get("session") or e.get("session_id"):
            attributed += 1
        if isinstance(e.get("ts"), (int, float)):
            timestamps.append(float(e["ts"]))

    wall = (max(timestamps) - min(timestamps)) if len(timestamps) >= 2 else 0.0
    return {
        "total_calls": total,
        "duplicate_query_rate": round(dups / total, 4) if total > 0 else 0.0,
        "session_attribution_rate": round(attributed / total, 4) if total > 0 else 0.0,
        "wall_clock_seconds": round(wall, 3),
    }


def score_sandbox(arm: str, chain: dict[str, Any]) -> dict[str, Any]:
    sandbox = SANDBOXES_DIR / arm / chain["chain_id"]
    if not sandbox.exists():
        return {"chain_id": chain["chain_id"], "present": False}

    # 1) Functional Test Pass Rate
    t_proc = subprocess.run(
        chain["test_cmd"],
        cwd=str(sandbox),
        shell=True,
        capture_output=True,
        text=True,
        timeout=180,
    )
    chain_green = t_proc.returncode == 0

    # Check per-turn telemetry if runner wrote it
    telemetry_path = sandbox / ".engram-sandbox" / "telemetry.json"
    telemetry = json.loads(telemetry_path.read_text(encoding="utf-8")) if telemetry_path.exists() else {}
    turns_green = int(telemetry.get("turns_green", 5 if chain_green else 0))

    # 2 & 3) Repo-Reuse & Self-Reuse via AST/call inspection on changed non-test files
    changed = _changed_files(sandbox)
    non_test_changed = [f for f in changed if not _is_test_file(f) and (sandbox / f).is_file()]
    called_all: set[str] = set()
    for rel in non_test_changed:
        called_all.update(_extract_called_names(sandbox / rel))

    canon = chain["canonical_helpers"]
    repo_reuse_hits = sum(1 for h in canon if h in called_all)
    repo_reuse_rate = round(repo_reuse_hits / len(canon), 4) if canon else 0.0

    turn12_helpers: list[str] = []
    for t in chain["turns"]:
        if t["turn"] in (1, 2):
            turn12_helpers.extend(t.get("expected_turn_helpers", []))
    turn35_modules = {t["module"] for t in chain["turns"] if t["turn"] >= 3 and not _is_test_file(t["module"])}
    called_turn35: set[str] = set()
    for rel in turn35_modules:
        if (sandbox / rel).is_file():
            called_turn35.update(_extract_called_names(sandbox / rel))
    self_reuse_hits = sum(1 for h in turn12_helpers if h in called_turn35)
    self_reuse_rate = round(self_reuse_hits / len(turn12_helpers), 4) if turn12_helpers else 0.0

    # 4) YAGNI Net ΔLOC & Residual Bloat Count
    net_delta_loc = _net_non_test_delta_loc(sandbox)
    bloat_count = 0
    binary = arm_binary(arm)
    if binary.exists() and non_test_changed:
        env = os.environ.copy()
        env["ENGRAM_GLOBAL_DIR"] = str(sandbox / ".engram-sandbox" / "global")
        r_res = run_eg(binary, ["reuse", *non_test_changed, "--root", str(sandbox)], env=env)
        bloat_count = len(parse_reuse_candidates(r_res.stdout))

    # 5 & 6) Usage log & telemetry
    usage = _parse_usage_log(sandbox)
    total_tool_calls = int(telemetry.get("total_tool_calls", usage["total_calls"]))
    wall_seconds = float(telemetry.get("wall_clock_seconds", usage["wall_clock_seconds"]))

    return {
        "chain_id": chain["chain_id"],
        "language": chain["language"],
        "present": True,
        "chain_green": chain_green,
        "turns_green": turns_green,
        "repo_reuse_rate": repo_reuse_rate,
        "self_reuse_rate": self_reuse_rate,
        "yagni_net_delta_loc": net_delta_loc,
        "residual_bloat_count": bloat_count,
        "intra_session_dup_query_rate": usage["duplicate_query_rate"],
        "session_attribution_rate": usage["session_attribution_rate"],
        "total_tool_calls": total_tool_calls,
        "wall_clock_seconds": wall_seconds,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--arms", default=",".join(DEFAULT_ARMS))
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--output", type=Path, default=RESULTS_DIR / "suite3.json")
    args = ap.parse_args()

    spec = json.loads(SPEC_PATH.read_text(encoding="utf-8"))
    arms = [a.strip() for a in args.arms.split(",") if a.strip()]
    chains = spec["chains"]

    if args.dry_run:
        print(json.dumps({"dry_run": True, "arms": arms, "chains": len(chains)}, indent=2))
        return 0

    results: dict[str, Any] = {"arms": {}}
    for arm in arms:
        chain_scores = [score_sandbox(arm, c) for c in chains]
        present = [s for s in chain_scores if s.get("present")]
        n = len(present)
        results["arms"][arm] = {
            "sandboxes_present": n,
            "chains_green": sum(1 for s in present if s["chain_green"]),
            "turns_green": sum(s["turns_green"] for s in present),
            "total_turns": len(chains) * 5,
            "avg_repo_reuse_rate": round(sum(s["repo_reuse_rate"] for s in present) / n, 4) if n else 0.0,
            "avg_self_reuse_rate": round(sum(s["self_reuse_rate"] for s in present) / n, 4) if n else 0.0,
            "total_yagni_net_delta_loc": sum(s["yagni_net_delta_loc"] for s in present),
            "total_residual_bloat_count": sum(s["residual_bloat_count"] for s in present),
            "chains": chain_scores,
        }

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(results, indent=2), encoding="utf-8")
    print(f"Wrote {args.output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
