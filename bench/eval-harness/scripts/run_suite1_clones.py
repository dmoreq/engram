#!/usr/bin/env python3
"""Suite 1: N=120 Multi-Language Clone & Hard-Decoy Matrix (+ YAGNI Diff Hygiene slice)."""

from __future__ import annotations

import argparse
import json
import sys
from collections import defaultdict
from pathlib import Path
from typing import Any

from harness_common import (
    DEFAULT_ARMS,
    RESULTS_DIR,
    arm_binary,
    compute_binary_metrics,
    isolated_env,
    parse_reuse_candidates,
    prepare_work_repo,
    run_eg,
)
from suite1_cases import Suite1Case, build_all_cases


def _module_prefix(rel_path: str) -> str:
    stem = rel_path.rsplit(".", 1)[0]
    return stem.replace("/", ".")


def _matches_injected(target: str, case: Suite1Case) -> bool:
    mod = _module_prefix(case.injected_rel_path)
    return target == mod or target.startswith(mod + ".") or target.endswith("." + case.injected_symbol)


def _run_reuse_for_arm(binary: Path, arm: str, rel_path: str, cwd: Path, env: dict[str, str]):
    if arm == "opt-b":
        return run_eg(binary, ["reuse", rel_path, "--judge", "--explain", "--root", str(cwd)], env=env)
    if arm == "opt-d3":
        return run_eg(binary, ["reuse", rel_path, "--deep", "--explain", "--root", str(cwd)], env=env)
    if arm == "opt-c":
        res = run_eg(binary, ["reuse", rel_path, "--gate", "--explain", "--root", str(cwd)], env=env)
        if res.returncode == 2 and "unexpected argument" in res.stderr.lower():
            res = run_eg(binary, ["reuse", rel_path, "--explain", "--root", str(cwd)], env=env)
        return res
    return run_eg(binary, ["reuse", rel_path, "--explain", "--root", str(cwd)], env=env)


def _score_bucket(rows: list[dict[str, Any]]) -> dict[str, Any]:
    tp = sum(1 for r in rows if r["expected"] and r["predicted"])
    fp = sum(1 for r in rows if not r["expected"] and r["predicted"])
    fn = sum(1 for r in rows if r["expected"] and not r["predicted"])
    tn = sum(1 for r in rows if not r["expected"] and not r["predicted"])
    return compute_binary_metrics(tp, fp, fn, tn)


def evaluate_arm(arm: str, cases: list[Suite1Case]) -> dict[str, Any]:
    binary = arm_binary(arm)
    if not binary.exists():
        raise FileNotFoundError(f"missing binary for arm '{arm}': {binary}")

    env = isolated_env(arm)
    repos_needed = sorted({c.repo for c in cases})
    work_repos: dict[str, Path] = {}
    for repo in repos_needed:
        repo_dir = prepare_work_repo(arm, repo)
        build_args = ["build", "--root", str(repo_dir)]
        if arm == "opt-b":
            build_args.append("--embed")
        res = run_eg(binary, build_args, env=env)
        if res.returncode != 0:
            raise RuntimeError(f"initial build failed for {arm}/{repo}: exit={res.returncode} {res.stderr}")
        work_repos[repo] = repo_dir

    records: list[dict[str, Any]] = []
    for case in cases:
        repo_dir = work_repos[case.repo]
        inj_file = repo_dir / case.injected_rel_path
        inj_file.parent.mkdir(parents=True, exist_ok=True)
        inj_file.write_text(case.content, encoding="utf-8")
        try:
            inc_args = ["build", "--root", str(repo_dir)]
            if arm == "opt-b":
                inc_args.append("--embed")
            b_res = run_eg(binary, inc_args, env=env)
            r_res = _run_reuse_for_arm(binary, arm, case.injected_rel_path, repo_dir, env)
            candidates = parse_reuse_candidates(r_res.stdout)
            matched = [c for c in candidates if _matches_injected(c["target"], case)]
            predicted = len(matched) > 0
            exact_canonical = any(
                c["canonical"] == case.canonical_symbol or c["canonical"].endswith("." + case.canonical_symbol.split(".")[-1])
                for c in matched
            )
            records.append(
                {
                    **case.to_dict(),
                    "predicted": predicted,
                    "exact_canonical": exact_canonical,
                    "matched_count": len(matched),
                    "top_candidate": matched[0] if matched else None,
                    "build_ms": b_res.wall_ms,
                    "reuse_ms": r_res.wall_ms,
                    "exit_code": r_res.returncode,
                }
            )
        finally:
            if inj_file.exists():
                inj_file.unlink()

    clone_rows = [r for r in records if r["slice"] == "clone_detection"]
    yagni_rows = [r for r in records if r["slice"] == "yagni_diff" or r["category"] == "decoy_facade"]

    by_clone_type: dict[str, Any] = {}
    for cat in ("type1", "type2", "type3_zero_callee", "subfunction", "type4"):
        sub = [r for r in clone_rows if r["category"] == cat]
        by_clone_type[cat] = _score_bucket(sub)

    by_decoy_family: dict[str, Any] = {}
    for cat in ("decoy_mutant", "decoy_sibling", "decoy_orchestrator", "decoy_facade"):
        sub = [r for r in clone_rows if r["category"] == cat]
        by_decoy_family[cat] = _score_bucket(sub)

    by_language: dict[str, Any] = {}
    for lang in ("python", "rust", "typescript"):
        sub = [r for r in clone_rows if r["language"] == lang]
        by_language[lang] = _score_bucket(sub)

    return {
        "arm": arm,
        "binary": str(binary),
        "clone_overall": _score_bucket(clone_rows),
        "by_clone_type": by_clone_type,
        "by_decoy_family": by_decoy_family,
        "by_language": by_language,
        "yagni_diff": _score_bucket(yagni_rows),
        "cases": records,
    }


