#!/usr/bin/env python3
"""Track C v5: Multi-turn agentic architectural & smell diagnosis benchmark (3 arms).

Evaluates 20 real-repo tasks across cattrs, clap, zod, and engram (16 positives + 4 decoys)
with 3 fair arms (MAX_TURNS=6, identical tool output cap and JSON schema):
- `baseline-fs`: `find_files`, `grep_search`, `read_file`
- `engram-nav`: `baseline-fs` + `eg_symbols`, `eg_context`, `eg_callers`, `eg_callees`, `eg_impact`, `eg_search`
- `engram-arch`: `engram-nav` + `eg_arch`
"""

from __future__ import annotations

import argparse
import fnmatch
import hashlib
import json
import math
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
SCRIPTS_DIR = Path(__file__).resolve().parent
TASKS_PATH = REPO / "bench" / "kaggle-eval" / "groundtruth" / "parts" / "arch_smells.json"
CORPUS_DIR = REPO / "bench" / "kaggle-eval" / "corpus"
HISTORY_CORPUS_DIR = REPO / "bench" / "kaggle-eval" / "corpus-history"
RESULTS_DIR = REPO / "bench" / "kaggle-eval" / "results"
DEFAULT_OUT = REPO / "bench" / "baselines" / "graph-v23-track-c.json"
ENV_PATH = REPO / "bench" / "kaggle-eval" / ".env"
KAGGLE_BIN = REPO / "bench" / "kaggle-eval" / ".venv" / "bin" / "kaggle"

MAX_TURNS = 6
MAX_TOOL_CHARS = 3500
MAX_READ_LINES = 120
MODELS_DEFAULT = [
    "google/gemini-3.1-flash-lite-preview",
    "anthropic/claude-sonnet-5@default",
]
ARMS_ALL = ["baseline-fs", "engram-nav", "engram-arch"]

FS_TOOLS_DESC = (
    "- find_files(pattern='*', path='.'): list matching repo-relative files (max 80).\n"
    "- grep_search(pattern, path='.', glob=''): regex search in repo files (max 60 matches).\n"
    "- read_file(path, start_line=1, end_line=120): read up to 120 lines of a file.\n"
)
NAV_TOOLS_DESC = (
    "- eg_symbols(path='.', outline=false, ranked=false, seed='', limit=20): list/rank symbols.\n"
    "- eg_context(name, hops=2, body=false, max_lines=40): definition, callers/callees, 2-hop bridges.\n"
    "- eg_callers(name, limit=20): callers of symbol.\n"
    "- eg_callees(name, limit=20): callees of symbol.\n"
    "- eg_impact(name, limit=30): transitive blast radius.\n"
    "- eg_search(terms, limit=15): symbol search.\n"
)
ARCH_TOOLS_DESC = (
    "- eg_arch(focus='all', path='', level='package', diff=false, limit=10, max_bytes=4096): "
    "cycles (level='file' for files), coupling (hubs), drspaces (hotspots), slim (size, internal abstractions). "
    "For changes use diff=true without path.\n"
)
FAIR_GIT_TOOLS_DESC = (
    "- git_file_churn(path='.', limit=20): top files by commit count in last 500 commits.\n"
    "- git_diff_stat(): summary of uncommitted working-tree changes.\n"
    "- git_diff(path=''): unified diff of uncommitted working-tree changes.\n"
)

PROMPT_TMPL = """Repository: {repo}
Task: {question}

Use at least one tool. Within {max_turns} turns, return one JSON object per turn, no prose.
Tool: {{"tool": "<name>", "args": {{...}}}}
Answer: {{"verdict": "present"|"none", "target_files": ["..."], "target_symbol": "..."|null}}
For none, use [] and null. Check both directions for a direct cycle.

Available tools:
{tools}
"""


def load_tasks(tasks_path: Path = TASKS_PATH) -> tuple[dict, list[dict]]:
    data = json.loads(tasks_path.read_text(encoding="utf-8"))
    computed = hashlib.sha256(
        json.dumps(data["tasks"], sort_keys=True, ensure_ascii=False).encode("utf-8")
    ).hexdigest()
    if computed != data.get("manifest_sha256"):
        raise SystemExit(f"{tasks_path.name} manifest_sha256 mismatch: {computed} != {data.get('manifest_sha256')}")
    return data, data["tasks"]


