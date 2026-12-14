#!/usr/bin/env python3
"""Track B1: seeded Type-3/Type-4 duplicate benchmark for `eg reuse`.

Injects renamed/restructured clones plus hard non-duplicate decoys into isolated
copies of the pinned `cattrs` and `clap` checkouts, then scores three arms on
identical scoped scans:

1. `static`          -> `eg reuse <file>` (D1-D4 only)
2. `judge`           -> `eg reuse <file> --judge` (no `--embed`)
3. `judge-embed`     -> `eg build --embed` + `eg reuse <file> --judge` (D1-D4 + D5)

Ground truth is mechanical: every injected duplicate is a verified semantic
clone of one named canonical symbol, and every decoy is a verified non-clone.
"""

from __future__ import annotations

import argparse
import ast
import builtins
import os
import json
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
# Outside the repository on purpose: `eg --root` resolves a directory that lives
# inside a git worktree back to that worktree, which would index the wrong tree.
WORK = Path(os.environ.get("TMPDIR", tempfile.gettempdir())) / "engram-track-b1"
CORPORA = {
    "python": REPO / "bench" / "kaggle-eval" / "corpus" / "cattrs",
    "rust": REPO / "bench" / "kaggle-eval" / "corpus" / "clap",
}


EG_BIN = os.environ.get("EG_BIN", "eg")


def eg(args: list[str], root: Path, timeout: int = 600) -> tuple[int, dict | str]:
    models = os.environ.get("EG_ENGRAM_MODELS", str(Path(os.environ.get("REAL_HOME", Path.home())) / ".engram" / "judge" / "models"))
    env = {
        "PATH": "/usr/local/bin:/usr/bin:/bin:/opt/homebrew/bin:" + str(Path(os.environ.get("REAL_HOME", Path.home())) / ".cargo/bin"),
        "EG_ENGRAM_MODELS": models,
        "HOME": str(root.parent / "home"),
        "ENGRAM_GLOBAL_DIR": str(root.parent / "global"),
        "EG_AUTO_BUILD": "0",
        "EG_JOURNAL": "0",
    }
    Path(env["HOME"]).mkdir(parents=True, exist_ok=True)
    Path(env["ENGRAM_GLOBAL_DIR"]).mkdir(parents=True, exist_ok=True)
    started = time.perf_counter()
    proc = subprocess.run(
        [EG_BIN, "--root", str(root), "--no-journal", *args],
        capture_output=True, text=True, env=env, timeout=timeout, check=False, cwd=str(root),
    )
    elapsed = (time.perf_counter() - started) * 1000
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip().startswith(("{", "[")) else proc.stdout
    except json.JSONDecodeError:
        payload = proc.stdout
    return proc.returncode, {"payload": payload, "ms": round(elapsed, 1), "stderr": proc.stderr[-400:]}


def python_units(corpus: Path, limit: int) -> list[dict]:
    units = []
    for path in sorted((corpus / "src" / "cattrs").rglob("*.py")):
        try:
            tree = ast.parse(path.read_text(encoding="utf-8"))
        except (SyntaxError, UnicodeDecodeError):
            continue
        for node in tree.body:
            if not isinstance(node, ast.FunctionDef) or node.decorator_list:
                continue
            body = ast.get_source_segment(path.read_text(encoding="utf-8"), node) or ""
            if 8 <= len(body.splitlines()) <= 40 and not node.name.startswith("_"):
                units.append({"name": node.name, "file": path.relative_to(corpus).as_posix(), "text": body})
    return units[:limit]


def python_clone(text: str, tag: str) -> str | None:
    tree = ast.parse(text)
    fn = tree.body[0]
    bound = {a.arg for a in [*fn.args.posonlyargs, *fn.args.args, *fn.args.kwonlyargs]}
    for node in ast.walk(fn):
        if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store):
            bound.add(node.id)
    mapping = {name: f"{name}_{tag}{i}" for i, name in enumerate(sorted(bound))}
    mapping = {k: v for k, v in mapping.items() if k not in dir(builtins)}

    class Renamer(ast.NodeTransformer):
        def visit_Name(self, node):
            if node.id in mapping:
                node.id = mapping[node.id]
            return node

        def visit_arg(self, node):
            if node.arg in mapping:
                node.arg = mapping[node.arg]
            return node

    out = Renamer().visit(tree)
    ast.fix_missing_locations(out)
    return ast.unparse(out)


def python_decoy(text: str, tag: str) -> str | None:
    """Rename plus a behavioural change: flip a comparison or negate a guard."""
    tree = ast.parse(text)
    changed = False
    for node in ast.walk(tree):
        if isinstance(node, ast.Compare) and isinstance(node.ops[0], ast.Eq) and not changed:
            node.ops[0] = ast.NotEq()
            changed = True
        elif isinstance(node, ast.Constant) and isinstance(node.value, int) and not changed and not isinstance(node.value, bool):
            node.value += 1
            changed = True
    if not changed:
        return None
    fn = tree.body[0]
    bound = {a.arg for a in [*fn.args.posonlyargs, *fn.args.args]}
    mapping = {name: f"{name}_{tag}{i}" for i, name in enumerate(sorted(bound)) if name not in dir(builtins)}

    class Renamer(ast.NodeTransformer):
        def visit_Name(self, node):
            if node.id in mapping:
                node.id = mapping[node.id]
            return node

        def visit_arg(self, node):
            if node.arg in mapping:
                node.arg = mapping[node.arg]
            return node

    out = Renamer().visit(tree)
    ast.fix_missing_locations(out)
    return ast.unparse(out)