def render_markdown(results: dict[str, Any]) -> str:
    lines = ["# Suite 1: Multi-Language Clone & Hard-Decoy Matrix", ""]
    lines.append("## Overall Clone Detection (N=120)")
    lines.append("")
    lines.append("| Arm | TP | FP | FN | TN | Precision | Recall | F1 |")
    lines.append("|-----|---:|---:|---:|---:|----------:|-------:|---:|")
    for arm, data in results["arms"].items():
        m = data["clone_overall"]
        lines.append(
            f"| {arm} | {m['tp']} | {m['fp']} | {m['fn']} | {m['tn']} | "
            f"{m['precision']:.4f} | {m['recall']:.4f} | {m['f1']:.4f} |"
        )
    lines.append("")
    lines.append("## By Clone Type (Positives Recall)")
    lines.append("")
    lines.append("| Arm | Type-1 | Type-2 | Type-3 (0-callee) | Sub-fn | Type-4 |")
    lines.append("|-----|-------:|-------:|------------------:|-------:|-------:|")
    for arm, data in results["arms"].items():
        ct = data["by_clone_type"]
        lines.append(
            f"| {arm} | {ct['type1']['recall']:.4f} | {ct['type2']['recall']:.4f} | "
            f"{ct['type3_zero_callee']['recall']:.4f} | {ct['subfunction']['recall']:.4f} | {ct['type4']['recall']:.4f} |"
        )
    lines.append("")
    lines.append("## By Decoy Family (False Positives)")
    lines.append("")
    lines.append("| Arm | Mutant FP | Sibling FP | Orchestrator FP | Facade FP | YAGNI Diff F1 |")
    lines.append("|-----|----------:|-----------:|----------------:|----------:|--------------:|")
    for arm, data in results["arms"].items():
        df = data["by_decoy_family"]
        yg = data["yagni_diff"]
        lines.append(
            f"| {arm} | {df['decoy_mutant']['fp']}/{df['decoy_mutant']['total']} | "
            f"{df['decoy_sibling']['fp']}/{df['decoy_sibling']['total']} | "
            f"{df['decoy_orchestrator']['fp']}/{df['decoy_orchestrator']['total']} | "
            f"{df['decoy_facade']['fp']}/{df['decoy_facade']['total']} | {yg['f1']:.4f} |"
        )
    lines.append("")
    lines.append("## By Language")
    lines.append("")
    lines.append("| Arm | Python F1 | Rust F1 | TypeScript F1 |")
    lines.append("|-----|----------:|--------:|--------------:|")
    for arm, data in results["arms"].items():
        bl = data["by_language"]
        lines.append(
            f"| {arm} | {bl['python']['f1']:.4f} | {bl['rust']['f1']:.4f} | {bl['typescript']['f1']:.4f} |"
        )
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--arms", default=",".join(DEFAULT_ARMS))
    ap.add_argument("--dry-run", action="store_true", help="Validate case matrix without running eg")
    ap.add_argument("--limit", type=int, default=0, help="Optional cap on cases per run for smoke tests")
    ap.add_argument("--output", type=Path, default=RESULTS_DIR / "suite1.json")
    ap.add_argument("--summary", type=Path, default=RESULTS_DIR / "suite1.md")
    args = ap.parse_args()

    arms = [a.strip() for a in args.arms.split(",") if a.strip()]
    cases = build_all_cases()
    if args.limit > 0:
        cases = cases[: args.limit]

    if args.dry_run:
        by_slice = defaultdict(int)
        by_cat = defaultdict(int)
        for c in cases:
            by_slice[c.slice] += 1
            by_cat[c.category] += 1
        print(json.dumps({"dry_run": True, "arms": arms, "total": len(cases), "slices": dict(by_slice), "categories": dict(by_cat)}, indent=2))
        return 0

    results: dict[str, Any] = {"arms": {}}
    for arm in arms:
        results["arms"][arm] = evaluate_arm(arm, cases)

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(results, indent=2), encoding="utf-8")
    md = render_markdown(results)
    args.summary.write_text(md, encoding="utf-8")
    print(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
