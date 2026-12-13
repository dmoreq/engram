#!/usr/bin/env python3
"""Summarize v2 multi-turn *.run.json files into Markdown."""

import argparse
import json
import math
import random
import re
from collections import Counter, defaultdict
from datetime import datetime, timezone
from pathlib import Path

CATEGORIES = ("impact", "rootcause", "reuse", "memory")
SAMPLE_RE = re.compile(r"(impact|rootcause|reuse|memory)-\d+")
PARSE_RE = re.compile(r"parse_ok=(True|False)")
EXH_RE = re.compile(r"exhausted=(True|False)")
SEQ_RE = re.compile(r"seq=([^\s,]*(?:,[^\s]*)*)")
KV_INT_RE = {
    k: re.compile(rf"{k}=(\d+)")
    for k in ("turns", "tool_calls", "eg_calls", "read_calls", "grep_calls")
}
BOOTSTRAP_ROUNDS = 10000
BOOTSTRAP_SEED = 20261213


def load_runs(root: Path) -> list[dict]:
    rows = []
    source = root.name
    for path in sorted(root.rglob("*.run.json")):
        if any(part in {".venv", "node_modules", ".git"} for part in path.parts):
            continue
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        model = (payload.get("modelVersion") or {}).get("slug") or "unknown"
        chat = next((c for c in payload.get("conversations") or [] if "|" in str(c.get("id", ""))), None)
        if chat is None:
            continue
        arm, category, raw_sample = str(chat["id"]).split("|", 2)
        m = SAMPLE_RE.search(raw_sample)
        if not m:
            continue

        # Multi-turn: sum tokens, cost, latency, and max output_tokens across ALL requests.
        reqs = chat.get("requests") or []
        in_tok = 0
        out_tok = 0
        max_req_out = 0
        cost_nano = 0
        for req in reqs:
            mt = req.get("metrics") or {}
            in_tok += int(mt.get("inputTokens") or 0)
            ot = int(mt.get("outputTokens") or 0)
            out_tok += ot
            max_req_out = max(max_req_out, ot)
            cost_nano += int(mt.get("inputTokensCostNanodollars") or 0) + int(
                mt.get("outputTokensCostNanodollars") or 0
            )
        if not reqs:
            mt = chat.get("metrics") or {}
            in_tok = int(mt.get("inputTokens") or 0)
            out_tok = int(mt.get("outputTokens") or 0)
            max_req_out = out_tok
            cost_nano = int(mt.get("inputTokensCostNanodollars") or 0) + int(
                mt.get("outputTokensCostNanodollars") or 0
            )

        score = 0.0
        results = payload.get("results") or []
        if results and isinstance(results[0].get("numericResult"), dict):
            score = float(results[0]["numericResult"].get("value", 0.0))
        exp = " ".join(str(a.get("expectation", "")) for a in payload.get("assertions") or [])
        pm = PARSE_RE.search(exp)
        em = EXH_RE.search(exp)
        sm = SEQ_RE.search(exp)
        seq = [t for t in (sm.group(1).split(",") if sm else []) if t and t != "none"]
        kv = {k: (int(rx.search(exp).group(1)) if rx.search(exp) else 0) for k, rx in KV_INT_RE.items()}
        rows.append(
            {
                "model": model,
                "source": source,
                "arm": arm,
                "category": category,
                "sample_id": m.group(0),
                "score": score,
                "parse_ok": (pm.group(1) == "True") if pm else False,
                "exhausted": (em.group(1) == "True") if em else False,
                "seq": seq,
                "key_miss": ("key=False" in exp and "flag=True" in exp),
                "input_tokens": in_tok,
                "output_tokens": out_tok,
                "truncated": max_req_out >= 4096,
                "cost_usd": cost_nano / 1e9,
                **kv,
            }
        )
    return rows


def mean(vals: list[float]) -> float:
    return sum(vals) / len(vals) if vals else 0.0


def median(vals: list[float]) -> float:
    if not vals:
        return 0.0
    s = sorted(vals)
    mid = len(s) // 2
    return s[mid] if len(s) % 2 else (s[mid - 1] + s[mid]) / 2


