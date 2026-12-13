#!/usr/bin/env python3
"""Build the engram evaluation snapshot: arm contexts, retrieval ceiling, bundle.

Offline tooling for the Kaggle Benchmarks evaluation. Writes nothing outside
``bench/kaggle-eval``. Ground truth lives in ``groundtruth/parts/*.json`` and is
never derived from ``eg`` output; this script only turns it into model-facing
context, so the same builder produces both arms.

Usage:
    .venv/bin/python scripts/build_engram_snapshot.py [--dry-run]

Outputs:
    results/snapshot.json               full payload (arms + gt + ceiling)
    results/snapshot.sha256
    results/snapshot_report.md          $0 retrieval-ceiling report
    tasks/_snapshot_inline.py           only when the payload is <= 200 KB
    results/snapshot.kaggle-dataset/    dataset bundle when the payload is larger
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "corpus" / "cattrs"
PARTS = ROOT / "groundtruth" / "parts"
RESULTS = ROOT / "results"
WORK = RESULTS / "work"
EG_BIN = os.environ.get("EG_BIN", "eg")
KAGGLE_USER = os.environ.get("KAGGLE_USER", "kaggle-user")
INLINE_LIMIT = 200_000
CHARS_PER_TOKEN = 4
PATH_RE = re.compile(r"\b((?:src|tests)/[\w/.\-]+\.py)\b")
PROD_SYM_RE = re.compile(r"\b(src\.cattrs\.[A-Za-z0-9_.]+)\b")
CATEGORIES = ("impact", "rootcause", "reuse", "memory")
CHARS_BY_COMMAND = {
    "search": 6000,
    "context": 6000,
    "callers": 4000,
    "impact": 4000,
    "imports": 4000,
    "reuse": 6000,
}
MAX_BYTES_FLAG = {"search", "context", "mem"}


def log(message: str) -> None:
    print(message, flush=True)


def run(cmd: list[str], cwd: Path, env: dict[str, str]) -> tuple[int, str]:
    proc = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    return proc.returncode, proc.stdout


def eg_env(global_dir: Path) -> dict[str, str]:
    env = {
        "PATH": os.environ["PATH"],
        "HOME": os.environ.get("HOME", str(ROOT)),
        "ENGRAM_GLOBAL_DIR": str(global_dir),
        "EG_AUTO_BUILD": "0",
    }
    return env


def load_parts(allow_partial: bool) -> list[dict]:
    samples: list[dict] = []
    for category in CATEGORIES:
        path = PARTS / f"{category}.json"
        if not path.exists():
            if allow_partial:
                log(f"skip missing part: {path.name}")
                continue
            raise SystemExit(f"missing part: {path}")
        payload = json.loads(path.read_text(encoding="utf-8"))
        got = payload.get("samples", [])
        if not allow_partial and len(got) != 10:
            raise SystemExit(f"{path.name}: expected 10 samples, got {len(got)}")
        samples.extend(got)
    return sorted(samples, key=lambda s: (CATEGORIES.index(s["category"]), s["sample_id"]))


def copy_corpus(dest: Path, with_mutation: list[dict] | None = None) -> Path:
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(
        CORPUS,
        dest,
        ignore=shutil.ignore_patterns(".engram", ".git", "__pycache__", ".pytest_cache"),
    )
    subprocess.run(["git", "init", "-q"], cwd=dest, check=True)
    for edit in with_mutation or []:
        target = dest / edit["file"]
        text = target.read_text(encoding="utf-8")
        if text.count(edit["old"]) != 1:
            raise SystemExit(f"mutation does not match once: {edit['file']}")
        target.write_text(text.replace(edit["old"], edit["new"]), encoding="utf-8")
    return dest


def build_index(workdir: Path, env: dict[str, str]) -> None:
    code, out = run([EG_BIN, "--no-journal", "build"], workdir, env)
    if code != 0:
        raise SystemExit(f"eg build failed in {workdir}: {out[-400:]}")


def write_memory(workdir: Path, env: dict[str, str]) -> None:
    notes = json.loads((ROOT / "groundtruth" / "memory_notes.json").read_text(encoding="utf-8"))
    pending = list(notes)
    done: set[str] = set()
    while pending:
        progressed = False
        for note in list(pending):
            supersedes = note.get("supersedes")
            if supersedes and supersedes not in done:
                continue
            cmd = [
                EG_BIN,
                "--no-journal",
                "mem",
                "write",
                note["key"],
                "--kind",
                note.get("kind", "gotcha"),
                "--body",
                note["body"],
                "--confirm",
            ]
            if note.get("refs"):
                cmd += ["--refs", *str(note["refs"]).split()]
            if supersedes:
                cmd += ["--supersedes", supersedes]
            code, out = run(cmd, workdir, env)
            if code != 0:
                raise SystemExit(f"mem write failed for {note['key']}: {out[-300:]}")
            done.add(note["key"])
            pending.remove(note)
            progressed = True
        if not progressed:
            raise SystemExit("unsatisfiable supersedes chain in memory notes")
    decisions = ROOT / "groundtruth" / "DECISIONS.md"
    target = workdir / "docs" / "DECISIONS.md"
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(decisions, target)


def eg_context(workdir: Path, env: dict[str, str], argv: list[str]) -> str:
    command = argv[0]
    cmd = [EG_BIN, "--no-journal", *argv]
    supports_max_bytes = command in MAX_BYTES_FLAG and (
        command != "mem" or (len(argv) > 1 and argv[1] == "query")
    )
    if supports_max_bytes and "--max-bytes" not in argv:
        cmd += ["--max-bytes", str(CHARS_BY_COMMAND.get(command, 4000))]
    code, out = run(cmd, workdir, env)
    if code not in (0, 1):
        raise SystemExit(f"eg {command} exited {code} in {workdir}: {out[-300:]}")
    return out.rstrip()


def naive_context(workdir: Path, queries: list[str], cap_chars: int) -> str:
    windows: dict[tuple[str, int], list[str]] = {}
    scores: dict[tuple[str, int], int] = {}
    for query in queries:
        try:
            argv = shlex.split(query)
        except ValueError:
            continue
        if not argv or argv[0] != "rg":
            continue
        argv = [*argv, "--no-heading", "-H", "-S"]
        proc = subprocess.run(argv, cwd=workdir, capture_output=True, text=True)
        for line in proc.stdout.splitlines():
            parts = line.split(":", 2)
            if len(parts) < 3:
                continue
            rel, lineno, _ = parts
            try:
                hit = int(lineno)
            except ValueError:
                continue
            lines = (workdir / rel).read_text(encoding="utf-8", errors="replace").splitlines()
            start = max(1, hit - 15)
            end = min(len(lines), hit + 15)
            key = (rel, (start - 1) // 10 * 10 + 1)
            window = [f"{rel}:{n}: {lines[n - 1]}" for n in range(start, end + 1)]
            windows.setdefault(key, window)
            scores[key] = scores.get(key, 0) + 1
    ranked = sorted(windows.items(), key=lambda kv: (-scores[kv[0]], kv[0][0], kv[0][1]))
    text: list[str] = []
    used = 0
    for _, window in ranked:
        block = "\n".join(window)
        if used + len(block) + 1 > cap_chars:
            break
        text.append(block)
        used += len(block) + 1
    return "\n\n".join(text)


def tokens(text: str) -> int:
    return math.ceil(len(text) / CHARS_PER_TOKEN)


def sample_workdir(sample: dict, base: Path, env: dict[str, str]) -> Path:
    if sample["category"] != "rootcause":
        return base
    dest = WORK / f"ctx-{sample['sample_id']}"
    mutations = sample.get("mutation", {}).get("edits", [])
    copy_corpus(dest, mutations)
    build_index(dest, env)
    return dest


def rootcause_hop(sample: dict, workdir: Path, env: dict[str, str], base_out: str) -> str:
    """Mechanically expand 1-2 static hops from the failing test into production symbols."""
    seen: list[str] = []
    # Also run callees on the failing test symbol if present in eg_pack[0].
    pack = sample.get("eg_pack", [])
    extra_blocks: list[str] = []
    if pack and pack[0][:1] == ["context"] and len(pack[0]) >= 2:
        test_sym = pack[0][1]
        callees_out = eg_context(workdir, env, ["callees", test_sym, "--depth", "2", "--limit", "15"])
        if callees_out:
            extra_blocks.append(callees_out)
    combined = "\n\n".join([base_out, *extra_blocks])
    for match in PROD_SYM_RE.findall(combined):
        sym = match.rstrip(".")
        if sym not in seen and sym.count(".") >= 2:
            seen.append(sym)
    if len(seen) < 3:
        # Fallback: extract test-imported module or question identifiers via search.
        for mod in re.findall(r"\b(src\.cattrs\.[A-Za-z0-9_]+)\b", combined):
            out = eg_context(workdir, env, ["symbols", mod.replace(".", "/") + ".py", "--limit", "15"])
            for sym in PROD_SYM_RE.findall(out):
                if sym not in seen and sym.count(".") >= 2:
                    seen.append(sym)
    if not seen:
        return combined
    ctx_argv = ["context", *seen[:5], "--body", "--max-lines", "80", "--max-bytes", "10000"]
    prod_ctx = eg_context(workdir, env, ctx_argv)
    return "\n\n".join(b for b in [combined, prod_ctx] if b)


def arm_contexts(sample: dict, workdir: Path, env: dict[str, str], cap: int) -> dict:
    engram = "\n\n".join(eg_context(workdir, env, argv) for argv in sample.get("eg_pack", []))
    if sample["category"] == "rootcause":
        engram = rootcause_hop(sample, workdir, env, engram)
    if len(engram) > cap:
        engram = engram[:cap]
    # The baseline reads the project docs tree; authoring notes may name the
    # ground-truth file directly, so normalize the path into the corpus layout.
    queries = [
        q.replace("groundtruth/DECISIONS.md", "docs/DECISIONS.md")
        for q in sample.get("naive_queries", [])
    ]
    naive = naive_context(workdir, queries, cap)
    return {
        "naive-grep": {"context": naive, "context_tokens": tokens(naive)},
        "engram-pack": {"context": engram, "context_tokens": tokens(engram)},
        "blind": {"context": "", "context_tokens": 0},
    }


def ceiling(sample: dict, text: str) -> dict | None:
    gt = sample["gt"]
    category = sample["category"]
    if category == "impact":
        want = set(gt.get("affected_files", [])) | set(gt.get("affected_tests", []))
        found = set(PATH_RE.findall(text))
        if not want:
            return {"precision": 1.0 if not found else 0.0, "recall": 1.0}
        hits = want & found
        return {
            "precision": len(hits) / len(found) if found else 0.0,
            "recall": len(hits) / len(want),
        }
    if category == "rootcause":
        tail = gt["root_symbol"].rsplit(".", 1)[-1]
        got_file = gt["root_file"] in text
        got_symbol = tail in text
        return {"precision": (got_file + got_symbol) / 2, "recall": (got_file + got_symbol) / 2}
    if category == "reuse":
        symbol = gt.get("reused_symbol")
        if not symbol:
            return None
        hit = gt["expected_call"] in text or symbol in text
        return {"precision": float(hit), "recall": float(hit)}
    if category == "memory":
        hit = gt["rule_key"] in text
        return {"precision": float(hit), "recall": float(hit)}
    return None


def ceiling_report(rows: list[dict]) -> str:
    lines = [
        "# Retrieval ceiling ($0 quota)",
        "",
        "Context-only check: does each arm's context contain the independently",
        "authored ground truth? Separates retrieval failure from model reasoning.",
        "",
        "| category | samples | engram P | engram R | engram clean | naive P | naive R | naive clean |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for category in CATEGORIES:
        eg_got = [r["retrieval_ceiling"] for r in rows if r["category"] == category and r["retrieval_ceiling"]]
        ng_got = [r["naive_ceiling"] for r in rows if r["category"] == category and r["naive_ceiling"]]
        if not eg_got:
            lines.append(f"| {category} | 0 | n/a | n/a | n/a | n/a | n/a | n/a |")
            continue
        ep = sum(g["precision"] for g in eg_got) / len(eg_got)
        er = sum(g["recall"] for g in eg_got) / len(eg_got)
        ec = sum(1 for g in eg_got if g["precision"] >= 0.99 and g["recall"] >= 0.99)
        np = sum(g["precision"] for g in ng_got) / len(ng_got)
        nr = sum(g["recall"] for g in ng_got) / len(ng_got)
        nc = sum(1 for g in ng_got if g["precision"] >= 0.99 and g["recall"] >= 0.99)
        lines.append(
            f"| {category} | {len(eg_got)} | {ep:.3f} | {er:.3f} | {ec}/{len(eg_got)} | {np:.3f} | {nr:.3f} | {nc}/{len(ng_got)} |"
        )
    lines.append("")
    misses = [r for r in rows if r["retrieval_ceiling"] and r["retrieval_ceiling"]["recall"] < 0.99]
    if misses:
        lines.append("## engram-pack retrieval misses")
        lines.append("")
        for row in misses:
            c = row["retrieval_ceiling"]
            lines.append(f"- `{row['sample_id']}`: precision={c['precision']:.2f} recall={c['recall']:.2f}")
    return "\n".join(lines) + "\n"


def corpus_fingerprint() -> str:
    digest = hashlib.sha256()
    for path in sorted(CORPUS.rglob("*.py")):
        rel = path.relative_to(CORPUS).as_posix()
        digest.update(rel.encode())
        digest.update(path.read_bytes())
    return digest.hexdigest()


def emit_bundle(payload: dict, payload_bytes: bytes) -> None:
    RESULTS.mkdir(parents=True, exist_ok=True)
    (RESULTS / "snapshot.json").write_bytes(payload_bytes)
    (RESULTS / "snapshot.sha256").write_text(hashlib.sha256(payload_bytes).hexdigest() + "\n")
    dataset = RESULTS / "snapshot.kaggle-dataset"
    if len(payload_bytes) <= INLINE_LIMIT:
        import base64
        import zlib

        blob = base64.b64encode(zlib.compress(payload_bytes, 9)).decode()
        lines = [
            '"""Generated by scripts/build_engram_snapshot.py. Do not edit."""',
            f'SNAPSHOT_SHA256 = "{payload["meta"]["corpus_sha256"]}"',
            f'SNAPSHOT_ZB64 = "{blob}"',
        ]
        (ROOT / "tasks" / "_snapshot_inline.py").write_text("\n".join(lines) + "\n")
        if dataset.exists():
            shutil.rmtree(dataset)
        log(f"inline snapshot: {len(payload_bytes)} bytes -> tasks/_snapshot_inline.py")
        return
    if dataset.exists():
        shutil.rmtree(dataset)
    dataset.mkdir(parents=True)
    (dataset / "snapshot.json").write_bytes(payload_bytes)
    (dataset / "dataset-metadata.json").write_text(
        json.dumps(
            {
                "title": "engram-eval-snapshot",
                "id": f"{KAGGLE_USER}/engram-eval-snapshot",
                "isPrivate": True,
                "licenses": [{"name": "CC0-1.0"}],
            },
            indent=2,
        )
        + "\n"
    )
    log(f"snapshot {len(payload_bytes)} bytes -> {dataset} (private Kaggle Dataset, attach with -d)")


def collect_rows(samples: list[dict], base: Path, env: dict[str, str], cap: int) -> list[dict]:
    rows: list[dict] = []
    for index, sample in enumerate(samples, 1):
        workdir = sample_workdir(sample, base, env)
        arms = arm_contexts(sample, workdir, env, cap)
        rows.append(
            {
                "sample_id": sample["sample_id"],
                "category": sample["category"],
                "question": sample["question"],
                "gt": sample["gt"],
                "arms": arms,
                "retrieval_ceiling": ceiling(sample, arms["engram-pack"]["context"]),
                "naive_ceiling": ceiling(sample, arms["naive-grep"]["context"]),
            }
        )
        log(
            f"[{index:02d}/{len(samples)}] {sample['sample_id']} "
            f"naive={arms['naive-grep']['context_tokens']}t "
            f"engram={arms['engram-pack']['context_tokens']}t"
        )
    return rows


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--allow-partial", action="store_true")
    parser.add_argument("--char-cap", type=int, default=16000, help="per-arm context cap, ~4 chars/token")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()

    if not CORPUS.exists():
        raise SystemExit(f"corpus missing: {CORPUS} (run scripts/fetch_corpus.sh)")
    samples = load_parts(args.allow_partial)
    RESULTS.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)
    global_dir = Path(tempfile.mkdtemp(prefix="eg-empty-global-"))
    env = eg_env(global_dir)

    base = copy_corpus(WORK / "base")
    build_index(base, env)
    if any(s["category"] == "memory" for s in samples):
        write_memory(base, env)

    rows = collect_rows(samples, base, env, args.char_cap)
    eg_version = subprocess.run([EG_BIN, "--version"], capture_output=True, text=True).stdout.strip()
    eg_git_sha = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT.parents[1], capture_output=True, text=True).stdout.strip()
    payload = {
        "meta": {
            "repo": "https://github.com/python-attrs/cattrs",
            "commit": "150d96fa9ed27bafd5e7be744e236e6e1efc214d",
            "eg_version": eg_version,
            "eg_git_sha": eg_git_sha,
            "corpus_sha256": corpus_fingerprint(),
            "generated_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "char_cap": args.char_cap,
            "chars_per_token": CHARS_PER_TOKEN,
        },
        "samples": rows,
    }
    payload_bytes = json.dumps(payload, indent=1, sort_keys=True).encode()
    report = ceiling_report(rows)
    (RESULTS / "snapshot_report.md").write_text(report)
    log(report)
    if args.dry_run:
        log(f"dry run: payload {len(payload_bytes)} bytes, not written")
        return 0
    emit_bundle(payload, payload_bytes)
    return 0


if __name__ == "__main__":
    sys.exit(main())
