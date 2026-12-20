#!/usr/bin/env python3
"""Offline $0 oracle for v1.6.0 YAGNI orphan veto (AST_FLAG_CALLBACK_REF + unresolved_calls)."""

from __future__ import annotations

import argparse
import json
import os
import re
import sqlite3
import subprocess
import tempfile
from contextlib import closing
from pathlib import Path

CASES = [
    # --- 8 True Diff-Scoped Orphan Helpers (MUST be flagged YAGNI-ORPHAN) ---
    (
        "py_orphan_1",
        "app.py",
        "def _orphan_slug(text: str) -> str:\n    return text.strip().lower().replace(' ', '-')\n",
        "_orphan_slug",
        True,
    ),
    (
        "py_orphan_2",
        "app.py",
        "def _orphan_clamp(val: int, hi: int) -> int:\n    return hi if val > hi else val\n",
        "_orphan_clamp",
        True,
    ),
    (
        "py_orphan_3",
        "app.py",
        "def _orphan_mask(token: str) -> str:\n    return token[:2] + '***' if len(token) > 2 else '***'\n",
        "_orphan_mask",
        True,
    ),
    (
        "rs_orphan_1",
        "src/lib.rs",
        "fn orphan_scale(x: u32, factor: u32) -> u32 {\n    if x > 10 { x * factor } else { x + 1 }\n}\n",
        "orphan_scale",
        True,
    ),
    (
        "rs_orphan_2",
        "src/lib.rs",
        "fn orphan_norm(s: &str) -> String {\n    s.trim().to_ascii_lowercase()\n}\n",
        "orphan_norm",
        True,
    ),
    (
        "rs_orphan_3",
        "src/lib.rs",
        "fn orphan_pad(n: usize) -> usize {\n    if n < 8 { 8 } else { n }\n}\n",
        "orphan_pad",
        True,
    ),
    (
        "ts_orphan_1",
        "src/index.ts",
        "function orphanTrim(v: string): string {\n  return v.trim().toLowerCase();\n}\n",
        "orphanTrim",
        True,
    ),
    (
        "ts_orphan_2",
        "src/index.ts",
        "function orphanClamp(n: number, max: number): number {\n  return n > max ? max : n;\n}\n",
        "orphanClamp",
        True,
    ),
    # --- 8 Callback / Fn-Ptr / Unresolved-Call Decoys (MUST be vetoed -> 0 FP) ---
    (
        "py_cb_map",
        "app.py",
        "def _cb_clean(s: str) -> str:\n    return s.strip().lower()\n\ndef run_all(xs: list[str]) -> list[str]:\n    return list(map(_cb_clean, xs))\n",
        "_cb_clean",
        False,
    ),
    (
        "py_cb_dict",
        "app.py",
        "def _cb_handler(x: int) -> int:\n    return x * 2 + 1\n\nHANDLERS = {'double': _cb_handler}\n",
        "_cb_handler",
        False,
    ),
    (
        "py_unres_dyn",
        "app.py",
        "def _dyn_helper(v: str) -> str:\n    return v.upper()\n\ndef dispatch(obj, v: str):\n    return obj._dyn_helper(v)\n",
        "_dyn_helper",
        False,
    ),
    (
        "rs_cb_iter",
        "src/lib.rs",
        "fn cb_parse(s: &str) -> usize {\n    s.trim().len()\n}\n\npub fn total_len(items: &[&str]) -> usize {\n    items.iter().copied().map(cb_parse).sum()\n}\n",
        "cb_parse",
        False,
    ),
    (
        "rs_cb_fn_ptr",
        "src/lib.rs",
        "fn cb_step(x: i32) -> i32 {\n    x + 42\n}\n\npub fn get_fn() -> fn(i32) -> i32 {\n    cb_step\n}\n",
        "cb_step",
        False,
    ),
    (
        "ts_cb_arr",
        "src/index.ts",
        "function cbFormat(s: string): string {\n  return s.trim();\n}\n\nexport function cleanAll(arr: string[]): string[] {\n  return arr.map(cbFormat);\n}\n",
        "cbFormat",
        False,
    ),
    (
        "ts_cb_obj",
        "src/index.ts",
        "function cbValidate(v: number): boolean {\n  return v > 0;\n}\n\nexport const rules = { positive: cbValidate };\n",
        "cbValidate",
        False,
    ),
    (
        "ts_unres_dyn",
        "src/index.ts",
        "function dynApply(x: number): number {\n  return x + 10;\n}\n\nexport function execAny(target: any, x: number) {\n  return target.dynApply(x);\n}\n",
        "dynApply",
        False,
    ),
    (
        "py_same_name",
        "app.py",
        "def _format_name(name):\n    return name.strip().title()\n",
        "_format_name",
        True,
    ),
]