def bootstrap_ci(deltas: list[float]) -> tuple[float, float]:
    if not deltas:
        return 0.0, 0.0
    rng = random.Random(BOOTSTRAP_SEED)
    means = sorted(sum(deltas[rng.randrange(len(deltas))] for _ in deltas) / len(deltas) for _ in range(BOOTSTRAP_ROUNDS))
    return means[int(0.025 * len(means))], means[int(0.975 * len(means)) - 1]


def paired(rows: list[dict], model: str, cat: str, arm: str) -> dict[tuple[str, str], dict]:
    """Key by (source, sample_id): sample ids repeat across corpora."""
    return {
        (r["source"], r["sample_id"]): r
        for r in rows
        if r["model"] == model and r["category"] == cat and r["arm"] == arm
    }


def render_model(rows: list[dict], model: str) -> list[str]:
    lines = [
        f"## {model}",
        "",
        "| category | n | base | engram | delta (pp) | 95% CI | W/T/L | in-tok base | in-tok eg | savings | turns (B/E) | eg_share | $/pass (B/E) | exh % (B/E) | parse err |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for cat in CATEGORIES:
        b = paired(rows, model, cat, "baseline-fs")
        e = paired(rows, model, cat, "engram-routed")
        shared = sorted(set(b) & set(e))
        if not shared:
            continue
        deltas = [e[s]["score"] - b[s]["score"] for s in shared]
        wins = sum(1 for d in deltas if d > 1e-9)
        losses = sum(1 for d in deltas if d < -1e-9)
        lo, hi = bootstrap_ci(deltas)
        bt = mean([b[s]["input_tokens"] for s in shared])
        et = mean([e[s]["input_tokens"] for s in shared])
        sav = 1 - et / bt if bt else 0.0
        cb = sum(b[s]["cost_usd"] for s in shared)
        ce = sum(e[s]["cost_usd"] for s in shared)
        sb = sum(b[s]["score"] for s in shared)
        se = sum(e[s]["score"] for s in shared)
        cpb = f"${cb / sb:.3f}" if sb else "n/a"
        cpe = f"${ce / se:.3f}" if se else "n/a"
        eg_tc = sum(e[s]["tool_calls"] for s in shared)
        eg_ec = sum(e[s]["eg_calls"] for s in shared)
        eg_share = eg_ec / eg_tc if eg_tc else 0.0
        merged = [b[s] for s in shared] + [e[s] for s in shared]
        exh_b = mean([float(b[s]["exhausted"]) for s in shared])
        exh_e = mean([float(e[s]["exhausted"]) for s in shared])
        perr = mean([float(not r["parse_ok"]) for r in merged])
        lines.append(
            f"| {cat} | {len(shared)} | {mean([b[s]['score'] for s in shared]):.3f} | {mean([e[s]['score'] for s in shared]):.3f} | "
            f"{100 * mean(deltas):+.1f} | [{100 * lo:+.1f}, {100 * hi:+.1f}] | {wins}/{len(shared) - wins - losses}/{losses} | "
            f"{bt:.0f} | {et:.0f} | {sav:.0%} | {median([b[s]['turns'] for s in shared]):.1f}/{median([e[s]['turns'] for s in shared]):.1f} | "
            f"{eg_share:.0%} | {cpb}/{cpe} | {exh_b:.0%}/{exh_e:.0%} | {perr:.0%} |"
        )
    core_deltas = []
    for cat in ("impact", "rootcause"):
        b = paired(rows, model, cat, "baseline-fs")
        e = paired(rows, model, cat, "engram-routed")
        for s in sorted(set(b) & set(e)):
            core_deltas.append(e[s]["score"] - b[s]["score"])
    if core_deltas:
        lo, hi = bootstrap_ci(core_deltas)
        lines += ["", f"Core groups (impact + rootcause, n={len(core_deltas)}): mean delta {100 * mean(core_deltas):+.1f} pp [{100 * lo:+.1f}, {100 * hi:+.1f}]."]
    lines.append("")
    return lines


def render_pooled_core(rows: list[dict]) -> list[str]:
    """Pooled impact+rootcause deltas across corpora, per model."""
    if len({r["source"] for r in rows}) < 2:
        return []
    lines = [
        "## Pooled core across repos (impact + rootcause)",
        "",
        "| model | n | mean delta (pp) | 95% CI |",
        "| --- | --- | --- | --- |",
    ]
    for model in sorted({r["model"] for r in rows}):
        deltas: list[float] = []
        for cat in ("impact", "rootcause"):
            b = paired(rows, model, cat, "baseline-fs")
            e = paired(rows, model, cat, "engram-routed")
            for key in sorted(set(b) & set(e), key=str):
                deltas.append(e[key]["score"] - b[key]["score"])
        if not deltas:
            continue
        lo, hi = bootstrap_ci(deltas)
        lines.append(f"| {model} | {len(deltas)} | {100 * mean(deltas):+.1f} | [{100 * lo:+.1f}, {100 * hi:+.1f}] |")
    lines.append("")
    return lines


def render_ablation(rows: list[dict]) -> list[str]:
    unrouted = [r for r in rows if r["arm"] == "engram-unrouted"]
    if not unrouted:
        return []
    lines = ["## Routing ablation (engram-unrouted)", "", "| model | category | n | score | in-tok | median turns | eg_share | parse err |", "| --- | --- | --- | --- | --- | --- | --- | --- |"]
    for model in sorted({r["model"] for r in unrouted}):
        for cat in CATEGORIES:
            sub = [r for r in unrouted if r["model"] == model and r["category"] == cat]
            if not sub:
                continue
            tc = sum(r["tool_calls"] for r in sub)
            ec = sum(r["eg_calls"] for r in sub)
            lines.append(
                f"| {model} | {cat} | {len(sub)} | {mean([r['score'] for r in sub]):.3f} | {mean([r['input_tokens'] for r in sub]):.0f} | "
                f"{median([r['turns'] for r in sub]):.1f} | {(ec / tc if tc else 0):.0%} | {mean([float(not r['parse_ok']) for r in sub]):.0%} |"
            )
    lines.append("")
    return lines


def render_sequences(rows: list[dict]) -> list[str]:
    """Tool-name frequencies and top full sequences per arm (v2.1 `seq=`)."""
    tracked = [r for r in rows if r["seq"] and r["arm"] in ("baseline-fs", "engram-routed")]
    if not tracked:
        return []
    lines = ["## Tool sequences (`seq=`)", "", "| arm | calls | tool mix (share) |", "| --- | --- | --- |"]
    for arm in ("baseline-fs", "engram-routed"):
        sub = [r for r in tracked if r["arm"] == arm]
        if not sub:
            continue
        counts = Counter(t for r in sub for t in r["seq"])
        total = sum(counts.values())
        mix = ", ".join(f"{tool} {n / total:.0%}" for tool, n in counts.most_common())
        lines.append(f"| {arm} | {total} | {mix} |")
    lines += ["", "| arm | top sequences | n |", "| --- | --- | --- |"]
    for arm in ("baseline-fs", "engram-routed"):
        sub = [r for r in tracked if r["arm"] == arm]
        if not sub:
            continue
        seq_counts = Counter(" -> ".join(r["seq"]) for r in sub)
        for seq, n in seq_counts.most_common(5):
            lines.append(f"| {arm} | `{seq}` | {n} |")
    lines.append("")
    return lines


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", action="append", default=None)
    parser.add_argument("--out", default="results/summary_v2.md")
    args = parser.parse_args()
    roots = [Path(r) for r in (args.root or ["."])]
    rows = [row for root in roots for row in load_runs(root)]
    if not rows:
        print(f"no *.run.json under {args.root}")
        return 1
    lines = [
        "# engram-eval-v2 summary (multi-turn)",
        "",
        f"Generated: {datetime.now(timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')}",
        "",
        "Delta is `engram-routed - baseline-fs` in percentage points, paired by sample; 95% pooled bootstrap CI (10,000 resamples).",
        "",
    ]
    sources = sorted({r["source"] for r in rows})
    for source in sources:
        sub = [r for r in rows if r["source"] == source]
        if len(sources) > 1:
            lines += [f"# Corpus: {source}", ""]
        for model in sorted({r["model"] for r in sub}):
            if any(r["arm"] in ("baseline-fs", "engram-routed") for r in sub if r["model"] == model):
                lines += render_model(sub, model)
    lines += render_pooled_core(rows)
    lines += render_ablation(rows)
    lines += render_sequences(rows)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(lines), encoding="utf-8")
    print(f"wrote {out} from {len(rows)} runs ({len({r['model'] for r in rows})} models), total cost: ${sum(r['cost_usd'] for r in rows):.4f}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