def repo_source(name: str, use_history: bool = False) -> Path:
    if name == "engram":
        return REPO
    if use_history and (HISTORY_CORPUS_DIR / name).is_dir():
        return HISTORY_CORPUS_DIR / name
    return CORPUS_DIR / name


def materialize_sandbox(task: dict, dst: Path) -> None:
    use_hist = bool(task.get("use_git_history"))
    src = repo_source(task["repo"], use_history=use_hist)
    ignore_list = [".env*", ".engram", "target", "__pycache__", ".venv", "node_modules", ".tmp", "corpus", "corpus-history", "results"]
    if not use_hist:
        ignore_list.append(".git")
    ignored = shutil.ignore_patterns(*ignore_list)

    def skip_private(directory, names):
        return ignored(directory, names) | {name for name in names if (Path(directory) / name).is_symlink()}

    shutil.copytree(
        src,
        dst,
        ignore=skip_private,
    )
    # Prevent an enclosing Git checkout from capturing a nested sandbox's index.
    (dst / ".engram").mkdir()
    for rel, content in task.get("mutations", {}).items():
        p = dst / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content, encoding="utf-8")
    if task.get("git_diff_mutations") or task.get("git_diff_append"):
        subprocess.run(["git", "init", "-q"], cwd=dst, check=True)
        subprocess.run(["git", "config", "user.email", "eval@example.com"], cwd=dst, check=True)
        subprocess.run(["git", "config", "user.name", "Eval"], cwd=dst, check=True)
        subprocess.run(["git", "add", "-A"], cwd=dst, check=True)
        subprocess.run(["git", "commit", "-qm", "base"], cwd=dst, check=True)
        for rel, content in task.get("git_diff_mutations", {}).items():
            p = dst / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(content, encoding="utf-8")
            subprocess.run(["git", "add", "--intent-to-add", "--", rel], cwd=dst, check=True, timeout=10)
        for rel, suffix in task.get("git_diff_append", {}).items():
            p = dst / rel
            p.write_text(p.read_text(encoding="utf-8") + "\n" + suffix, encoding="utf-8")


def norm_path(p: str) -> str:
    norm = str(p).strip().replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    norm = norm.rstrip("/")
    return "" if norm == "." else norm


def grade_answer(task: dict, ans: dict | None) -> bool:
    if not isinstance(ans, dict):
        return False
    verdict = str(ans.get("verdict", "")).strip().lower()
    if verdict != task["expected_verdict"]:
        return False
    if task["is_decoy"]:
        return verdict == "none"
    files = [n for x in (ans.get("target_files") or []) if (n := norm_path(str(x)))]
    unique_files = list(dict.fromkeys(files))
    if "expected_file_pairs" in task:
        return len(files) == len(unique_files) == 2 and any(
            set(files) == {norm_path(path) for path in pair}
            for pair in task["expected_file_pairs"]
        )
    exp_any = {n for x in task.get("expected_files_any", []) if (n := norm_path(str(x)))}
    if exp_any:
        max_files = max(5, len(exp_any))
        question = str(task.get("question", "")).replace("\\", "/")
        seed_paths = {p for p in exp_any if p in question}
        non_seed = exp_any - seed_paths
        is_multi_or_cycle = "cycle" in str(task.get("category", "")).lower() or len(exp_any) >= 2
        match_pool = non_seed if (non_seed and is_multi_or_cycle) else exp_any
        file_ok = bool(unique_files) and len(unique_files) <= max_files and any(f in match_pool for f in unique_files)
    else:
        file_ok = True
    exp_sym = task.get("expected_symbol")
    sym_ok = (exp_sym in str(ans.get("target_symbol") or "")) if exp_sym else True
    return file_ok and sym_ok