def rust_units(corpus: Path, limit: int) -> list[dict]:
    sys.path.insert(0, str(REPO / "bench" / "kaggle-eval"))
    units = []
    pattern = re.compile(r"^fn\s+(\w+)\s*(?:<[^>]*>)?\s*\(([^)]*)\)")
    for path in sorted((corpus / "clap_builder" / "src").rglob("*.rs"))[:200]:
        lines = path.read_text(errors="ignore").splitlines()
        for idx, line in enumerate(lines):
            match = pattern.match(line)
            if not match or "self" in match.group(2):
                continue
            depth = 0
            end = None
            for j in range(idx, len(lines)):
                depth += lines[j].count("{") - lines[j].count("}")
                if depth == 0 and j > idx:
                    end = j
                    break
            if end is None or not (4 <= end - idx <= 30):
                continue
            text = "\n".join(lines[idx : end + 1])
            if "crate::" in text or "&self" in text or "->" not in line:
                continue
            units.append({"name": match.group(1), "file": path.relative_to(corpus).as_posix(), "text": text})
    seen = set()
    unique = []
    for unit in units:
        if unit["name"] in seen:
            continue
        seen.add(unit["name"])
        unique.append(unit)
    return unique[:limit]


RS_RENAME_BLOCK = {
    "fn", "let", "mut", "if", "else", "match", "for", "while", "loop", "in", "return",
    "self", "super", "crate", "use", "mod", "pub", "struct", "enum", "impl", "trait",
    "where", "as", "ref", "move", "async", "await", "unsafe", "const", "static", "type",
    "true", "false", "break", "continue", "dyn", "extern", "str", "bool", "char", "usize",
    "u8", "u16", "u32", "u64", "i32", "i64", "string", "vec", "option", "result", "some",
    "none", "ok", "err", "into", "iter", "map", "new", "len", "and", "or", "not", "in",
}


def rust_clone(text: str, tag: str) -> str:
    def swap(match: re.Match[str]) -> str:
        name = match.group(1)
        return name if name.lower() in RS_RENAME_BLOCK else f"{name}_{tag}"

    return re.sub(r"\b([A-Za-z_][A-Za-z0-9_]{2,})\b", swap, text)


def rust_decoy(text: str) -> str | None:
    """Single operator or literal change: a behaviour change that stays plausible."""
    for left, right in ((">=", ">"), ("<=", "<"), ("==", "!="), (" + ", " - "), (" && ", " || ")):
        if left in text:
            return text.replace(left, right, 1)
    match = re.search(r"(?<![\w.])(\d+)(?![\w.])", text)
    if match:
        return text[: match.start(1)] + str(int(match.group(1)) + 1) + text[match.end(1) :]
    return None


def prepare(language: str, count: int) -> Path:
    corpus = CORPORA[language]
    root = WORK / language
    if root.exists():
        shutil.rmtree(root)
    ignore = shutil.ignore_patterns(".git", "target", "__pycache__", ".engram")
    shutil.copytree(corpus, root, ignore=ignore)
    (root.parent / "home").mkdir(parents=True, exist_ok=True)
    (root.parent / "global").mkdir(parents=True, exist_ok=True)
    units = python_units(corpus, count * 2) if language == "python" else rust_units(corpus, count * 2)
    truth = []
    rng = random.Random(19)
    suffix = "py" if language == "python" else "rs"
    duplicates = units[:count]
    for idx, unit in enumerate(duplicates):
        clone = python_clone(unit["text"], f"n{idx}") if language == "python" else rust_clone(unit["text"], f"n{idx}")
        if clone is None:
            continue
        name = f"a_probe_new_{idx}.{suffix}" if idx % 2 == 0 else f"z_probe_new_{idx}.{suffix}"
        target = root / name
        target.write_text(clone + "\n", encoding="utf-8")
        truth.append({"kind": "duplicate", "file": name, "canonical_file": unit["file"],
                      "canonical_symbol": unit["name"]})
    for jdx, unit in enumerate(units):
        decoy = python_decoy(unit["text"], f"d{jdx}") if language == "python" else rust_decoy(unit["text"])
        if decoy is None:
            continue
        name = f"a_probe_decoy_{jdx}.{suffix}"
        (root / name).write_text(decoy + "\n", encoding="utf-8")
        truth.append({"kind": "decoy", "file": name, "canonical_file": None, "canonical_symbol": None,
                      "source_file": unit["file"], "source_symbol": unit["name"]})
    (WORK / f"{language}_truth.json").write_text(json.dumps(truth, indent=2), encoding="utf-8")
    return root


