#!/usr/bin/env python3
"""Summarize Kaggle Benchmarks *.run.json files into results/summary.md.

Deterministic aggregation only: paired score deltas in percentage points,
Win/Tie/Loss, 95% paired bootstrap CI, input-token savings, cost per solved
task, parse-error and truncation rates.

Usage:
    .venv/bin/python scripts/summarize_runs.py [--root .] [--out results/summary.md]
"""

import argparse
import itertools
import json
import math
import random
import re
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path

CATEGORIES = ("impact", "rootcause", "reuse", "memory")
ARMS = ("naive-grep", "engram-pack")
MAX_OUTPUT_TOKENS = {"impact": 4096, "rootcause": 4096, "reuse": 6144, "memory": 4096}
SAMPLE_RE = re.compile(r"(impact|rootcause|reuse|memory)-\d+")
PARSE_RE = re.compile(r"parse_ok=(True|False)")
SCORE_RE = re.compile(r"score=([0-9.]+)")
BOOTSTRAP_ROUNDS = 10000
BOOTSTRAP_SEED = 20261212


def load_runs(root: Path) -> list[dict]:
    rows = []
    for path in sorted(root.rglob("*.run.json")):
        if any(part in {".venv", "node_modules", ".git"} for part in path.parts):
            continue
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        model = (payload.get("modelVersion") or {}).get("slug") or "unknown"
        conversations = payload.get("conversations") or []
        chat = next((c for c in conversations if "|" in str(c.get("id", ""))), None)
        if chat is None:
            continue
        conv_id = str(chat["id"])
        arm, category, raw_sample = conv_id.split("|", 2)
        match = SAMPLE_RE.search(raw_sample)
        if not match:
            continue
        metrics = chat.get("metrics") or {}
        score = 0.0
        results = payload.get("results") or []
        if results and isinstance(results[0].get("numericResult"), dict):
            score = float(results[0]["numericResult"].get("value", 0.0))
        expectations = " ".join(str(a.get("expectation", "")) for a in payload.get("assertions") or [])
        parse_match = PARSE_RE.search(expectations)
        output_tokens = int(metrics.get("outputTokens") or 0)
        rows.append(
            {
                "model": model,
                "arm": arm,
                "category": category,
                "sample_id": match.group(0),
                "score": score,
                "parse_ok": (parse_match.group(1) == "True") if parse_match else False,
                "input_tokens": int(metrics.get("inputTokens") or 0),
                "output_tokens": output_tokens,
                "truncated": output_tokens >= MAX_OUTPUT_TOKENS.get(category, 1024),
                "cost_usd": (
                    int(metrics.get("inputTokensCostNanodollars") or 0)
                    + int(metrics.get("outputTokensCostNanodollars") or 0)
                )
                / 1e9,
            }
        )
    return rows


def paired(rows: list[dict], model: str, category: str, arm: str) -> dict[str, dict]:
    return {
        r["sample_id"]: r
        for r in rows
        if r["model"] == model and r["category"] == category and r["arm"] == arm
    }


def bootstrap_ci(deltas: list[float]) -> tuple[float, float]:
    if not deltas:
        return 0.0, 0.0
    rng = random.Random(BOOTSTRAP_SEED)
    means = []
    for _ in range(BOOTSTRAP_ROUNDS):
        sample = [deltas[rng.randrange(len(deltas))] for _ in deltas]
        means.append(sum(sample) / len(sample))
    means.sort()
    lo = means[int(0.025 * len(means))]
    hi = means[int(0.975 * len(means)) - 1]
    return lo, hi


def mean(values: list[float]) -> float:
    return sum(values) / len(values) if values else 0.0


def fmt(value: float, digits: int = 3) -> str:
    return f"{value:.{digits}f}"


def cost(value: float) -> str:
    return "n/a" if math.isinf(value) else f"${value:.3f}"


def category_block(rows: list[dict], model: str, category: str) -> dict | None:
    base = paired(rows, model, category, "naive-grep")
    treat = paired(rows, model, category, "engram-pack")
    shared = sorted(set(base) & set(treat))
    if not shared:
        return None
    deltas = [treat[s]["score"] - base[s]["score"] for s in shared]
    wins = sum(1 for d in deltas if d > 1e-9)
    losses = sum(1 for d in deltas if d < -1e-9)
    base_tokens = mean([base[s]["input_tokens"] for s in shared])
    treat_tokens = mean([treat[s]["input_tokens"] for s in shared])
    savings = 1 - treat_tokens / base_tokens if base_tokens else 0.0
    cost_base = sum(base[s]["cost_usd"] for s in shared)
    cost_treat = sum(treat[s]["cost_usd"] for s in shared)
    score_base = sum(base[s]["score"] for s in shared)
    score_treat = sum(treat[s]["score"] for s in shared)
    lo, hi = bootstrap_ci(deltas)
    merged = [base[s] for s in shared] + [treat[s] for s in shared]
    return {
        "n": len(shared),
        "score_naive": mean([base[s]["score"] for s in shared]),
        "score_engram": mean([treat[s]["score"] for s in shared]),
        "delta_pp": 100 * mean(deltas),
        "ci_low_pp": 100 * lo,
        "ci_high_pp": 100 * hi,
        "wins": wins,
        "ties": len(shared) - wins - losses,
        "losses": losses,
        "tokens_naive": base_tokens,
        "tokens_engram": treat_tokens,
        "savings": savings,
        "cost_naive": cost_base,
        "cost_engram": cost_treat,
        "cost_per_pass_naive": cost_base / score_base if score_base else math.inf,
        "cost_per_pass_engram": cost_treat / score_treat if score_treat else math.inf,
        "parse_error": mean([float((not r["parse_ok"]) and (not r["truncated"])) for r in merged]),
        "truncated": mean([float(r["truncated"]) for r in merged]),
    }