class Sandbox:
    def __init__(self, root: Path, eg_bin: str, arm: str) -> None:
        self.root = root.resolve()
        self.eg_bin = eg_bin
        self.arm = arm
        self.tool_calls = 0
        self.eg_calls = 0

    def _run_eg(self, args: list[str]) -> str:
        self.eg_calls += 1
        p = subprocess.run(
            [self.eg_bin, "--no-journal", "--root", str(self.root), *args],
            cwd=self.root,
            capture_output=True,
            text=True,
            timeout=30,
        )
        out = p.stdout if p.stdout.strip() else p.stderr
        return out[:MAX_TOOL_CHARS]

    def call(self, tool: str, args: dict) -> str:
        self.tool_calls += 1
        if tool == "find_files":
            pat = str(args.get("pattern", "*"))
            sub = norm_path(str(args.get("path", ".")))
            base = (self.root / sub) if sub and sub != "." else self.root
            if not base.resolve().is_relative_to(self.root) or not base.exists():
                return f"path not found: {sub}"
            hits = []
            for dp, _, fns in os.walk(base):
                for fn in sorted(fns):
                    rel = os.path.relpath(os.path.join(dp, fn), self.root).replace("\\", "/")
                    if rel.startswith((".engram/", ".git/")):
                        continue
                    if fnmatch.fnmatch(fn, pat) or fnmatch.fnmatch(rel, pat):
                        hits.append(rel)
                        if len(hits) >= 80:
                            return "\n".join(hits) + "\n[truncated at 80]"
            return "\n".join(hits) or "(no matches)"

        if tool == "grep_search":
            pat = str(args.get("pattern", ""))
            sub = norm_path(str(args.get("path", ".")))
            glob_pat = str(args.get("glob", ""))
            base = (self.root / sub) if sub and sub != "." else self.root
            base = base.resolve()
            if not base.is_relative_to(self.root) or not base.exists():
                return f"path not found: {sub}"
            try:
                rx = re.compile(pat)
            except re.error as e:
                return f"invalid regex: {e}"
            hits = []
            files = [(base.parent, [], [base.name])] if base.is_file() else os.walk(base)
            for dp, dirs, fns in files:
                dirs[:] = sorted(d for d in dirs if d not in (".engram", ".git"))
                for fn in sorted(fns):
                    full = Path(dp) / fn
                    rel = full.relative_to(self.root).as_posix()
                    if full.is_symlink() or rel.startswith((".engram/", ".git/")):
                        continue
                    if glob_pat and not (fnmatch.fnmatch(fn, glob_pat) or fnmatch.fnmatch(rel, glob_pat)):
                        continue
                    try:
                        with open(full, "r", encoding="utf-8", errors="ignore") as fh:
                            for idx, line in enumerate(fh, 1):
                                if rx.search(line):
                                    hits.append(f"{rel}:{idx}: {line.rstrip()[:160]}")
                                    if len(hits) >= 60:
                                        return ("\n".join(hits) + "\n[truncated at 60]")[:MAX_TOOL_CHARS]
                    except OSError:
                        continue
            return ("\n".join(hits) or "(no matches)")[:MAX_TOOL_CHARS]

        if tool == "read_file":
            rel = norm_path(str(args.get("path", "")))
            p = (self.root / rel).resolve()
            if not p.is_relative_to(self.root) or not p.is_file() or p.relative_to(self.root).parts[0] in (".engram", ".git"):
                return f"file not found: {rel}"
            start = max(1, int(args.get("start_line", 1)))
            end = min(start + MAX_READ_LINES - 1, max(start, int(args.get("end_line", start + MAX_READ_LINES - 1))))
            lines = p.read_text(encoding="utf-8", errors="ignore").splitlines()
            slice_lines = [f"{i}: {lines[i - 1]}" for i in range(start, min(end, len(lines)) + 1)]
            return ("\n".join(slice_lines) or "(empty)")[:MAX_TOOL_CHARS]

        if self.arm == "baseline-fs" and tool.startswith("eg_"):
            return f"tool {tool} is not available in baseline-fs arm"

        if tool == "eg_symbols":
            path = str(args.get("path", "."))
            cmd = ["symbols", path, "--limit", str(int(args.get("limit", 20)))]
            if args.get("outline"):
                cmd.append("--outline")
            if args.get("ranked"):
                cmd.append("--ranked")
            if args.get("seed"):
                cmd.extend(["--seed", str(args["seed"])])
            return self._run_eg(cmd)

        if tool == "eg_context":
            name = str(args.get("name", ""))
            cmd = ["context", name, "--hops", str(int(args.get("hops", 2)))]
            if args.get("body"):
                cmd.extend(["--body", "--max-lines", str(int(args.get("max_lines", 40)))])
            return self._run_eg(cmd)

        if tool == "eg_callers":
            return self._run_eg(["callers", str(args.get("name", "")), "--limit", str(int(args.get("limit", 20)))])

        if tool == "eg_callees":
            return self._run_eg(["callees", str(args.get("name", "")), "--limit", str(int(args.get("limit", 20)))])

        if tool == "eg_impact":
            return self._run_eg(["impact", str(args.get("name", "")), "--limit", str(int(args.get("limit", 30)))])

        if tool == "eg_search":
            return self._run_eg(["search", str(args.get("terms", "")), "--limit", str(int(args.get("limit", 15)))])

        if tool == "eg_arch":
            if self.arm != "engram-arch":
                return "eg_arch is only available in engram-arch arm"
            cmd = ["arch", "--focus", str(args.get("focus", "all")), "--limit", str(int(args.get("limit", 10))), "--max-bytes", str(int(args.get("max_bytes", 4096)))]
            if args.get("path"):
                cmd.extend(["--path", str(args["path"])])
            if args.get("level") in ("package", "file"):
                cmd.extend(["--level", str(args["level"])])
            if args.get("diff"):
                cmd.append("--diff")
            return self._run_eg(cmd)

        if tool == "git_file_churn":
            sub = norm_path(str(args.get("path", ".")))
            limit = max(1, min(50, int(args.get("limit", 20))))
            cmd = ["git", "-C", str(self.root), "log", "-n", "500", "--format=", "--name-only"]
            if sub and sub != ".":
                cmd.extend(["--", sub])
            p = subprocess.run(cmd, capture_output=True, text=True, timeout=15)
            from collections import Counter
            c = Counter(ln.strip() for ln in p.stdout.splitlines() if ln.strip())
            lines = [f"{cnt:4d}  {f}" for f, cnt in c.most_common(limit)]
            return ("\n".join(lines) or "(no git history)")[:MAX_TOOL_CHARS]

        if tool == "git_diff_stat":
            p = subprocess.run(["git", "-C", str(self.root), "status", "--short"], capture_output=True, text=True, timeout=10)
            return (p.stdout or "(clean)")[:MAX_TOOL_CHARS]

        if tool == "git_diff":
            sub = norm_path(str(args.get("path", "")))
            cmd = ["git", "-C", str(self.root), "diff"]
            if sub:
                cmd.extend(["--", sub])
            p = subprocess.run(cmd, capture_output=True, text=True, timeout=10)
            out = p.stdout
            if not out.strip():
                st = subprocess.run(["git", "-C", str(self.root), "ls-files", "--others", "--exclude-standard"], capture_output=True, text=True)
                parts = []
                for rel in st.stdout.splitlines()[:5]:
                    fp = self.root / rel.strip()
                    if fp.is_file():
                        parts.append(f"+++ {rel}\n" + fp.read_text(encoding="utf-8", errors="ignore")[:1500])
                out = "\n".join(parts)
            return (out or "(no diff)")[:MAX_TOOL_CHARS]

        return f"unknown tool: {tool}"


