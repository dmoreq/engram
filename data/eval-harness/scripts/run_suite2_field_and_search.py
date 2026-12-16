#!/usr/bin/env python3
"""Suite 2: Real-Repo Field Precision, Search Recall@5 & Systems Cost."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path
from typing import Any

from harness_common import (
    DEFAULT_ARMS,
    HARNESS_ROOT,
    RESULTS_DIR,
    arm_binary,
    isolated_env,
    parse_reuse_candidates,
    parse_search_symbols,
    percentile,
    prepare_work_repo,
    run_eg,
)

# 15 real historical commit diffs (5 per repo)
PR_DIFF_COMMITS: list[dict[str, Any]] = [
    # cattrs
    {"repo": "cattrs", "sha": "354a141", "files": ["src/cattrs/preconf/msgspec.py"]},
    {"repo": "cattrs", "sha": "bde101a", "files": ["src/cattrs/_compat.py", "src/cattrs/converters.py", "src/cattrs/sentinels.py", "src/cattrs/strategies/_unions.py"]},
    {"repo": "cattrs", "sha": "5723ff7", "files": ["src/cattrs/preconf/msgspec.py"]},
    {"repo": "cattrs", "sha": "2c6cf5b", "files": ["src/cattrs/gen/__init__.py"]},
    {"repo": "cattrs", "sha": "b618aab", "files": ["src/cattrs/disambiguators.py"]},
    # clap
    {"repo": "clap", "sha": "034ed9f", "files": ["clap_builder/src/parser/parser.rs"]},
    {"repo": "clap", "sha": "0a2145b", "files": ["clap_builder/src/builder/command.rs", "clap_builder/src/parser/parser.rs"]},
    {"repo": "clap", "sha": "4eca4ba", "files": ["clap_builder/src/lib.rs"]},
    {"repo": "clap", "sha": "710884f", "files": ["clap_builder/src/builder/arg.rs", "clap_builder/src/builder/command.rs", "clap_builder/src/parser/arg_matcher.rs"]},
    {"repo": "clap", "sha": "1ab0dbd", "files": ["clap_builder/src/builder/command.rs", "clap_builder/src/output/usage.rs"]},
    # engram-snap (commits up to 9e092bc)
    {"repo": "engram-snap", "sha": "9e092bc", "files": ["integrations/antigravity/engram-sidebar/hooks/hook.mjs"]},
    {"repo": "engram-snap", "sha": "8fca120", "files": ["src/extract/resolve/rust.rs", "src/extract/walk/chain.rs"]},
    {"repo": "engram-snap", "sha": "8a9ec9e", "files": ["src/db/memory_query.rs"]},
    {"repo": "engram-snap", "sha": "9d5ed1a", "files": ["src/extract/resolve.rs", "src/extract/resolve/rust.rs", "src/extract/walk/chain.rs"]},
    {"repo": "engram-snap", "sha": "cc37858", "files": ["src/db/memory_query.rs", "src/query/analysis/search.rs", "src/service/run.rs"]},
]

# N = 40 Pre-Write Discovery queries: 14 lexical, 14 conceptual, 12 file-anchored
SEARCH_QUERIES: list[dict[str, Any]] = [
    # 14 lexical/partial queries
    {"id": "q_lex_01", "kind": "lexical", "repo": "cattrs", "query": "is_any_set", "expect": ["is_any_set"]},
    {"id": "q_lex_02", "kind": "lexical", "repo": "cattrs", "query": "is_namedtuple", "expect": ["is_namedtuple"]},
    {"id": "q_lex_03", "kind": "lexical", "repo": "cattrs", "query": "is_supported_union", "expect": ["is_supported_union"]},
    {"id": "q_lex_04", "kind": "lexical", "repo": "cattrs", "query": "create_default_dis_func", "expect": ["create_default_dis_func"]},
    {"id": "q_lex_05", "kind": "lexical", "repo": "cattrs", "query": "list_structure_factory", "expect": ["list_structure_factory"]},
    {"id": "q_lex_06", "kind": "lexical", "repo": "clap", "query": "str_to_bool", "expect": ["str_to_bool"]},
    {"id": "q_lex_07", "kind": "lexical", "repo": "clap", "query": "FlatMap insert", "expect": ["FlatMap.insert"]},
    {"id": "q_lex_08", "kind": "lexical", "repo": "clap", "query": "eq_ignore_case", "expect": ["eq_ignore_case"]},
    {"id": "q_lex_09", "kind": "lexical", "repo": "clap", "query": "ChildGraph", "expect": ["ChildGraph"]},
    {"id": "q_lex_10", "kind": "lexical", "repo": "engram-snap", "query": "fnv1a64", "expect": ["fnv1a64"]},
    {"id": "q_lex_11", "kind": "lexical", "repo": "engram-snap", "query": "scope_pattern", "expect": ["scope_pattern"]},
    {"id": "q_lex_12", "kind": "lexical", "repo": "engram-snap", "query": "formatTokens", "expect": ["formatTokens"]},
    {"id": "q_lex_13", "kind": "lexical", "repo": "engram-snap", "query": "unix_now_secs", "expect": ["unix_now_secs"]},
    {"id": "q_lex_14", "kind": "lexical", "repo": "engram-snap", "query": "hash_file_matches", "expect": ["hash_file_matches"]},
    # 14 conceptual prose queries
    {"id": "q_con_01", "kind": "conceptual", "repo": "cattrs", "query": "return input value unchanged", "expect": ["identity"]},
    {"id": "q_con_02", "kind": "conceptual", "repo": "cattrs", "query": "check mutable or frozen set type", "expect": ["is_any_set"]},
    {"id": "q_con_03", "kind": "conceptual", "repo": "cattrs", "query": "union disambiguation function attrs dataclasses", "expect": ["create_default_dis_func"]},
    {"id": "q_con_04", "kind": "conceptual", "repo": "cattrs", "query": "detect abstract collection set", "expect": ["is_abstract_set"]},
    {"id": "q_con_05", "kind": "conceptual", "repo": "cattrs", "query": "convert namedtuple fields to attrs", "expect": ["_namedtuple_to_attrs"]},
    {"id": "q_con_06", "kind": "conceptual", "repo": "clap", "query": "parse string literal boolean truth", "expect": ["str_to_bool"]},
    {"id": "q_con_07", "kind": "conceptual", "repo": "clap", "query": "case insensitive string comparison", "expect": ["eq_ignore_case"]},
    {"id": "q_con_08", "kind": "conceptual", "repo": "clap", "query": "lookup entry in flat map", "expect": ["FlatMap.entry", "FlatMap.get"]},
    {"id": "q_con_09", "kind": "conceptual", "repo": "clap", "query": "remove entry from flat map by key", "expect": ["FlatMap.remove_entry", "FlatMap.remove"]},
    {"id": "q_con_10", "kind": "conceptual", "repo": "engram-snap", "query": "fnv hash bytes", "expect": ["fnv1a64"]},
    {"id": "q_con_11", "kind": "conceptual", "repo": "engram-snap", "query": "current unix timestamp seconds", "expect": ["unix_now_secs"]},
    {"id": "q_con_12", "kind": "conceptual", "repo": "engram-snap", "query": "check if file content changed on disk", "expect": ["file_changed", "hash_file_matches"]},
    {"id": "q_con_13", "kind": "conceptual", "repo": "engram-snap", "query": "format token count with k and M suffix", "expect": ["formatTokens"]},
    {"id": "q_con_14", "kind": "conceptual", "repo": "engram-snap", "query": "glob prefix pattern for path scope", "expect": ["scope_pattern"]},
    # 12 file-anchored editing tasks (--files <target_file> on Opt-C when supported)
    {"id": "q_anc_01", "kind": "file_anchored", "repo": "cattrs", "query": "is_any_set", "file": "src/cattrs/cols.py", "expect": ["is_any_set"]},
    {"id": "q_anc_02", "kind": "file_anchored", "repo": "cattrs", "query": "namedtuple_structure_factory", "file": "src/cattrs/cols.py", "expect": ["namedtuple_structure_factory"]},
    {"id": "q_anc_03", "kind": "file_anchored", "repo": "cattrs", "query": "is_supported_union", "file": "src/cattrs/disambiguators.py", "expect": ["is_supported_union"]},
    {"id": "q_anc_04", "kind": "file_anchored", "repo": "cattrs", "query": "identity", "file": "src/cattrs/fns.py", "expect": ["identity"]},
    {"id": "q_anc_05", "kind": "file_anchored", "repo": "clap", "query": "str_to_bool", "file": "clap_builder/src/util/str_to_bool.rs", "expect": ["str_to_bool"]},
    {"id": "q_anc_06", "kind": "file_anchored", "repo": "clap", "query": "FlatMap insert", "file": "clap_builder/src/util/flat_map.rs", "expect": ["FlatMap.insert"]},
    {"id": "q_anc_07", "kind": "file_anchored", "repo": "clap", "query": "FlatMap remove", "file": "clap_builder/src/util/flat_map.rs", "expect": ["FlatMap.remove"]},
    {"id": "q_anc_08", "kind": "file_anchored", "repo": "clap", "query": "eq_ignore_case", "file": "clap_builder/src/util/mod.rs", "expect": ["eq_ignore_case"]},
    {"id": "q_anc_09", "kind": "file_anchored", "repo": "engram-snap", "query": "fnv1a64", "file": "src/hash.rs", "expect": ["fnv1a64"]},
    {"id": "q_anc_10", "kind": "file_anchored", "repo": "engram-snap", "query": "hash_file_matches", "file": "src/query/staleness.rs", "expect": ["hash_file_matches"]},
    {"id": "q_anc_11", "kind": "file_anchored", "repo": "engram-snap", "query": "formatTokens", "file": "integrations/shared/format.ts", "expect": ["formatTokens"]},
    {"id": "q_anc_12", "kind": "file_anchored", "repo": "engram-snap", "query": "scope_pattern", "file": "src/query/scope.rs", "expect": ["scope_pattern"]},
]


def _worktree_src_delta_loc(arm: str) -> dict[str, Any] | None:
    wt = HARNESS_ROOT.parent.parent / ".tmp" / "worktrees" / arm
    if not wt.exists():
        return None
    proc = subprocess.run(
        ["git", "-C", str(wt), "diff", "--numstat", "9e092bc", "--", "src/"],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        return None
    added = 0
    deleted = 0
    for line in proc.stdout.splitlines():
        parts = line.split("\t")
        if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
            added += int(parts[0])
            deleted += int(parts[1])
    return {"added": added, "deleted": deleted, "net_delta_loc": added - deleted}


def _rank_match(symbols: list[str], expect: list[str]) -> int | None:
    for idx, sym in enumerate(symbols[:5], 1):
        for exp in expect:
            if sym == exp or sym.endswith("." + exp):
                return idx
    return None


def evaluate_arm(arm: str, runs: int) -> dict[str, Any]:
    binary = arm_binary(arm)
    if not binary.exists():
        raise FileNotFoundError(f"missing binary for arm '{arm}': {binary}")

    env = isolated_env(arm)
    repos = ("cattrs", "clap", "engram-snap")
    work_repos: dict[str, Path] = {}
    build_stats: dict[str, Any] = {}

    for repo in repos:
        repo_dir = prepare_work_repo(arm, repo)
        build_args = ["build", "--root", str(repo_dir)]
        if arm == "opt-b":
            build_args.append("--embed")
        b_res = run_eg(binary, build_args, env=env, measure_rss=True)
        if b_res.returncode != 0:
            raise RuntimeError(f"build failed for {arm}/{repo}: {b_res.stderr}")
        db_path = repo_dir / ".engram" / "index.db"
        db_kib = round(db_path.stat().st_size / 1024.0, 2) if db_path.exists() else 0.0
        build_stats[repo] = {
            "wall_ms": b_res.wall_ms,
            "peak_rss_mb": b_res.peak_rss_mb,
            "index_db_kib": db_kib,
        }
        work_repos[repo] = repo_dir

    # Part (a): PR-Diff Scoped Scan across 15 commits
    pr_scans: list[dict[str, Any]] = []
    for commit in PR_DIFF_COMMITS:
        repo_dir = work_repos[commit["repo"]]
        files = [f for f in commit["files"] if (repo_dir / f).exists()]
        if not files:
            continue
        cmd = ["reuse", *files, "--explain", "--root", str(repo_dir)]
        res = run_eg(binary, cmd, env=env)
        cands = parse_reuse_candidates(res.stdout)
        pr_scans.append(
            {
                "repo": commit["repo"],
                "sha": commit["sha"],
                "files": files,
                "surfaced": len(cands),
                "by_confidence": {
                    lvl: sum(1 for c in cands if c["confidence"] == lvl)
                    for lvl in ("high", "medium", "low", "provisional")
                },
                "wall_ms": res.wall_ms,
            }
        )

    # Part (a): Full-Repo Audit + latency p50/p95 + Peak RSS
    full_audits: dict[str, Any] = {}
    for repo in repos:
        repo_dir = work_repos[repo]
        latencies: list[float] = []
        rss_samples: list[float] = []
        last_cands: list[dict[str, str]] = []
        use_all = arm in ("opt-a", "opt-b", "opt-c", "opt-d3")
        for i in range(runs):
            cmd = ["reuse"]
            if use_all:
                cmd.append("--all")
            cmd.extend(["--limit", "50", "--explain", "--root", str(repo_dir)])
            res = run_eg(binary, cmd, env=env, measure_rss=(i == 0))
            if i == 0 and use_all and res.returncode == 2 and "unexpected argument" in res.stderr.lower():
                use_all = False
                cmd = ["reuse", "--limit", "50", "--explain", "--root", str(repo_dir)]
                res = run_eg(binary, cmd, env=env, measure_rss=True)
            latencies.append(res.wall_ms)
            if res.peak_rss_mb is not None:
                rss_samples.append(res.peak_rss_mb)
            if i == 0:
                last_cands = parse_reuse_candidates(res.stdout)

        full_audits[repo] = {
            "surfaced": len(last_cands),
            "p50_ms": percentile(latencies, 50),
            "p95_ms": percentile(latencies, 95),
            "peak_rss_mb": max(rss_samples) if rss_samples else None,
            "by_confidence": {
                lvl: sum(1 for c in last_cands if c["confidence"] == lvl)
                for lvl in ("high", "medium", "low", "provisional")
            },
        }

    # Part (b): Pre-Write Discovery (N=40 queries)
    query_rows: list[dict[str, Any]] = []
    supports_files_flag = arm == "opt-c"
    for q in SEARCH_QUERIES:
        repo_dir = work_repos[q["repo"]]
        cmd = ["search", q["query"], "--limit", "5", "--root", str(repo_dir)]
        if q["kind"] == "file_anchored" and supports_files_flag:
            cmd.extend(["--files", q["file"]])
        res = run_eg(binary, cmd, env=env)
        if q["kind"] == "file_anchored" and supports_files_flag and res.returncode == 2 and "unexpected argument" in res.stderr.lower():
            supports_files_flag = False
            cmd = ["search", q["query"], "--limit", "5", "--root", str(repo_dir)]
            res = run_eg(binary, cmd, env=env)

        syms = parse_search_symbols(res.stdout)
        rank = _rank_match(syms, q["expect"])
        query_rows.append(
            {
                "id": q["id"],
                "kind": q["kind"],
                "repo": q["repo"],
                "hit_at_5": rank is not None,
                "rank": rank,
                "reciprocal_rank": round(1.0 / rank, 4) if rank else 0.0,
                "output_bytes": len(res.stdout.encode("utf-8")),
                "wall_ms": res.wall_ms,
            }
        )

    def _agg_search(rows: list[dict[str, Any]]) -> dict[str, Any]:
        n = len(rows)
        if n == 0:
            return {"n": 0, "recall_at_5": 0.0, "mrr": 0.0, "avg_output_bytes": 0.0}
        return {
            "n": n,
            "recall_at_5": round(sum(1 for r in rows if r["hit_at_5"]) / n, 4),
            "mrr": round(sum(r["reciprocal_rank"] for r in rows) / n, 4),
            "avg_output_bytes": round(sum(r["output_bytes"] for r in rows) / n, 1),
        }

    return {
        "arm": arm,
        "binary": str(binary),
        "worktree_src_delta_loc": _worktree_src_delta_loc(arm),
        "build_stats": build_stats,
        "pr_diff_scans": {
            "total_commits": len(pr_scans),
            "total_surfaced": sum(s["surfaced"] for s in pr_scans),
            "commits": pr_scans,
        },
        "full_repo_audits": full_audits,
        "search": {
            "overall": _agg_search(query_rows),
            "by_kind": {
                k: _agg_search([r for r in query_rows if r["kind"] == k])
                for k in ("lexical", "conceptual", "file_anchored")
            },
            "queries": query_rows,
        },
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--arms", default=",".join(DEFAULT_ARMS))
    ap.add_argument("--runs", type=int, default=15, help="Number of timed runs for p50/p95 full-repo audit")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--output", type=Path, default=RESULTS_DIR / "suite2.json")
    args = ap.parse_args()

    arms = [a.strip() for a in args.arms.split(",") if a.strip()]
    if args.dry_run:
        print(
            json.dumps(
                {
                    "dry_run": True,
                    "arms": arms,
                    "pr_diff_commits": len(PR_DIFF_COMMITS),
                    "search_queries": len(SEARCH_QUERIES),
                    "runs": args.runs,
                },
                indent=2,
            )
        )
        return 0

    results: dict[str, Any] = {"arms": {}}
    for arm in arms:
        results["arms"][arm] = evaluate_arm(arm, args.runs)

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(results, indent=2), encoding="utf-8")
    print(f"Wrote {args.output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
