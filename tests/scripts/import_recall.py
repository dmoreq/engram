#!/usr/bin/env python3
"""F7 real-corpus import recall gate.

Reads a frozen JSONL set of source-verified import rows:
  {"repo": "vihap"|"eg"|"finguard", "file": "...", "line": N, "target": "..."}
and checks that `eg imports <file>` emits `file:line target`. GT was built from
the source ASTs (Python `ast`, tree-sitter Rust/TS) before measuring eg, not
from eg output.

Usage:
    python3 tests/scripts/import_recall.py \
      --pairs bench/baselines/import-gt.jsonl \
      --eg-root <eg> --vihap-root <vihap> --finguard-root <finguard> <binary>
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from precision_recall import wilson

IMPORT_TOKENS = ("import", "use ", "require(", "from ", "export ")


def leaf_in_import_block(lines: list[str], start: int, leaf: str) -> bool:
    """Support multi-line Python/Rust/TS import statement spans."""
    if leaf in lines[start]:
        return True
    balance = lines[start].count("(") + lines[start].count("{")
    balance -= lines[start].count(")") + lines[start].count("}")
    for line in lines[start + 1 : start + 200]:
        if leaf in line:
            return True
        balance += line.count("(") + line.count("{")
        balance -= line.count(")") + line.count("}")
        if balance <= 0 or line.rstrip().endswith(";"):
            break
    return False


def data_lines(stdout: str) -> list[str]:
    return [
        line
        for line in stdout.splitlines()
        if not line.startswith("eg:") and not line.startswith("showing ")
    ]


def run_imports(binary: str, file: str, root: str) -> subprocess.CompletedProcess:
    """Invoke `eg imports <file> --root <root>` once and return the raw result."""
    return subprocess.run(
        [binary, "imports", file, "--root", root],
        capture_output=True,
        text=True,
    )


def collect_misses(
    binary: str, rows: list[dict], roots: dict[str, str]
) -> tuple[int, set[str]]:
    """Recall half: count rows whose expected `file:line target` is emitted."""
    hits = 0
    missed: set[str] = set()
    for row in rows:
        root = roots.get(row["repo"], "")
        if not root:
            missed.add(f"{row['repo']}: no root supplied")
            continue
        proc = run_imports(binary, row["file"], root)
        expected = f"{row['file']}:{row['line']} {row['target']}"
        if proc.returncode == 0 and expected in data_lines(proc.stdout):
            hits += 1
        else:
            missed.add(expected)
    return hits, missed


def classify_import_row(text: str, source_lines: list[str]) -> tuple[int, int]:
    """Return (emitted, supported) for one `path:line target` output row."""
    parts = text.split(" ", 1)
    if len(parts) != 2 or ":" not in parts[0]:
        return 0, 0
    path, line_no = parts[0].rsplit(":", 1)
    target = parts[1]
    try:
        text_line = source_lines[int(line_no) - 1]
    except (IndexError, ValueError):
        return 1, 0
    if not any(token in text_line.lower() for token in IMPORT_TOKENS):
        return 1, 0
    leaf = target.rsplit(".", 1)[-1]
    supported = leaf_in_import_block(source_lines, int(line_no) - 1, leaf)
    return 1, int(supported)


def verify_import_lines(
    binary: str, rows: list[dict], roots: dict[str, str]
) -> tuple[int, int]:
    """Precision half of G24: emitted rows for a GT file must sit on an
    import-shaped source line naming the target leaf. This is source evidence,
    not a restatement of the frozen rows."""
    files = sorted({row["file"] for row in rows if roots.get(row["repo"])})
    emitted = 0
    supported = 0
    for file in files:
        repo = next(row["repo"] for row in rows if row["file"] == file)
        proc = run_imports(binary, file, roots[repo])
        if proc.returncode != 0:
            continue
        source_lines = (Path(roots[repo]) / file).read_text(
            encoding="utf-8", errors="ignore"
        ).splitlines()
        for text in data_lines(proc.stdout):
            emitted_delta, supported_delta = classify_import_row(text, source_lines)
            emitted += emitted_delta
            supported += supported_delta
    return emitted, supported


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--pairs", required=True)
    ap.add_argument("--eg-root", required=True)
    ap.add_argument("--vihap-root", required=True)
    ap.add_argument("--finguard-root", default="")
    ap.add_argument("--min-recall", type=float, default=0.90)
    ap.add_argument("--min-precision", type=float, default=0.90)
    ap.add_argument("binary")
    args = ap.parse_args()
    roots = {
        "eg": args.eg_root,
        "aw": args.eg_root,
        "vihap": args.vihap_root,
        "finguard": args.finguard_root,
    }
    rows = [
        json.loads(line)
        for line in Path(args.pairs).read_text().splitlines()
        if line.strip()
    ]
    hits, missed = collect_misses(args.binary, rows, roots)
    recall, lo, hi = wilson(hits, len(rows))
    emitted, supported = verify_import_lines(args.binary, rows, roots)
    precision, plo, phi = wilson(supported, emitted) if emitted else (0.0, 0.0, 0.0)
    print("| repo | file:line -> target | ok |")
    print("|------|---------------------|----|")
    for row in rows:
        expected = f"{row['file']}:{row['line']} {row['target']}"
        print(f"| {row['repo']} | {expected} | {'FAIL' if expected in missed else 'OK'} |")
    for miss in sorted(missed):
        print(f"MISS: {miss}", file=sys.stderr)
    print(f"\nrecall: {hits}/{len(rows)} = {recall:.3f} "
          f"(Wilson 95% {lo:.3f}-{hi:.3f}; gate >= {args.min_recall:.2f})")
    print(f"precision: {supported}/{emitted} = {precision:.3f} "
          f"(Wilson 95% {plo:.3f}-{phi:.3f}; gate >= {args.min_precision:.2f})")
    return 0 if recall >= args.min_recall and precision >= args.min_precision else 1


if __name__ == "__main__":
    sys.exit(main())
