#!/usr/bin/env python3
"""Summarize Antigravity Arm A4 steering ablation (engram-eval-steering-v16) *.run.json files."""

from __future__ import annotations

import argparse
import json
import math
import random
import re
from pathlib import Path

META_RE = re.compile(r"meta=([^|\s]+)\|([^|\s]+)\|([^|\s]+)\|([^\s]+)")
PARSE_RE = re.compile(r"parse_ok=(True|False)")
SEQ_RE = re.compile(r"seq=([^\s]+)")
KV_INT_RE = {
    k: re.compile(rf"{k}=(\d+)")
    for k in ("turns", "tool_calls", "eg_calls", "grep_calls", "redirects", "retry_escapes", "false_blocks")
}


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
        return {"mean_diff": 0.0, "ci95": [0.0, 0.0]}
    rng = random.Random(seed)
    diffs = [a[i] - b[i] for i in range(n)]
    boots = sorted(sum(diffs[rng.randrange(n)] for _ in range(n)) / n for _ in range(resamples))
    return {
        "mean_diff": round(sum(diffs) / n, 4),
        "ci95": [round(boots[int(0.025 * resamples)], 4), round(boots[int(0.975 * resamples)], 4)],
    }


def load_runs(root: Path) -> list[dict]:
    rows = []
    for path in sorted(root.rglob("*.run.json")):
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        model = (payload.get("modelVersion") or {}).get("slug") or "unknown"
        chats = [c for c in payload.get("conversations") or [] if "|" in str(c.get("id", ""))]
        if not chats:
            continue
        in_tok = out_tok = cost_nano = 0
        for req in (r for chat in chats for r in (chat.get("requests") or [chat])):
            mt = req.get("metrics") or {}
            in_tok += int(mt.get("inputTokens") or 0)
            out_tok += int(mt.get("outputTokens") or 0)
            cost_nano += int(mt.get("inputTokensCostNanodollars") or 0) + int(mt.get("outputTokensCostNanodollars") or 0)
        exp = " ".join(str(a.get("expectation", "")) for a in payload.get("assertions") or [])
        mm = META_RE.search(exp)
        if not mm:
            continue
        repo, sample_id, arm, category = mm.groups()
        score = 0.0
        results = payload.get("results") or []
        if results and isinstance(results[0].get("numericResult"), dict):
            score = float(results[0]["numericResult"].get("value", 0.0))
        pm = PARSE_RE.search(exp)
        kv = {k: (int(rx.search(exp).group(1)) if rx.search(exp) else 0) for k, rx in KV_INT_RE.items()}
        rows.append({
            "model": model,
            "key": f"{repo}:{sample_id}",
            "repo": repo,
            "sample_id": sample_id,
            "arm": arm,
            "category": category,
            "score": score,
            "parse_ok": bool(pm and pm.group(1) == "True"),
            "input_tokens": in_tok,
            "output_tokens": out_tok,
            "cost_usd": cost_nano / 1e9,
            **kv,
        })
    return rows


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", required=True)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()

    rows = load_runs(Path(args.root))
    models = sorted({r["model"] for r in rows})
    summary: dict = {}
    comparisons: dict = {}
    for m in models:
        summary[m] = {}
        amap: dict[str, dict[str, dict]] = {}
        for arm in ("A0", "A1", "A4"):
            ar = [r for r in rows if r["model"] == m and r["arm"] == arm]
            amap[arm] = {r["key"]: r for r in ar}
            n = len(ar)
            eg_tot = sum(r["eg_calls"] for r in ar)
            grep_tot = sum(r["grep_calls"] for r in ar)
            redir_tot = sum(r["redirects"] for r in ar)
            summary[m][arm] = {
                "n": n,
                "mean_score": round(sum(r["score"] for r in ar) / max(1, n), 4),
                "parse_ok_rate": round(sum(1 for r in ar if r["parse_ok"]) / max(1, n), 4),
                "eg_calls": eg_tot,
                "grep_calls": grep_tot,
                "effective_eg_adoption": round((eg_tot + redir_tot) / max(1, eg_tot + redir_tot + grep_tot), 4),
                "voluntary_eg_share": round(eg_tot / max(1, eg_tot + grep_tot), 4),
                "redirects": redir_tot,
                "retry_escapes": sum(r["retry_escapes"] for r in ar),
                "false_blocks": sum(r["false_blocks"] for r in ar),
                "mean_input_tokens": round(sum(r["input_tokens"] for r in ar) / max(1, n), 1),
                "mean_tool_calls": round(sum(r["tool_calls"] for r in ar) / max(1, n), 2),
                "mean_turns": round(sum(r["turns"] for r in ar) / max(1, n), 2),
                "total_cost_usd": round(sum(r["cost_usd"] for r in ar), 4),
            }
        comparisons[m] = {}
        for a, b in (("A1", "A0"), ("A4", "A0"), ("A4", "A1")):
            common = sorted(set(amap.get(a, {})) & set(amap.get(b, {})))
            comparisons[m][f"{a}_vs_{b}"] = {
                "n": len(common),
                "score_delta": paired_bootstrap_ci([amap[a][k]["score"] for k in common], [amap[b][k]["score"] for k in common]),
            }

    out_doc = {
        "eg_version": "eg 1.6.0",
        "total_episodes": len(rows),
        "total_cost_usd": round(sum(r["cost_usd"] for r in rows), 4),
        "summary": summary,
        "comparisons": comparisons,
    }
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(out_doc, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote steering summary ({len(rows)} eps, ${out_doc['total_cost_usd']})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