CANDIDATE_RE = re.compile(r"symbol '([^']+)'.*?existing '([^']+)'.*? in ([^\s:]+):(\d+)\)")


def parse_candidates(stdout: str) -> list[tuple[str, str, str, int]]:
    return [(m.group(1), m.group(2), m.group(3), int(m.group(4))) for m in CANDIDATE_RE.finditer(stdout)]


def scan(language: str, root: Path, arm: str, truth: list[dict]) -> list[dict]:
    if arm == "judge-embed":
        code, meta = eg(["build", "--embed", "--force"], root)
        print(f"  {language} build --embed rc={code} {meta['ms']}ms {meta.get('stderr','')[:120]}")
    results = []
    probes = {item["file"] for item in truth}
    hidden = root.parent / "hidden"
    hidden.mkdir(exist_ok=True)
    for item in truth:
        # Isolate the proposal: other probe files must not match it, otherwise
        # decoy-vs-decoy hits are counted as false positives of this proposal.
        moved = []
        for other in probes - {item["file"]}:
            src = root / other
            if src.exists():
                src.rename(hidden / other)
                moved.append(other)
        build_args = ["build", "--force"] + (["--embed"] if arm == "judge-embed" else [])
        eg(build_args, root)
        args = ["reuse", item["file"], "--limit", "10"]
        if arm != "static":
            args.append("--judge")
        code, meta = eg(args, root)
        for other in moved:
            (hidden / other).rename(root / other)
        stdout = meta["payload"] if isinstance(meta["payload"], str) else ""
        candidates = parse_candidates(stdout)
        def matches(candidate: tuple[str, str, str, int]) -> bool:
            _, canonical_symbol, canonical_file, _ = candidate
            return (
                canonical_file == item["canonical_file"]
                and canonical_symbol.split(".")[-1] == item["canonical_symbol"]
            )
        hit = any(matches(c) for c in candidates) if item["kind"] == "duplicate" else bool(candidates)
        source_hit = any(
            c[2] == item.get("source_file") and c[1].split(".")[-1] == item.get("source_symbol")
            for c in candidates
        ) if item["kind"] == "decoy" else False
        results.append({
            "language": language, "arm": arm, "kind": item["kind"], "file": item["file"],
            "canonical_file": item["canonical_file"], "canonical_symbol": item["canonical_symbol"],
            "candidates": len(candidates), "hit": hit, "source_hit": source_hit,
            "ms": meta["ms"], "rc": code,
            "stderr": meta.get("stderr", ""),
        })
    return results


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--count", type=int, default=20)
    parser.add_argument("--arms", default="static,judge,judge-embed")
    parser.add_argument("--out", default=str(REPO / "bench" / "kaggle-eval" / "results" / "track-b1" / "seeded.jsonl"))
    args = parser.parse_args()
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    all_rows = []
    for language in ("python", "rust"):
        root = prepare(language, args.count)
        truth = json.loads((WORK / f"{language}_truth.json").read_text())
        print(f"{language}: injected {sum(1 for t in truth if t['kind']=='duplicate')} duplicates, "
              f"{sum(1 for t in truth if t['kind']=='decoy')} decoys")
        for arm in [a.strip() for a in args.arms.split(",") if a.strip()]:
            rows = scan(language, root, arm, truth)
            all_rows.extend(rows)
            dup = [r for r in rows if r["kind"] == "duplicate"]
            dec = [r for r in rows if r["kind"] == "decoy"]
            tp = sum(1 for r in dup if r["hit"])
            fp = sum(1 for r in dec if r["hit"])
            src = sum(1 for r in dec if r["source_hit"])
            print(f"  {language}/{arm}: recall {tp}/{len(dup)} decoy-FP {fp}/{len(dec)} canonical-FP {src}/{len(dec)} "
                  f"p50 {sorted(r['ms'] for r in rows)[len(rows)//2]:.0f}ms")
    out.write_text("\n".join(json.dumps(r) for r in all_rows) + "\n", encoding="utf-8")
    for language in ("python", "rust"):
        for arm in [a.strip() for a in args.arms.split(",") if a.strip()]:
            rows = [r for r in all_rows if r["language"] == language and r["arm"] == arm]
            dup = [r for r in rows if r["kind"] == "duplicate"]
            dec = [r for r in rows if r["kind"] == "decoy"]
            tp = sum(1 for r in dup if r["hit"])
            fp = sum(1 for r in dec if r["hit"])
            precision = tp / (tp + fp) if tp + fp else 0.0
            recall = tp / len(dup) if dup else 0.0
            f1 = 2 * precision * recall / (precision + recall) if precision + recall else 0.0
            timings = sorted(r["ms"] for r in rows)
            print(f"{language:6s} {arm:12s} P={precision:.3f} R={recall:.3f} F1={f1:.3f} "
                  f"n_dup={len(dup)} n_dec={len(dec)} p50={timings[len(timings)//2]:.0f}ms")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