def run_dry_run(eg_bin: str, tasks_path: Path = TASKS_PATH) -> int:
    _, tasks = load_tasks(tasks_path)
    passed = 0
    for task in tasks:
        with tempfile.TemporaryDirectory(prefix=f"eg-tc-{task['id']}-", ignore_cleanup_errors=True) as tmp:
            root = Path(tmp) / "repo"
            materialize_sandbox(task, root)
            subprocess.run([eg_bin, "--no-journal", "--root", str(root), "build"], check=True, capture_output=True)
            ok = grade_answer(task, task["oracle_answer"])
            if task["category"] == "seeded_mutation":
                if "duplicate" in task["id"]:
                    res = subprocess.run([eg_bin, "--no-journal", "--root", str(root), "reuse", "src/dup_probe.rs"], capture_output=True, text=True)
                    ok = ok and ("fnv1a" in res.stdout.lower() or "dup_probe" in res.stdout)
                else:
                    res = subprocess.run([eg_bin, "--no-journal", "--root", str(root), "arch"], capture_output=True, text=True)
                    ok = ok and (res.returncode == 0)
            elif task["category"] == "crossing_hotspot":
                res = subprocess.run([eg_bin, "--no-journal", "--root", str(root), "arch", "--focus", "drspaces"], capture_output=True, text=True)
                ok = ok and (res.returncode == 0) and any(f in res.stdout for f in task["expected_files_any"])
            elif task["category"] == "arch_diff_guard":
                res = subprocess.run([eg_bin, "--no-journal", "--root", str(root), "arch", "--diff"], capture_output=True, text=True)
                if task["is_decoy"]:
                    ok = ok and res.returncode == 0 and "single-impl" not in res.stdout
                else:
                    ok = ok and (res.returncode == 0) and any(
                        f in res.stdout or str(Path(f).with_suffix("")) in res.stdout
                        for f in task["expected_files_any"]
                    )
            elif task["category"] == "file_cycle_and_pub_vis" and not task["is_decoy"]:
                sub = "packages/zod/src/v4/core" if task["repo"] == "zod" else "src/query"
                res = subprocess.run([eg_bin, "--no-journal", "--root", str(root), "arch", "--focus", "cycles", "--level", "file", "--path", sub], capture_output=True, text=True)
                expected = task.get("expected_files_any", [])
                if "expected_file_pairs" in task:
                    expected = [path for pair in task["expected_file_pairs"] for path in pair]
                ok = ok and (res.returncode == 0) and any(
                    f in line for line in res.stdout.splitlines() if "SCC(size=" in line for f in expected
                )
            print(f"[dry-run] {task['id']} ({task['repo']}/{task['category']}): {'PASS' if ok else 'FAIL'}", flush=True)
            if ok:
                passed += 1
    print(f"\nTrack C dry-run oracle check ({tasks_path.name}): {passed}/{len(tasks)} passed")
    return 0 if passed == len(tasks) else 1