BASELINE_FILES = {
    "py_same_name": {
        "other.py": "def _format_name(name):\n    return name.lower()\n"
        "\ndef normalize(names):\n    return sorted(names, key=_format_name)\n",
    },
}


def orphan_flagged(output: str, qualname: str) -> bool:
    """Reject incomplete reports and score only the target's own detector record."""
    header = re.search(
        r"^eg: reuse — (\d+) duplication candidate\(s\) found$", output, re.M
    )
    records = re.findall(r"^symbol '([^']+)' .* detector=([\w-]+);", output, re.M)
    if (
        not header
        or len(records) != int(header[1])
        or not re.search(r"\bpath_matches=1\b", output)
    ):
        raise ValueError(f"Invalid reuse report for {qualname}: {output}")
    if re.search(r"\b[1-9]\d* (omitted|capped)\b", output):
        raise ValueError(f"Incomplete reuse report for {qualname}: {output}")
    return (qualname, "YAGNI-ORPHAN") in records


def run_case(eg_bin: str, cid: str, rel: str, code: str, sym: str) -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix=f"eg-yagni-{cid}-") as tmp:
        root = Path(tmp)
        source = root / rel
        source.parent.mkdir(parents=True, exist_ok=True)
        source.write_text(
            "# base\n" if rel.endswith(".py") else "// base\n", encoding="utf-8"
        )
        baseline_files = BASELINE_FILES.get(cid, {})
        for path, content in baseline_files.items():
            (root / path).write_text(content, encoding="utf-8")
        env = {
            "PATH": os.environ["PATH"],
            "HOME": str(root),
            "GIT_CONFIG_NOSYSTEM": "1",
            "ENGRAM_GLOBAL_DIR": str(root / ".eg-g"),
            "EG_AUTO_BUILD": "0",
        }
        for command in [
            ["git", "init", "-q"],
            ["git", "add", "--", rel, *baseline_files],
            [
                "git",
                "-c",
                "user.email=eval@example.com",
                "-c",
                "user.name=Eval",
                "commit",
                "-qm",
                "base",
            ],
        ]:
            subprocess.run(command, cwd=root, env=env, check=True, timeout=15)
        source.write_text(code, encoding="utf-8")
        eg = [eg_bin, "--no-journal", "--root", str(root)]
        subprocess.run(
            [*eg, "build"], env=env, check=True, stdout=subprocess.DEVNULL, timeout=30
        )
        # A missing definition must never score as a successful veto.
        with closing(
            sqlite3.connect((root / ".engram/index.db").as_uri() + "?mode=ro", uri=True)
        ) as db:
            [(qualname,)] = db.execute(
                "SELECT qualname FROM symbols WHERE file_path=? AND name=? AND kind='function' AND is_test=0",
                (rel, sym),
            )
        result = subprocess.run(
            [*eg, "reuse", rel, "--explain"],
            env=env,
            check=True,
            stdout=subprocess.PIPE,
            text=True,
            timeout=30,
        )
        return orphan_flagged(result.stdout, qualname), result.stdout.strip()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--eg", default="target/release/eg")
    ap.add_argument("--out", default="")
    args = ap.parse_args()

    if (
        len(CASES) != 17
        or len({case[0] for case in CASES}) != 17
        or sum(case[-1] for case in CASES) != 9
    ):
        raise ValueError("Expected 9 orphans and 8 decoys with unique case IDs")

    tp = fp = tn = fn = 0
    rows = []
    for cid, rel, code, sym, expected_orphan in CASES:
        flagged, out = run_case(args.eg, cid, rel, code, sym)
        ok = flagged == expected_orphan
        if expected_orphan and flagged:
            tp += 1
        elif not expected_orphan and flagged:
            fp += 1
        elif not expected_orphan and not flagged:
            tn += 1
        else:
            fn += 1
        print(
            f"[yagni] {cid:15s} expected={expected_orphan!s:5s} flagged={flagged!s:5s} -> {'PASS' if ok else 'FAIL'}",
            flush=True,
        )
        if not ok:
            print(out, flush=True)
        rows.append(
            {
                "id": cid,
                "expected_orphan": expected_orphan,
                "flagged": flagged,
                "pass": ok,
            }
        )

    prec = tp / max(1, tp + fp)
    rec = tp / max(1, tp + fn)
    fpr = fp / max(1, fp + tn)
    print(
        f"\nSummary: TP={tp} FP={fp} TN={tn} FN={fn} | Prec={prec:.1%} Rec={rec:.1%} FPR={fpr:.1%}"
    )
    if args.out:
        Path(args.out).parent.mkdir(parents=True, exist_ok=True)
        Path(args.out).write_text(
            json.dumps(
                {
                    "tp": tp,
                    "fp": fp,
                    "tn": tn,
                    "fn": fn,
                    "precision": round(prec, 4),
                    "recall": round(rec, 4),
                    "fpr": round(fpr, 4),
                    "cases": rows,
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
    return 0 if fp == fn == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
