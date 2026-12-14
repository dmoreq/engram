#!/usr/bin/env python3
"""Track B1 field scan: audit `eg reuse --judge` output on real repositories.

The scan is unmodified: `eg build --embed` then `eg reuse --judge --explain
--limit 50` on cattrs, clap, and engram. Every surfaced pair is then audited by
a blind three-family Kaggle panel (majority vote) and reported strictly as
panel-audited field precision, never as ground truth.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import tempfile
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
CORPORA = {
    "cattrs": REPO / "bench" / "kaggle-eval" / "corpus" / "cattrs",
    "clap": REPO / "bench" / "kaggle-eval" / "corpus" / "clap",
    "engram": REPO,
}
CANDIDATE_RE = re.compile(r"symbol '([^']+)'.*?existing '([^']+)'.*? in ([^\s:]+):(\d+)\)")
PANEL = [
    ("anthropic", "anthropic/claude-sonnet-5@default"),
    ("google", "google/gemini-3-flash-preview"),
    ("openai", "openai/gpt-5.4-nano-2026-03-17"),
]
PROMPT = """Two code snippets from a repository. Decide whether they are semantic duplicates:
the same observable behaviour, such that a maintainer should keep only one.

Snippet A ({language}):
```
{text_a}
```
Snippet B ({language}):
```
{text_b}
```

