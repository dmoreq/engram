#!/usr/bin/env python3
"""Track B2: multi-turn agentic anti-reinvention benchmark (3 arms).

Each episode shows a newly proposed helper and asks whether the repository
already implements the same behaviour. The proposal sits in the sandbox as a new
file, so `eg_reuse` can review it exactly as a pull request would.

Arms (identical sandbox caps, `MAX_TURNS=8`):
- `baseline-fs`: `grep_search`, `find_files`, `read_file`
- `engram-static`: `baseline-fs` + `eg_search`, `eg_context`, `eg_symbols`, `eg_reuse`
- `engram-judge`: same tools, but `eg_reuse` runs with `--judge` over an
  embedded v1.4.0 index (D1-D4 arbitration + D5)
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
CORPORA = {
    "python": REPO / "bench" / "kaggle-eval" / "corpus" / "cattrs",
    "rust": REPO / "bench" / "kaggle-eval" / "corpus" / "clap",
}
WORK = Path(os.environ.get("TMPDIR", tempfile.gettempdir())) / "engram-track-b2"
MAX_TURNS = 6
MAX_TOOL_CHARS = 4000
MAX_READ_LINES = 120
MODELS = ["google/gemini-3.1-flash-lite-preview", "openai/gpt-5.4-nano-2026-03-17", "anthropic/claude-sonnet-5@default"]

FS_TOOLS = (
    "Available tools:\n"
    "- grep_search(pattern, path='.', glob=''): regex search in repo files.\n"
    "- find_files(pattern='*.py', path='.'): list matching repo-relative files.\n"
    "- read_file(path, start_line=1, end_line=120): read up to 120 lines.\n"
)
EG_TOOLS = (
    "- eg_search(terms, limit=10): symbol search with [callers=N].\n"
    "- eg_context(name, body=false, max_lines=40): definition, callers, callees.\n"
    "- eg_symbols(path, outline=false, limit=20): symbols in a file or directory.\n"
    "- eg_reuse(paths, limit=10): existing duplicates of the given file.\n"
)

NOVEL = {
    "python": [
        "def title_case(value: str) -> str:\n    return value.title()\n",
        "def chunk_pairs(items: list[str]) -> list[tuple[str, str]]:\n    return list(zip(items[::2], items[1::2]))\n",
        "def normalize_spaces(value: str) -> str:\n    return ' '.join(value.split())\n",
        "def digit_only(value: str) -> str:\n    return ''.join(ch for ch in value if ch.isdigit())\n",
        "def halve_round_up(value: int) -> int:\n    return (value + 1) // 2\n",
        "def tail(items: list[str], count: int) -> list[str]:\n    return items[-count:] if count else []\n",
    ],
    "rust": [
        "fn clamp_u16(value: u16, hi: u16) -> u16 {\n    if value > hi { hi } else { value }\n}\n",
        "fn digit_count(text: &str) -> usize {\n    text.chars().filter(|c| c.is_numeric()).count()\n}\n",
        "fn first_word(text: &str) -> &str {\n    text.split_whitespace().next().unwrap_or(\"\")\n}\n",
        "fn halve_up(value: usize) -> usize {\n    (value + 1) / 2\n}\n",
        "fn is_blank(s: &str) -> bool {\n    s.trim().is_empty()\n}\n",
        "fn last_of(items: &[String]) -> Option<&String> {\n    items.last()\n}\n",
    ],
}

PROMPT = """Repository: {repo} (local sandboxed checkout).
A pull request adds the file `{proposal}` with this helper:

```{language}
{code}
```

Decide whether the repository already implements the same observable behaviour.
Assume the behaviour matches only when a maintainer should delete one of them.

