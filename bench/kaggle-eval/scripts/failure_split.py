#!/usr/bin/env python3
"""Split engram-pack failures into retrieval misses and model failures.

Joins ``results/snapshot.json`` (ground truth + retrieval ceiling) with the
downloaded ``*.run.json`` scores. A miss is a retrieval miss when the engram
context did not contain the ground truth; otherwise it is a model reasoning or
formatting failure.

Usage:
    .venv/bin/python scripts/failure_split.py [--root .] [--out results/failure_split.md]
"""

import argparse
import json
import re
from collections import defaultdict
from pathlib import Path

SAMPLE_RE = re.compile(r"(impact|rootcause|reuse|memory)-\d+")
PARSE_RE = re.compile(r"parse_ok=(True|False)")


def load_scores(root: Path) -> list[dict]:
    rows = []
    for path in sorted(root.rglob("*.run.json")):
        if any(part in {".venv", ".git", "node_modules"} for part in path.parts):
            continue
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        model = (payload.get("modelVersion") or {}).get("slug") or "unknown"
        chat = next(
            (c for c in payload.get("conversations") or [] if str(c.get("id", "")).startswith("engram-pack|")),
            None,
        )
        if chat is None:
            continue
        match = SAMPLE_RE.search(str(chat["id"]))
        results = payload.get("results") or []
        score = 0.0
        if results and isinstance(results[0].get("numericResult"), dict):
            score = float(results[0]["numericResult"].get("value", 0.0))
        expectations = " ".join(str(a.get("expectation", "")) for a in payload.get("assertions") or [])
        parse_match = PARSE_RE.search(expectations)
        output_tokens = int((chat.get("metrics") or {}).get("outputTokens") or 0)
        category = str(chat["id"]).split("|")[1]
        caps = {"impact": 4096, "rootcause": 4096, "reuse": 6144, "memory": 4096}
        rows.append(
            {
                "model": model,
                "truncated": output_tokens >= caps.get(category, 4096),
                "sample_id": match.group(0) if match else str(chat["id"]),
                "score": score,
                "parse_ok": (parse_match.group(1) == "True") if parse_match else False,
            }
        )
    return rows


def classify(row: dict, ceiling: dict | None) -> str:
    if row["score"] >= 0.9999:
        return "solved"
    if not row["parse_ok"] and row.get("truncated"):
        return "truncated output (hit the token cap)"
    if not row["parse_ok"]:
        return "format failure (unparsable output)"
    if not ceiling:
        return "unscored (no ceiling)"
    if ceiling["recall"] >= 0.999 and ceiling["precision"] >= 0.999:
        return "reasoning failure (ground truth was in context)"
    return "retrieval miss (ground truth absent or noisy in context)"


def render_report(grouped: dict[str, list[dict]]) -> list[str]:
    lines = ["# engram-pack failure split", ""]
    lines += [
        "Each engram-pack miss is attributed with the $0 retrieval-ceiling report:",
        "the ground truth was present in the engram context (reasoning/format,",
        "fixable by prompting or a stronger model) or absent (retrieval, an eg",
        "limitation on this corpus).",
        "",
    ]
    for model in sorted(grouped):
        counts: dict[str, int] = defaultdict(int)
        for row in grouped[model]:
            counts[row["verdict"]] += 1
        total = len(grouped[model])
        lines += [f"## {model}", "", "| verdict | count | share |", "| --- | --- | --- |"]
        for verdict, count in sorted(counts.items(), key=lambda kv: -kv[1]):
            lines.append(f"| {verdict} | {count} | {count / total:.0%} |")
        misses = [
            r
            for r in grouped[model]
            if r["verdict"].startswith(("retrieval", "reasoning", "truncated", "format"))
        ]
        if misses:
            lines += ["", "Misses:", ""]
            for row in sorted(misses, key=lambda r: (r["verdict"], r["sample_id"])):
                lines.append(f"- `{row['sample_id']}` score={row['score']:.3f} — {row['verdict']}")
        lines.append("")
    return lines


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=".")
    parser.add_argument("--snapshot", default="results/snapshot.json")
    parser.add_argument("--out", default="results/failure_split.md")
    args = parser.parse_args()
    root = Path(args.root)

    snapshot_path = Path(args.snapshot)
    if not snapshot_path.is_file():
        raise SystemExit(f"missing {snapshot_path}")
    snapshot = json.loads(snapshot_path.read_text(encoding="utf-8"))
    ceiling = {row["sample_id"]: row.get("retrieval_ceiling") for row in snapshot["samples"]}

    scores = load_scores(root)
    if not scores:
        raise SystemExit("no engram-pack run files found")

    grouped: dict[str, list[dict]] = defaultdict(list)
    for row in scores:
        row["verdict"] = classify(row, ceiling.get(row["sample_id"]))
        grouped[row["model"]].append(row)
    lines = render_report(grouped)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(lines), encoding="utf-8")
    print(f"wrote {out} from {len(scores)} engram-pack runs ({len(grouped)} models)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
