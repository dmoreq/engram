#!/usr/bin/env python3
"""Summarize Track C v6 (engram-eval-arch-v16) *.run.json files into C1/C2 baseline JSONs."""

from __future__ import annotations

import argparse
import json
import math
import random
import re
from collections import defaultdict
from pathlib import Path

META_RE = re.compile(r"meta=([^|\s]+)\|([^|\s]+)\|([^|\s]+)\|([^\s]+)")
PARSE_RE = re.compile(r"parse_ok=(True|False)")
SEQ_RE = re.compile(r"seq=([^\s]+)")
KV_INT_RE = {k: re.compile(rf"{k}=(\d+)") for k in ("turns", "tool_calls", "eg_calls")}


def wilson_ci(k: int, n: int, z: float = 1.959963984540054) -> list[float]:
    if n <= 0:
        return [0.0, 0.0, 0.0]
    p = k / n
    d = 1.0 + (z * z) / n
    c = (p + (z * z) / (2 * n)) / d
    h = (z * math.sqrt((p * (1 - p) + (z * z) / (4 * n)) / n)) / d
    return [round(p, 4), round(max(0.0, c - h), 4), round(min(1.0, c + h), 4)]


def paired_bootstrap_ci(a: list[float], b: list[float], resamples: int = 10000, seed: int = 42) -> dict:
    n = min(len(a), len(b))
    if n == 0:
        return {"mean_diff": 0.0, "ci95": [0.0, 0.0], "win": 0, "tie": 0, "loss": 0}
    rng = random.Random(seed)
    diffs = [a[i] - b[i] for i in range(n)]
    boots = sorted(sum(diffs[rng.randrange(n)] for _ in range(n)) / n for _ in range(resamples))
    return {
        "mean_diff": round(sum(diffs) / n, 4),
        "ci95": [round(boots[int(0.025 * resamples)], 4), round(boots[int(0.975 * resamples)], 4)],
        "win": sum(1 for d in diffs if d > 0),
        "tie": sum(1 for d in diffs if d == 0),
        "loss": sum(1 for d in diffs if d < 0),
    }


def exact_mcnemar_p(a: list[bool], b: list[bool]) -> float:
    n10 = sum(1 for x, y in zip(a, b) if x and not y)
    n01 = sum(1 for x, y in zip(a, b) if not x and y)
    n = n10 + n01
    if n == 0:
        return 1.0
    k = min(n10, n01)
    p = sum(math.comb(n, i) for i in range(k + 1)) * (0.5**n) * 2.0
    return round(min(1.0, p), 4)


def load_runs(root: Path) -> list[dict]:
    rows = []
    for path in sorted(root.rglob("*.run.json")):
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        model = (payload.get("modelVersion") or {}).get("slug") or "unknown"
        chat = next((c for c in payload.get("conversations") or [] if "|" in str(c.get("id", ""))), None)
        if chat is None:
            continue
        in_tok = out_tok = cost_nano = 0
        for req in chat.get("requests") or []:
            mt = req.get("metrics") or {}
            in_tok += int(mt.get("inputTokens") or 0)
            out_tok += int(mt.get("outputTokens") or 0)
            cost_nano += int(mt.get("inputTokensCostNanodollars") or 0) + int(mt.get("outputTokensCostNanodollars") or 0)
        exp = " ".join(str(a.get("expectation", "")) for a in payload.get("assertions") or [])
        mm = META_RE.search(exp)
        if not mm:
            continue
        task_id, suite, arm, category = mm.groups()
        score = 0.0
        results = payload.get("results") or []
        if results and isinstance(results[0].get("numericResult"), dict):
            score = float(results[0]["numericResult"].get("value", 0.0))
        pm = PARSE_RE.search(exp)
        sm = SEQ_RE.search(exp)
        kv = {k: (int(rx.search(exp).group(1)) if rx.search(exp) else 0) for k, rx in KV_INT_RE.items()}
        rows.append({
            "model": model,
            "task_id": task_id,
            "suite": suite,
            "arm": arm,
            "category": category,
            "correct": score >= 1.0,
            "parse_ok": bool(pm and pm.group(1) == "True"),
            "input_tokens": in_tok,
            "output_tokens": out_tok,
            "cost_usd": cost_nano / 1e9,
            "seq": [t for t in (sm.group(1).split(",") if sm else []) if t and t != "none"],
            **kv,
        })
    return rows