You have at most {turns} tool turns. You MUST call at least one tool before answering;
answering from memory is rejected. {routing}
{tools}
Reply with exactly one JSON object per turn, no prose.
Tool call example: {{"tool": "grep_search", "args": {{"pattern": "def parse"}}}}
Answer example: {{"has_duplicate": true, "canonical_file": "src/cattrs/_compat.py", "canonical_symbol": "is_sequence"}}
Answer with false and null fields when nothing in the repository is equivalent.
"""

THINK_RE = re.compile(r"<(think|thinking)>.*?</\1>", re.DOTALL | re.IGNORECASE)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.DOTALL)


def extract_json(text: str) -> dict | None:
    cleaned = THINK_RE.sub("", text or "").strip()
    fence = FENCE_RE.search(cleaned)
    if fence:
        cleaned = fence.group(1).strip()
    start, end = cleaned.find("{"), cleaned.rfind("}")
    if start < 0 or end <= start:
        return None
    try:
        doc = json.loads(cleaned[start : end + 1])
    except json.JSONDecodeError:
        return None
    return doc if isinstance(doc, dict) else None


def _norm_rel(path: str) -> str:
    norm = str(path).strip().replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    return norm


def _skip_private(directory: str, names: list[str]) -> set[str]:
    ignored = shutil.ignore_patterns(".git", ".env*", "target", ".engram", "__pycache__", ".tmp")(directory, names)
    return ignored | {name for name in names if (Path(directory) / name).is_symlink()}


class Sandbox:
    def __init__(self, root: Path, eg_bin: str, allow_eg: bool, judge: bool) -> None:
        self.root = root.resolve()
        self.eg_bin = eg_bin
        self.allow_eg = allow_eg
        self.judge = judge
        self.tool_calls = 0
        self.eg_calls = 0
        self.env = {
            "PATH": str(Path(eg_bin).parent) + ":/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin",
            "HOME": str(root.parent / "home"),
            "ENGRAM_GLOBAL_DIR": str(root.parent / "global"),
            "EG_ENGRAM_MODELS": os.environ.get("EG_ENGRAM_MODELS", str(Path.home() / ".engram" / "judge" / "models")),
            "EG_AUTO_BUILD": "0",
        }

    def _path(self, rel: str) -> Path:
        norm = _norm_rel(rel)
        if not norm or ".." in Path(norm).parts or norm.startswith("/"):
            raise ValueError(f"invalid path: {rel}")
        if norm == ".engram" or norm.startswith(".engram/"):
            raise ValueError("direct .engram access is forbidden")
        target = (self.root / norm).resolve()
        if target != self.root and self.root not in target.parents:
            raise ValueError("path escapes repo")
        return target

    def _eg(self, args: list[str]) -> str:
        self.eg_calls += 1
        proc = subprocess.run([self.eg_bin, "--root", str(self.root), "--no-journal", *args],
                              capture_output=True, text=True, env=self.env, cwd=str(self.root), check=False)
        return (proc.stdout + proc.stderr)[-MAX_TOOL_CHARS:]

    def dispatch(self, name: str, args: dict) -> str:
        self.tool_calls += 1
        try:
            if name == "grep_search":
                return self.grep(args)
            if name == "find_files":
                return self.find(args)
            if name == "read_file":
                return self.read(args)
            if not self.allow_eg:
                return f"error: unknown tool {name}"
            if name == "eg_search":
                return self._eg(["search", "--limit", str(min(20, int(args.get("limit", 10)))), "--", str(args.get("terms", ""))])
            if name == "eg_context":
                cmd = ["context", "--max-lines", str(min(80, int(args.get("max_lines", 40))))]
                if args.get("body"):
                    cmd.append("--body")
                cmd.extend(["--", str(args.get("name", ""))])
                return self._eg(cmd)
            if name == "eg_symbols":
                raw_path = str(args.get("path", "."))
                rel = "." if raw_path in ("", ".") else self._path(raw_path).relative_to(self.root).as_posix()
                return self._eg(["symbols", "--limit", str(min(30, int(args.get("limit", 20)))), "--", rel])
            if name == "eg_reuse":
                paths = [self._path(str(p)).relative_to(self.root).as_posix() for p in (args.get("paths") or [])[:3]]
                cmd = ["reuse", "--explain", "--limit", str(min(20, int(args.get("limit", 10))))]
                if self.judge:
                    cmd.append("--deep")
                cmd.extend(["--", *paths])
                return self._eg(cmd)
            return f"error: unknown tool {name}"
        except Exception as exc:  # noqa: BLE001 - tool errors go back to the agent
            return f"error: {exc}"

    def grep(self, args: dict) -> str:
        pattern = str(args.get("pattern", ""))
        if not pattern:
            return "error: pattern required"
        try:
            rx = re.compile(pattern)
        except re.error as exc:
            return f"error: invalid regex: {exc}"
        base = self.root if str(args.get("path", ".")) in (".", "") else self._path(args["path"])
        hits = []
        for path in sorted(base.rglob("*")):
            if path.is_symlink() or not path.is_file() or not path.resolve().is_relative_to(self.root):
                continue
            if ".engram" in path.parts or ".git" in path.parts:
                continue
            rel = path.relative_to(self.root).as_posix()
            if args.get("glob") and not fnmatch.fnmatch(rel, args["glob"]):
                continue
            for idx, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
                if rx.search(line):
                    hits.append(f"{rel}:{idx}: {line[:180]}")
                    if len(hits) >= 60:
                        return "\n".join(hits)
        return "\n".join(hits) or "no matches"

    def find(self, args: dict) -> str:
        pattern = str(args.get("pattern", "*"))
        base = self.root if str(args.get("path", ".")) in (".", "") else self._path(args["path"])
        out = [p.relative_to(self.root).as_posix() for p in sorted(base.rglob("*"))
               if not p.is_symlink() and p.is_file() and p.resolve().is_relative_to(self.root)
               and fnmatch.fnmatch(p.name, pattern) and ".engram" not in p.parts and ".git" not in p.parts]
        return "\n".join(out[:80]) or "no matches"

    def read(self, args: dict) -> str:
        path = self._path(str(args.get("path", "")))
        start = max(1, int(args.get("start_line", 1)))
        end = min(start + MAX_READ_LINES - 1, int(args.get("end_line", start + MAX_READ_LINES - 1)))
        lines = path.read_text(errors="replace").splitlines()[start - 1 : end]
        return "\n".join(f"{start + i}: {line}" for i, line in enumerate(lines))[:MAX_TOOL_CHARS]


def prepare_episode(language: str, arm: str, task: dict) -> Path:
    dest = WORK / f"{language}-{arm}-{task['task_id']}"
    if dest.exists():
        shutil.rmtree(dest)
    dest.mkdir(parents=True)
    repo = dest / "repo"
    shutil.copytree(CORPORA[language], repo, ignore=_skip_private)
    (dest / "home").mkdir()
    (dest / "global").mkdir()
    (repo / task["proposal"]).write_text(task["code"] + "\n", encoding="utf-8")
    eg_bin = os.environ.get("EG_BIN", str(REPO / "target" / "release" / "eg"))
    env = {
        "PATH": str(Path(eg_bin).parent) + ":/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin",
        "HOME": str(dest / "home"),
        "ENGRAM_GLOBAL_DIR": str(dest / "global"),
        "EG_ENGRAM_MODELS": os.environ.get("EG_ENGRAM_MODELS", str(Path.home() / ".engram" / "judge" / "models")),
        "EG_AUTO_BUILD": "0",
    }
    args = [eg_bin, "--root", str(repo), "--no-journal", "build", "--force"]
    subprocess.run(args, capture_output=True, text=True, env=env, cwd=str(repo), check=True)
    return repo


def run_episode(proxy, model: str, language: str, arm: str, task: dict, repo: Path | None = None) -> dict:
    owns_repo = repo is None
    if owns_repo:
        repo = prepare_episode(language, arm, task)
    try:
        eg_bin = os.environ.get("EG_BIN", str(REPO / "target" / "release" / "eg"))
        sandbox = Sandbox(repo, eg_bin, allow_eg=arm != "baseline-fs", judge=arm == "engram-judge")
        tools = FS_TOOLS + (EG_TOOLS if arm != "baseline-fs" else "")
        routing = (
            f"MANDATORY TURN 1: Call eg_reuse(paths=[\"{task['proposal']}\"]) first before any grep_search or read_file. Then confirm with eg_context or read_file."
            if arm == "engram-judge"
            else (f"MANDATORY TURN 1: Call eg_reuse(paths=[\"{task['proposal']}\"]) first before any grep_search or read_file." if arm == "engram-static" else "")
        )
        initial_prompt = PROMPT.format(
            repo=task["repo"], proposal=task["proposal"], language=language,
            code=task["code"], turns=MAX_TURNS, tools=tools, routing=routing,
        )
        history = [initial_prompt]
        turns = 0
        tokens = 0
        transport_errors = 0
        final = None
        parse_ok = True
        for turn in range(1, MAX_TURNS + 1):
            turns = turn
            call = proxy.ask(model, "\n\n".join(history), max_tokens=2048)
            tokens += call.prompt_tokens + call.completion_tokens
            if call.error:
                transport_errors += 1
                if transport_errors >= 2:
                    break
                continue
            obj = extract_json(call.text)
            if os.environ.get("B2_DEBUG") and turn <= 2:
                print(f"    reply[{turn}] {call.text[:200]!r}")
            if not (call.text or "").strip():
                # Empty completions come from a truncated reasoning budget; re-send the
                # same turn instead of telling the model its JSON was wrong.
                continue
            if obj is None:
                parse_ok = False
                history.append('Reply only with one JSON object: {"tool": ...} or {"has_duplicate": ...}.')
                continue
            if "final" in obj and isinstance(obj["final"], dict):
                if sandbox.tool_calls == 0:
                    history.append("You have not inspected the repository yet. Call a tool first, then answer.")
                    continue
                final = obj["final"]
                break
            if "tool" in obj:
                raw_args = obj.get("args")
                tool_args = raw_args if isinstance(raw_args, dict) else {k: v for k, v in obj.items() if k != "tool"}
                result = sandbox.dispatch(str(obj["tool"]), tool_args)
                history.append(f"Tool result ({obj['tool']}):\n{result}\n\nNext tool call or {{\"final\": ...}}.")
                continue
            if "has_duplicate" in obj:
                if sandbox.tool_calls == 0:
                    history.append("You have not inspected the repository yet. Call a tool first, then answer.")
                    continue
                final = obj
                break
            history.append('Missing "tool" or "final". Reply only with JSON.')
        if final is None and parse_ok and sandbox.tool_calls > 0 and transport_errors == 0:
            history.append(
                'Turn limit reached. Reply only with JSON: '
                '{"has_duplicate": true|false, "canonical_file": "<path>"|null, "canonical_symbol": "<symbol>"|null}'
            )
            call = proxy.ask(model, "\n\n".join(history), max_tokens=256)
            tokens += call.prompt_tokens + call.completion_tokens
            if call.error:
                transport_errors += 1
            else:
                obj = extract_json(call.text)
                if obj:
                    final = obj.get("final") if isinstance(obj.get("final"), dict) else obj
        truth = task["truth"]
        predicted = bool(final.get("has_duplicate")) if final is not None else False
        correct = final is not None and predicted == truth["has_duplicate"]
        if predicted and truth["has_duplicate"]:
            pred_file = _norm_rel(str(final.get("canonical_file") or ""))
            exp_file = _norm_rel(str(truth["canonical_file"]))
            file_ok = pred_file == exp_file
            pred_sym = str(final.get("canonical_symbol") or "").strip().replace("::", ".")
            exp_sym = str(truth.get("canonical_symbol") or "").strip().replace("::", ".")
            sym_ok = bool(exp_sym) and (pred_sym == exp_sym or pred_sym.endswith(f".{exp_sym}"))
        else:
            file_ok = True
            sym_ok = True
        return {
            "model": model, "language": language, "arm": arm, "task_id": task["task_id"],
            "truth": truth, "predicted": final, "correct_flag": correct, "correct_file": file_ok,
            "correct_symbol": sym_ok,
            "exact": bool(correct and file_ok and sym_ok), "turns": turns, "tokens": tokens,
            "tool_calls": sandbox.tool_calls, "eg_calls": sandbox.eg_calls, "parse_ok": parse_ok,
            "transport_errors": transport_errors,
        }
    finally:
        if owns_repo:
            shutil.rmtree(repo.parent, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--truth", default=str(REPO / "bench" / "kaggle-eval" / "results" / "track-b1"))
    parser.add_argument("--per-language", type=int, default=8)
    parser.add_argument("--models", default=",".join(MODELS))
    parser.add_argument("--arms", default="baseline-fs,engram-static,engram-judge")
    parser.add_argument("--workers", type=int, default=6)
    parser.add_argument("--out", default=str(REPO / "bench" / "kaggle-eval" / "results" / "track-b2" / "episodes.jsonl"))
    args = parser.parse_args()
    sys.path.insert(0, str(REPO / "bench" / "kaggle-eval"))
    from track_b1_seeded import python_units, rust_units, python_clone, rust_clone  # noqa: PLC0415
    from llm_client import Proxy  # noqa: PLC0415

    tasks: list[dict] = []
    for language in ("python", "rust"):
        corpus = CORPORA[language]
        units = python_units(corpus, 64) if language == "python" else rust_units(corpus, 64)
        picked = units[: args.per_language]
        for idx, unit in enumerate(picked):
            clone = python_clone(unit["text"], f"b2{idx}") if language == "python" else rust_clone(unit["text"], f"b2{idx}")
            tasks.append({
                "task_id": f"{language}-dup-{idx}", "repo": corpus.name, "proposal": f"proposal_{idx}.{'py' if language=='python' else 'rs'}",
                "language": language, "code": clone,
                "truth": {"has_duplicate": True, "canonical_file": unit["file"], "canonical_symbol": unit["name"]},
            })
        # Clean controls are authored helpers that do not exist in the corpus, so
        # `has_duplicate=false` is true by construction rather than by chance.
        for jdx, code in enumerate(NOVEL[language][: args.per_language]):
            tasks.append({
                "task_id": f"{language}-new-{jdx}", "repo": corpus.name,
                "proposal": f"proposal_n{jdx}.{'py' if language=='python' else 'rs'}",
                "language": language, "code": code,
                "truth": {"has_duplicate": False, "canonical_file": None, "canonical_symbol": None},
            })
    proxies = Proxy(REPO / "bench" / "kaggle-eval" / ".env")
    models = [m.strip() for m in args.models.split(",") if m.strip()]
    arms = [a.strip() for a in args.arms.split(",") if a.strip()]
    jobs = [(model, arm, task) for model in models for arm in arms for task in tasks]
    rows = []
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = [pool.submit(run_episode, proxies, model, task["language"], arm, task)
                   for model, arm, task in jobs]
        for idx, future in enumerate(futures, 1):
            rows.append(future.result())
            if idx % 10 == 0:
                print(f"  episodes {idx}/{len(futures)}")
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(json.dumps(r) for r in rows) + "\n", encoding="utf-8")
    print(f"wrote {out} ({len(rows)} episodes)")
    for model in models:
        for arm in arms:
            subset = [r for r in rows if r["model"] == model and r["arm"] == arm]
            if not subset:
                continue
            exact = sum(r["exact"] for r in subset) / len(subset)
            turns = sum(r["turns"] for r in subset) / len(subset)
            eg_share = sum(r["eg_calls"] for r in subset) / max(1, sum(r["tool_calls"] for r in subset))
            tokens = sum(r["tokens"] for r in subset) / len(subset)
            print(f"{model.split('/')[-1]:28s} {arm:14s} exact={exact:.3f} turns={turns:.1f} eg_share={eg_share:.2f} tokens={tokens:.0f}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