def render_row(category: str, block: dict) -> str:
    return (
        "| {cat} | {n} | {sn} | {se} | {d:+.1f} | [{lo:+.1f}, {hi:+.1f}] | {w}/{t}/{l} | "
        "{tn:.0f} | {te:.0f} | {sv:.0%} | {cpn} | {cpe} | {pe:.0%} | {tr:.0%} |".format(
            cat=category,
            n=block["n"],
            sn=fmt(block["score_naive"]),
            se=fmt(block["score_engram"]),
            d=block["delta_pp"],
            lo=block["ci_low_pp"],
            hi=block["ci_high_pp"],
            w=block["wins"],
            t=block["ties"],
            l=block["losses"],
            tn=block["tokens_naive"],
            te=block["tokens_engram"],
            sv=block["savings"],
            cpn=cost(block["cost_per_pass_naive"]),
            cpe=cost(block["cost_per_pass_engram"]),
            pe=block["parse_error"],
            tr=block["truncated"],
        )
    )


def render_model(rows: list[dict], model: str) -> list[str]:
    lines = [
        f"## {model}",
        "",
        "| category | n | naive | engram | delta (pp) | 95% CI | W/T/L | in-tok naive | in-tok engram | savings | $/pass naive | $/pass engram | parse err | truncated |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for category in CATEGORIES:
        block = category_block(rows, model, category)
        if block:
            lines.append(render_row(category, block))
    core_deltas: list[float] = []
    for cat in ("impact", "rootcause"):
        base = paired(rows, model, cat, "naive-grep")
        treat = paired(rows, model, cat, "engram-pack")
        for s in sorted(set(base) & set(treat)):
            core_deltas.append(treat[s]["score"] - base[s]["score"])
    if core_deltas:
        lo, hi = bootstrap_ci(core_deltas)
        delta = 100 * mean(core_deltas)
        lines += [
            "",
            f"Core groups (impact + rootcause, n={len(core_deltas)}): mean delta {delta:+.1f} pp "
            f"[{100 * lo:+.1f}, {100 * hi:+.1f}], target >= +15 pp.",
        ]
    lines.append("")
    return lines


def render(rows: list[dict], meta: dict | None) -> str:
    lines = [
        "# engram-eval-bench summary",
        "",
        f"Generated: {datetime.now(timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')}",
        "",
    ]
    if meta:
        lines += [
            f"- Corpus: {meta.get('repo')} @ `{meta.get('commit')}`",
            f"- eg: {meta.get('eg_version')}",
            f"- Corpus SHA-256: `{meta.get('corpus_sha256')}`",
            f"- Snapshot built: {meta.get('generated_utc')}",
            "",
        ]
    lines += [
        "Delta is `engram-pack - naive-grep` in percentage points, paired by sample;",
        "the CI is a 95% paired bootstrap over 10,000 resamples.",
        "",
    ]
    for model in sorted({r["model"] for r in rows}):
        lines += render_model(rows, model)
    blind_rows = [r for r in rows if r["arm"] == "blind"]
    if blind_rows:
        lines += [
            "## Blind probe (anti-memorization)",
            "",
            "| model | category | n | blind score |",
            "| --- | --- | --- | --- |",
        ]
        for model in sorted({r["model"] for r in blind_rows}):
            for cat in CATEGORIES:
                sub = [r["score"] for r in blind_rows if r["model"] == model and r["category"] == cat]
                if sub:
                    lines.append(f"| {model} | {cat} | {len(sub)} | {mean(sub):.3f} |")
        lines.append("")
    lines += [
        "## Failure split",
        "",
        "For every engram-pack miss, compare `results/snapshot_report.md`:",
        "a retrieval miss (gt absent from context) is an engram limitation; a",
        "present-but-wrong answer is a model reasoning or formatting failure.",
        "",
    ]
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=".", help="directory scanned for *.run.json")
    parser.add_argument("--snapshot", default="results/snapshot.json")
    parser.add_argument("--out", default="results/summary.md")
    args = parser.parse_args()

    root = Path(args.root)
    rows = load_runs(root)
    if not rows:
        print(f"no *.run.json under {root}")
        return 1
    meta = None
    snapshot = Path(args.snapshot)
    if snapshot.is_file():
        meta = json.loads(snapshot.read_text(encoding="utf-8")).get("meta")
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(render(rows, meta), encoding="utf-8")
    print(f"wrote {out} from {len(rows)} runs ({len({r['model'] for r in rows})} models)")
    print(f"total cost: ${sum(r['cost_usd'] for r in rows):.4f}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