Return one JSON object only: {{"decision": "duplicate" | "distinct"}}"""


def eg(args: list[str], root: Path) -> tuple[int, str]:
    env = {
        "PATH": "/usr/local/bin:/usr/bin:/bin:/opt/homebrew/bin:" + str(Path.home() / ".cargo/bin"),
        "HOME": os.environ.get("SCAN_HOME", str(Path.home())),
        "EG_ENGRAM_MODELS": os.environ.get("EG_ENGRAM_MODELS", str(Path.home() / ".engram" / "judge" / "models")),
        "ENGRAM_GLOBAL_DIR": os.environ.get("SCAN_GLOBAL", str(Path.home() / ".engram")),
        "EG_AUTO_BUILD": "0",
    }
    proc = subprocess.run(
        ["eg", "--root", str(root), "--no-journal", *args],
        capture_output=True, text=True, env=env, cwd=str(root), check=False,
    )
    return proc.returncode, proc.stdout


def body(root: Path, file: str, line: int, language: str) -> str:
    code, out = eg(["context", f"{file}:{line}", "--body", "--max-lines", "80"], root)
    if code != 0:
        return ""
    lines = out.splitlines()
    start = next((i for i, line_text in enumerate(lines) if line_text.strip() == "body:"), None)
    if start is None:
        return ""
    collected = []
    for line_text in lines[start + 1 :]:
        if re.match(r"^(callers|callees|imports|showing)\b", line_text):
            break
        collected.append(line_text)
    text = "\n".join(collected).strip()
    return text[:1200]


def scan(name: str, limit: int) -> list[dict]:
    source = CORPORA[name]
    work = Path(tempfile.mkdtemp(prefix=f"field-{name}-"))
    repo = work / name
    repo.mkdir(parents=True, exist_ok=True)
    tracked = subprocess.run(["git", "-C", str(source), "ls-files", "-z"],
                             capture_output=True, text=True, check=False)
    if tracked.returncode == 0 and tracked.stdout:
        for rel in tracked.stdout.split("\0"):
            if not rel:
                continue
            target = repo / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source / rel, target)
    else:
        ignore = shutil.ignore_patterns(".git", "target", ".engram", "__pycache__", ".tmp",
                                        "corpus", "results", "node_modules", ".venv")
        shutil.copytree(source, repo, ignore=ignore)
    env_global = work / "global"
    os.environ["SCAN_HOME"] = str(work / "home")
    os.environ["SCAN_GLOBAL"] = str(env_global)
    Path(os.environ["SCAN_HOME"]).mkdir(parents=True, exist_ok=True)
    env_global.mkdir(parents=True, exist_ok=True)
    code, out = eg(["build", "--embed", "--force"], repo)
    print(f"{name}: build rc={code} {out.strip().splitlines()[-1] if out.strip() else ''}")
    code, out = eg(["reuse", "--judge", "--explain", "--limit", str(limit)], repo)
    pairs = []
    for match in CANDIDATE_RE.finditer(out):
        symbol, canonical, canonical_file, line = match.groups()
        pairs.append({
            "repo": name, "symbol": symbol, "canonical": canonical,
            "canonical_file": canonical_file, "canonical_line": int(line),
            "symbol_file": symbol.rsplit(".", 1)[0].replace(".", "/"),
        })
    language = "python" if name == "cattrs" else "rust"
    for pair in pairs:
        pair["text_a"] = body(repo, pair["symbol_file"], 1, language) if False else ""
    # Resolve the target body through `eg context <qualname>` (path guessing is unsafe).
    for pair in pairs:
        code, out = eg(["context", pair["symbol"], "--body", "--max-lines", "80"], repo)
        lines = out.splitlines()
        start = next((i for i, t in enumerate(lines) if t.strip() == "body:"), None)
        text = ""
        if start is not None:
            collected = []
            for line_text in lines[start + 1 :]:
                if re.match(r"^(callers|callees|imports|showing)\b", line_text):
                    break
                collected.append(line_text)
            text = "\n".join(collected).strip()[:1200]
        pair["text_a"] = text
        pair["text_b"] = body(repo, pair["canonical_file"], pair["canonical_line"], language)
        pair["language"] = language
    shutil.rmtree(work, ignore_errors=True)
    return [p for p in pairs if p["text_a"] and p["text_b"]]


def panel(pairs: list[dict], workers: int) -> list[dict]:
    from llm_client import Proxy, extract_json  # noqa: PLC0415

    proxy = Proxy(REPO / "bench" / "kaggle-eval" / ".env")

    def vote(pair: dict) -> dict:
        votes = {}
        for family, slug in PANEL:
            call = proxy.ask(slug, PROMPT.format(**pair), max_tokens=1024)
            parsed = extract_json(call.text)
            decision = str((parsed or {}).get("decision", "")).strip().lower()
            votes[family] = decision if decision in ("duplicate", "distinct") else "error"
        tally = Counter(v for v in votes.values() if v in ("duplicate", "distinct"))
        majority = tally.most_common(1)[0][0] if tally else "error"
        return {**{k: v for k, v in pair.items() if not k.startswith("text_")},
                "votes": votes, "majority": majority,
                "split": tally.get("duplicate", 0) == 1 and tally.get("distinct", 0) == 1}

    with ThreadPoolExecutor(max_workers=workers) as pool:
        return list(pool.map(vote, pairs))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--limit", type=int, default=20)
    parser.add_argument("--repos", default="cattrs,clap,engram")
    parser.add_argument("--out", default=str(REPO / "bench" / "kaggle-eval" / "results" / "track-b1" / "fieldscan.jsonl"))
    args = parser.parse_args()
    pairs = []
    for name in [r.strip() for r in args.repos.split(",") if r.strip()]:
        pairs.extend(scan(name, args.limit))
    print(f"surfaced {len(pairs)} auditable pairs")
    audited = panel(pairs, workers=6)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(json.dumps(a) for a in audited) + "\n", encoding="utf-8")
    for repo in sorted({a["repo"] for a in audited}):
        rows = [a for a in audited if a["repo"] == repo]
        dup = sum(1 for a in rows if a["majority"] == "duplicate")
        split = sum(1 for a in rows if a["split"])
        errors = sum(1 for a in rows if a["majority"] == "error")
        print(f"{repo}: {len(rows)} pairs, panel-confirmed duplicate {dup} "
              f"({dup/len(rows):.1%}), split votes {split}, errors {errors}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