def tools_desc_for_arm(arm: str, fair_git: bool = False) -> str:
    extra = FAIR_GIT_TOOLS_DESC if fair_git else ""
    if arm == "baseline-fs":
        return FS_TOOLS_DESC + extra
    if arm == "engram-nav":
        return FS_TOOLS_DESC + extra + NAV_TOOLS_DESC
    return FS_TOOLS_DESC + extra + NAV_TOOLS_DESC + ARCH_TOOLS_DESC


def run_episode(proxy, extract_json, eg_bin: str, model: str, arm: str, task: dict) -> dict:
    with tempfile.TemporaryDirectory(prefix=f"eg-tc-live-{task['id']}-") as tmp:
        root = Path(tmp) / "repo"
        materialize_sandbox(task, root)
        if arm != "baseline-fs":
            subprocess.run([eg_bin, "--no-journal", "--root", str(root), "build"], check=True, capture_output=True)
        sb = Sandbox(root, eg_bin, arm)
        prompt = PROMPT_TMPL.format(
            repo=task["repo"],
            question=task["question"],
            max_turns=MAX_TURNS,
            tools=tools_desc_for_arm(arm, fair_git=bool(task.get("fair_git_tools"))),
        )
        history = [prompt]
        prompt_tokens = 0
        completion_tokens = 0
        latency_ms = 0.0
        final_ans = None
        parse_ok = False
        error = ""

        for turn in range(MAX_TURNS):
            call = proxy.ask(model=model, prompt="\n\n".join(history), max_tokens=384, reasoning="low")
            prompt_tokens += call.prompt_tokens
            completion_tokens += call.completion_tokens
            latency_ms += call.latency_ms
            if call.error:
                error = call.error
                break
            doc = extract_json(call.text)
            if not doc:
                history.append(f"Assistant: {call.text}\nSystem: Invalid JSON. Reply with one valid JSON object only.")
                continue
            if "tool" in doc:
                tname = str(doc["tool"])
                targs = doc.get("args") or {}
                obs = sb.call(tname, targs if isinstance(targs, dict) else {})
                history.append(f"Tool {tname} output:\n{obs}")
                continue
            if "verdict" in doc:
                if sb.tool_calls == 0:
                    history.append("System: You MUST call at least one tool before answering.")
                    continue
                final_ans = doc
                parse_ok = True
                break
            history.append("System: JSON must contain either 'tool' or 'verdict'.")

        correct = grade_answer(task, final_ans)
        return {
            "task_id": task["id"],
            "repo": task["repo"],
            "category": task["category"],
            "is_decoy": task["is_decoy"],
            "model": model,
            "arm": arm,
            "correct": bool(correct),
            "parse_ok": bool(parse_ok),
            "tool_calls": sb.tool_calls,
            "eg_calls": sb.eg_calls,
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "latency_ms": round(latency_ms, 1),
            "answer": final_ans,
            "error": error,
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
        return {"mean_diff": 0.0, "ci95": [0.0, 0.0], "win": 0, "tie": 0, "loss": 0}
    rng = random.Random(seed)
    diffs = [a[i] - b[i] for i in range(n)]
    win = sum(1 for d in diffs if d > 0)
    tie = sum(1 for d in diffs if d == 0)
    loss = sum(1 for d in diffs if d < 0)
    boots = sorted(sum(diffs[rng.randrange(n)] for _ in range(n)) / n for _ in range(resamples))
    return {
        "mean_diff": round(sum(diffs) / n, 4),
        "ci95": [round(boots[int(0.025 * resamples)], 4), round(boots[int(0.975 * resamples)], 4)],
        "win": win,
        "tie": tie,
        "loss": loss,
    }


def exact_mcnemar_p(a: list[bool], b: list[bool]) -> float:
    n10 = sum(1 for x, y in zip(a, b) if x and not y)
    n01 = sum(1 for x, y in zip(a, b) if not x and y)
    n = n10 + n01
    if n == 0:
        return 1.0
    k = min(n10, n01)
    p = sum(math.comb(n, i) for i in range(k + 1)) * (0.5 ** n) * 2.0
    return round(min(1.0, p), 4)


def run_live(args) -> int:
    sys.path.insert(0, str(SCRIPTS_DIR))
    import llm_client

    manifest, tasks = load_tasks()
    RESULTS_DIR.mkdir(parents=True, exist_ok=True)
    proxy = llm_client.Proxy(ENV_PATH)
    q_start = llm_client.quota(KAGGLE_BIN)
    print("Initial quota:", q_start, flush=True)

    all_rows: list[dict] = []
    budget_halted = False
    for model in args.models:
        slug = re.sub(r"[^a-z0-9]+", "-", model.lower()).strip("-")
        for arm in args.arms:
            if budget_halted:
                break
            ckpt = RESULTS_DIR / f"{args.results_prefix}_{slug}_{arm}.jsonl"
            done_map: dict[str, dict] = {}
            if ckpt.exists():
                for line in ckpt.read_text(encoding="utf-8").splitlines():
                    if line.strip():
                        r = json.loads(line)
                        done_map[r["task_id"]] = r
            for idx, task in enumerate(tasks):
                if task["id"] in done_map:
                    all_rows.append(done_map[task["id"]])
                    continue
                q_now = llm_client.quota(KAGGLE_BIN)
                delta = llm_client.quota_delta_usd(q_start, q_now)
                rem = llm_client.usd(q_now.get("daily", {}).get("remaining", "0"))
                if delta["daily_usd"] >= args.budget_cap or rem < args.min_remaining:
                    print(f"[BUDGET GUARD] Halting: delta=${delta['daily_usd']}, remaining=${rem}", flush=True)
                    budget_halted = True
                    break
                row = run_episode(proxy, llm_client.extract_json, args.eg, model, arm, task)
                with ckpt.open("a", encoding="utf-8") as fh:
                    fh.write(json.dumps(row, ensure_ascii=False) + "\n")
                all_rows.append(row)
                print(f"[{model} | {arm}] {idx+1}/{len(tasks)} {task['id']}: correct={row['correct']} parse={row['parse_ok']} tools={row['tool_calls']} in={row['prompt_tokens']}", flush=True)

    q_end = llm_client.quota(KAGGLE_BIN)
    spend = llm_client.quota_delta_usd(q_start, q_end)

    # Summarize per model and arm
    summary = {}
    comparisons = {}
    for model in args.models:
        summary[model] = {}
        arm_rows = {}
        for arm in args.arms:
            rows = [r for r in all_rows if r["model"] == model and r["arm"] == arm]
            arm_rows[arm] = {r["task_id"]: r for r in rows}
            n = len(rows)
            corr = sum(1 for r in rows if r["correct"])
            decoys = [r for r in rows if r["is_decoy"]]
            pos = [r for r in rows if not r["is_decoy"]]
            summary[model][arm] = {
                "n": n,
                "accuracy_wilson95": wilson_ci(corr, n),
                "pos_recall_wilson95": wilson_ci(sum(1 for r in pos if r["correct"]), len(pos)),
                "decoy_reject_wilson95": wilson_ci(sum(1 for r in decoys if r["correct"]), len(decoys)),
                "parse_ok_rate": round(sum(1 for r in rows if r["parse_ok"]) / max(1, n), 4),
                "mean_tool_calls": round(sum(r["tool_calls"] for r in rows) / max(1, n), 2),
                "mean_prompt_tokens": round(sum(r["prompt_tokens"] for r in rows) / max(1, n), 1),
                "mean_completion_tokens": round(sum(r["completion_tokens"] for r in rows) / max(1, n), 1),
                "mean_latency_ms": round(sum(r["latency_ms"] for r in rows) / max(1, n), 1),
            }
        comparisons[model] = {}
        for a_name, b_name in [("engram-arch", "baseline-fs"), ("engram-arch", "engram-nav"), ("engram-nav", "baseline-fs")]:
            common = [t["id"] for t in tasks if t["id"] in arm_rows.get(a_name, {}) and t["id"] in arm_rows.get(b_name, {})]
            a_vec = [bool(arm_rows[a_name][tid]["correct"]) for tid in common]
            b_vec = [bool(arm_rows[b_name][tid]["correct"]) for tid in common]
            comparisons[model][f"{a_name}_vs_{b_name}"] = {
                "n": len(common),
                "bootstrap_acc": paired_bootstrap_ci([float(x) for x in a_vec], [float(y) for y in b_vec]),
                "exact_mcnemar_p": exact_mcnemar_p(a_vec, b_vec),
            }

    out_doc = {
        "manifest_sha256": manifest["manifest_sha256"],
        "eg_binary": args.eg,
        "budget_halted": budget_halted,
        "quota_before": q_start,
        "quota_after": q_end,
        "spend_usd": spend,
        "total_episodes": len(all_rows),
        "summary": summary,
        "comparisons": comparisons,
    }
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(out_doc, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"Saved Track C summary to {args.out} (spend=${spend['daily_usd']})", flush=True)
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--eg", default=str(REPO / "target" / "release" / "eg"))
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--live", action="store_true")
    ap.add_argument("--models", nargs="+", default=MODELS_DEFAULT)
    ap.add_argument("--arms", nargs="+", default=ARMS_ALL)
    ap.add_argument("--budget-cap", type=float, default=2.85)
    ap.add_argument("--min-remaining", type=float, default=0.12)
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    ap.add_argument("--tasks", default=str(TASKS_PATH))
    ap.add_argument("--results-prefix", default="track_c_v5")
    args = ap.parse_args()

    args.eg = str(Path(args.eg).resolve())
    if not Path(args.eg).exists():
        print(f"missing binary: {args.eg}", file=sys.stderr)
        return 2
    if args.dry_run:
        return run_dry_run(args.eg, Path(args.tasks))
    if args.live:
        return run_live(args)
    print("Specify --dry-run or --live", file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