def summarize_suite(rows: list[dict], suite: str, arms: list[str]) -> dict:
    srows = [r for r in rows if r["suite"] == suite]
    models = sorted({r["model"] for r in srows})
    summary: dict = {}
    comparisons: dict = {}
    by_cat: dict = defaultdict(lambda: defaultdict(list))

    for m in models:
        summary[m] = {}
        arm_map: dict[str, dict[str, dict]] = {}
        for arm in arms:
            ar = [r for r in srows if r["model"] == m and r["arm"] == arm]
            arm_map[arm] = {r["task_id"]: r for r in ar}
            n = len(ar)
            corr = sum(1 for r in ar if r["correct"])
            summary[m][arm] = {
                "n": n,
                "accuracy_wilson95": wilson_ci(corr, n),
                "parse_ok_rate": round(sum(1 for r in ar if r["parse_ok"]) / max(1, n), 4),
                "mean_tool_calls": round(sum(r["tool_calls"] for r in ar) / max(1, n), 2),
                "mean_eg_calls": round(sum(r["eg_calls"] for r in ar) / max(1, n), 2),
                "mean_input_tokens": round(sum(r["input_tokens"] for r in ar) / max(1, n), 1),
                "mean_output_tokens": round(sum(r["output_tokens"] for r in ar) / max(1, n), 1),
                "total_cost_usd": round(sum(r["cost_usd"] for r in ar), 4),
            }
            for r in ar:
                by_cat[r["category"]][arm].append(r)

        comparisons[m] = {}
        pairs = [("engram-arch", "baseline-fs"), ("engram-arch", "engram-nav"), ("engram-nav", "baseline-fs")] if "engram-nav" in arms else [("engram-arch", "baseline-fs")]
        for a, b in pairs:
            common = sorted(set(arm_map.get(a, {})) & set(arm_map.get(b, {})))
            avec = [bool(arm_map[a][tid]["correct"]) for tid in common]
            bvec = [bool(arm_map[b][tid]["correct"]) for tid in common]
            comparisons[m][f"{a}_vs_{b}"] = {
                "n": len(common),
                "bootstrap_acc": paired_bootstrap_ci([float(x) for x in avec], [float(y) for y in bvec]),
                "exact_mcnemar_p": exact_mcnemar_p(avec, bvec),
            }

    # Pooled across models
    pooled_arm = {arm: [r for r in srows if r["arm"] == arm] for arm in arms}
    pooled_summary = {}
    for arm, ar in pooled_arm.items():
        n = len(ar)
        corr = sum(1 for r in ar if r["correct"])
        pooled_summary[arm] = {
            "n": n,
            "accuracy_wilson95": wilson_ci(corr, n),
            "parse_ok_rate": round(sum(1 for r in ar if r["parse_ok"]) / max(1, n), 4),
            "mean_tool_calls": round(sum(r["tool_calls"] for r in ar) / max(1, n), 2),
            "mean_input_tokens": round(sum(r["input_tokens"] for r in ar) / max(1, n), 1),
            "total_cost_usd": round(sum(r["cost_usd"] for r in ar), 4),
        }

    cat_summary = {}
    for cat, amap in sorted(by_cat.items()):
        cat_summary[cat] = {
            arm: {
                "n": len(rs),
                "correct": sum(1 for r in rs if r["correct"]),
                "acc": round(sum(1 for r in rs if r["correct"]) / max(1, len(rs)), 4),
            }
            for arm, rs in amap.items()
        }

    return {
        "suite": suite,
        "eg_version": "eg 1.6.0",
        "total_episodes": len(srows),
        "total_cost_usd": round(sum(r["cost_usd"] for r in srows), 4),
        "summary": summary,
        "pooled_summary": pooled_summary,
        "comparisons": comparisons,
        "by_category": cat_summary,
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", required=True)
    ap.add_argument("--out-c1", required=True)
    ap.add_argument("--out-c2", required=True)
    args = ap.parse_args()

    rows = load_runs(Path(args.root))
    c1 = summarize_suite(rows, "c1", ["baseline-fs", "engram-nav", "engram-arch"])
    c2 = summarize_suite(rows, "c2", ["baseline-fs", "engram-arch"])
    Path(args.out_c1).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out_c1).write_text(json.dumps(c1, indent=2) + "\n", encoding="utf-8")
    Path(args.out_c2).write_text(json.dumps(c2, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote C1 ({c1['total_episodes']} eps, ${c1['total_cost_usd']}) and C2 ({c2['total_episodes']} eps, ${c2['total_cost_usd']})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
