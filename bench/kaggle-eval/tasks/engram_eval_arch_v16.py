#!/usr/bin/env python3
"""Kaggle Benchmarks task: Track C v6 (C1 20 tasks + C2 12 v1.6.0 tasks)."""

import fnmatch
import hashlib
import json
import logging
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

import kaggle_benchmarks as kbench

TASK_NAME = "engram-eval-arch-v16"
MAX_TURNS = int(os.environ.get("MAX_TURNS", "6"))
MAX_OUTPUT_TOKENS = int(os.environ.get("MAX_OUTPUT_TOKENS", "512"))
MAX_TOOL_CHARS = 4096
MAX_READ_LINES = 120
THINK_RE = re.compile(r"<(think|thinking)>.*?</\1>", re.DOTALL | re.IGNORECASE)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.DOTALL)

log = logging.getLogger(TASK_NAME)
_RUNTIME_EG_BIN: str | None = None

FS_TOOLS_DESC = (
    "- find_files(pattern='*', path='.'): list matching repo-relative files (max 80).\n"
    "- grep_search(pattern, path='.', glob=''): regex search in repo files (max 60 matches).\n"
    "- read_file(path, start_line=1, end_line=120): read up to 120 lines of a file.\n"
)
FAIR_GIT_TOOLS_DESC = (
    "- git_file_churn(path='.', limit=20): top files by commit count in last 500 commits.\n"
    "- git_diff_stat(): summary of uncommitted working-tree changes.\n"
    "- git_diff(path=''): unified diff of uncommitted working-tree changes.\n"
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

PROMPT_TMPL = """Repository: {repo}
Task: {question}

Use at least one tool. Within {max_turns} turns, return one JSON object per turn, no prose.
Tool: {{"tool": "<name>", "args": {{...}}}}
Answer: {{"verdict": "present"|"none", "target_files": ["..."], "target_symbol": "..."|null}}
For none, use [] and null. Check both directions for a direct cycle.

Available tools:
{tools}
"""


def resolve_bundle_dir() -> Path:
    env_dir = os.environ.get("ARCH_BUNDLE_DIR")
    candidates = ([Path(env_dir)] if env_dir else []) + [
        Path("/kaggle/input/engram-eval-arch-v16-bundle"),
        Path.cwd() / "results" / "arch-v16.kaggle-dataset",
    ]
    try:
        candidates.append(Path(__file__).resolve().parents[1] / "results" / "arch-v16.kaggle-dataset")
    except NameError:
        pass
    mount = Path("/kaggle/input")
    if mount.is_dir():
        for p in sorted(mount.rglob("arch_v16_features.json")):
            candidates.append(p.parent)
    for c in candidates:
        if (c / "arch_smells.json").is_file() and (c / "arch_v16_features.json").is_file():
            return c
    raise SystemExit("arch-v16 bundle not found")


def _stage_eg_bin(src: Path, prefix: str) -> Path:
    digest = hashlib.sha256(src.read_bytes()).hexdigest()[:16]
    dst_dir = Path(tempfile.gettempdir()) / f"{prefix}-{os.getuid()}"
    dst_dir.mkdir(parents=True, exist_ok=True)
    dst = dst_dir / f"eg-{digest}"
    if not dst.is_file():
        with tempfile.NamedTemporaryFile(dir=dst_dir, prefix=f".{dst.name}.", delete=False) as tmp:
            tmp_path = Path(tmp.name)
            try:
                with src.open("rb") as fh:
                    shutil.copyfileobj(fh, tmp)
                tmp.flush()
                os.fsync(tmp.fileno())
            except Exception:
                tmp_path.unlink(missing_ok=True)
                raise
        tmp_path.chmod(0o755)
        os.replace(tmp_path, dst)
    return dst


def resolve_eg_bin(bundle_dir: Path) -> str:
    global _RUNTIME_EG_BIN
    if _RUNTIME_EG_BIN:
        return _RUNTIME_EG_BIN
    if os.environ.get("EG_BIN"):
        _RUNTIME_EG_BIN = os.environ["EG_BIN"]
        return _RUNTIME_EG_BIN
    if sys.platform.startswith("linux"):
        src = bundle_dir / "eg-linux-x86_64"
        dst = _stage_eg_bin(src, "eg-arch-bin")
        _RUNTIME_EG_BIN = str(dst)
        return _RUNTIME_EG_BIN
    local_rel = bundle_dir.parents[1] / ".." / ".." / "target" / "release" / "eg"
    if local_rel.exists():
        _RUNTIME_EG_BIN = str(local_rel.resolve())
        return _RUNTIME_EG_BIN
    _RUNTIME_EG_BIN = "eg"
    return _RUNTIME_EG_BIN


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


def extract_json(text: str) -> tuple[dict | None, bool]:
    cleaned = THINK_RE.sub("", text or "").strip()
    fence = FENCE_RE.search(cleaned)
    if fence:
        cleaned = fence.group(1).strip()
    start, end = cleaned.find("{"), cleaned.rfind("}")
    if start == -1 or end <= start:
        return None, False
    try:
        parsed = json.loads(cleaned[start : end + 1])
        return (parsed, True) if isinstance(parsed, dict) else (None, False)
    except json.JSONDecodeError:
        return None, False


def materialize_sandbox(bundle_dir: Path, task: dict, eg_bin: str) -> tuple[Path, Path]:
    scratch = Path(tempfile.mkdtemp(prefix=f"arch16-{task['id']}-"))
    workdir = scratch / "repo"
    global_dir = scratch / "eg-global"
    workdir.mkdir()
    global_dir.mkdir()
    with tarfile.open(bundle_dir / f"corpus_{task['repo']}.pack", "r:gz") as tf:
        # Older bundles may include local secrets. Never extract aliases or private files.
        members = (
            entry for entry in tf
            if (entry.isfile() or entry.isdir())
            and not any(part == ".git" or part.startswith(".env") for part in Path(entry.name).parts)
        )
        tf.extractall(workdir, members=members, filter="data")

    has_mut = bool(task.get("mutations"))
    has_diff = bool(task.get("git_diff_mutations") or task.get("git_diff_append"))
    if has_mut:
        for rel, content in task["mutations"].items():
            p = workdir / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(content, encoding="utf-8")
    if has_diff:
        subprocess.run(["git", "init", "-q"], cwd=workdir, check=True)
        subprocess.run(["git", "config", "user.email", "eval@example.com"], cwd=workdir, check=True)
        subprocess.run(["git", "config", "user.name", "Eval"], cwd=workdir, check=True)
        subprocess.run(["git", "add", "-A"], cwd=workdir, check=True)
        subprocess.run(["git", "commit", "-qm", "base"], cwd=workdir, check=True)
        for rel, content in task.get("git_diff_mutations", {}).items():
            p = workdir / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(content, encoding="utf-8")
            subprocess.run(["git", "add", "--intent-to-add", "--", rel], cwd=workdir, check=True, timeout=10)
        for rel, suffix in task.get("git_diff_append", {}).items():
            p = workdir / rel
            p.write_text(p.read_text(encoding="utf-8") + "\n" + suffix, encoding="utf-8")
    if has_mut or has_diff:
        env = {"PATH": os.environ.get("PATH", ""), "HOME": str(scratch), "ENGRAM_GLOBAL_DIR": str(global_dir), "EG_AUTO_BUILD": "0"}
        subprocess.run([eg_bin, "--no-journal", "--root", str(workdir), "build"], cwd=workdir, env=env, check=True, capture_output=True)
    return workdir, global_dir


class Sandbox:
    def __init__(
        self, root: Path, global_dir: Path, eg_bin: str, arm: str,
        churn_map: dict[str, int], hotspot_metrics: list[dict] | None = None,
    ) -> None:
        self.root = root.resolve()
        self.eg_bin = eg_bin
        self.arm = arm
        self.churn_map = churn_map
        self.hotspot_metrics = hotspot_metrics
        self.eg_env = {"PATH": os.environ.get("PATH", ""), "HOME": str(global_dir.parent), "ENGRAM_GLOBAL_DIR": str(global_dir), "EG_AUTO_BUILD": "0"}
        self.tool_calls = 0
        self.eg_calls = 0
        self.seq: list[str] = []

    def _run_eg(self, args: list[str]) -> str:
        self.eg_calls += 1
        p = subprocess.run([self.eg_bin, "--no-journal", "--root", str(self.root), *args], cwd=self.root, env=self.eg_env, capture_output=True, text=True, timeout=30)
        out = p.stdout if p.stdout.strip() else p.stderr
        return out[:MAX_TOOL_CHARS]

    def call(self, tool: str, args: dict) -> str:
        self.tool_calls += 1
        self.seq.append(tool)
        if tool == "hotspot_metrics" and self.hotspot_metrics is not None:
            offset = args.get("offset", 0)
            if type(offset) is not int or not 0 <= offset < len(self.hotspot_metrics):
                return "offset must be an integer within the metrics table"
            rows = self.hotspot_metrics[offset : offset + 40]
            lines = ["path\tchurn\tdegree\tmax_cc"]
            lines.extend(f"{r['path']}\t{r['churn']}\t{r['degree']}\t{r['max_cc']}" for r in rows)
            next_offset = offset + len(rows)
            if next_offset < len(self.hotspot_metrics):
                lines.append(f"next_offset={next_offset}")
            return "\n".join(lines)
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

        if tool == "git_file_churn":
            sub = norm_path(str(args.get("path", ".")))
            limit = max(1, min(50, int(args.get("limit", 20))))
            items = [(f, c) for f, c in self.churn_map.items() if sub in ("", ".") or f.startswith(sub)]
            items.sort(key=lambda x: (-x[1], x[0]))
            lines = [f"{c:4d}  {f}" for f, c in items[:limit]]
            return ("\n".join(lines) or "(no git history)")[:MAX_TOOL_CHARS]

        if tool == "git_diff_stat":
            p = subprocess.run(["git", "-C", str(self.root), "status", "--short"], capture_output=True, text=True, timeout=10)
            return (p.stdout or "(clean)")[:MAX_TOOL_CHARS]

        if tool == "git_diff":
            sub = norm_path(str(args.get("path", "")))
            cmd = ["git", "-C", str(self.root), "diff"] + (["--", sub] if sub else [])
            p = subprocess.run(cmd, capture_output=True, text=True, timeout=10)
            out = p.stdout
            if not out.strip():
                st = subprocess.run(["git", "-C", str(self.root), "ls-files", "--others", "--exclude-standard"], capture_output=True, text=True)
                parts = [f"+++ {r}\n" + (self.root / r.strip()).read_text(encoding="utf-8", errors="ignore")[:1500] for r in st.stdout.splitlines()[:5] if (self.root / r.strip()).is_file()]
                out = "\n".join(parts)
            return (out or "(no diff)")[:MAX_TOOL_CHARS]

        if self.arm == "baseline-fs":
            return f"tool {tool} is not available in baseline-fs arm"

        if tool == "eg_symbols":
            cmd = ["symbols", str(args.get("path", ".")), "--limit", str(int(args.get("limit", 20)))]
            if args.get("outline"):
                cmd.append("--outline")
            if args.get("ranked"):
                cmd.append("--ranked")
            if args.get("seed"):
                cmd.extend(["--seed", str(args["seed"])])
            return self._run_eg(cmd)

        if tool == "eg_context":
            cmd = ["context", str(args.get("name", "")), "--hops", str(int(args.get("hops", 2)))]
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

        return f"unknown tool: {tool}"


def tools_desc_for_arm(arm: str, fair_git: bool = False, hotspot_metrics: bool = False) -> str:
    extra = FAIR_GIT_TOOLS_DESC if fair_git else ""
    if hotspot_metrics:
        extra += "- hotspot_metrics(offset=0): read unranked file metrics in pages of 40.\n"
    if arm == "baseline-fs":
        return FS_TOOLS_DESC + extra
    if arm == "engram-nav":
        return FS_TOOLS_DESC + extra + NAV_TOOLS_DESC
    return FS_TOOLS_DESC + extra + NAV_TOOLS_DESC + ARCH_TOOLS_DESC


def load_rows(bundle_dir: Path) -> tuple[dict[str, dict], dict[str, dict[str, int]], list[dict]]:
    c1 = json.loads((bundle_dir / "arch_smells.json").read_text(encoding="utf-8"))["tasks"]
    c2 = json.loads((bundle_dir / "arch_v16_features.json").read_text(encoding="utf-8"))["tasks"]
    churn_maps = {
        r: json.loads((bundle_dir / f"churn_{r}.json").read_text(encoding="utf-8"))
        for r in ("cattrs", "clap", "zod", "engram")
    }
    task_map: dict[str, dict] = {}
    rows: list[dict] = []
    for suite, items, arms in [
        ("c1", c1, ("baseline-fs", "engram-nav", "engram-arch")),
        ("c2", c2, ("baseline-fs", "engram-arch")),
    ]:
        for t in items:
            task_map[t["id"]] = {**t, "suite": suite}
            for arm in arms:
                rows.append({"task_id": t["id"], "suite": suite, "arm": arm})
    limit = int(os.environ.get("SAMPLE_LIMIT", "0") or 0)
    if limit > 0:
        rows = rows[:limit]
    return task_map, churn_maps, rows


BUNDLE_DIR = resolve_bundle_dir()
EG_BIN = resolve_eg_bin(BUNDLE_DIR)
TASK_MAP, CHURN_MAPS, ROWS = load_rows(BUNDLE_DIR)


@kbench.task(name="engram-eval-arch-v16", description="Track C v6 (C1 20 tasks + C2 12 v1.6.0 tasks) architectural diagnosis benchmark.")
def engram_eval_arch_v16(llm, task_id: str, suite: str, arm: str) -> float:
    task = TASK_MAP[task_id]
    workdir, global_dir = materialize_sandbox(BUNDLE_DIR, task, EG_BIN)
    metrics = task.get("hotspot_metrics")
    sb = Sandbox(workdir, global_dir, EG_BIN, arm, CHURN_MAPS[task["repo"]], metrics)
    final_ans: dict | None = None
    parse_ok = False
    turns = 0
    retried_blank_reply = False
    try:
        with kbench.chats.new(f"{suite}|{arm}|{task_id}"):
            next_msg = PROMPT_TMPL.format(
                repo=task["repo"],
                question=task["question"],
                max_turns=MAX_TURNS,
                tools=tools_desc_for_arm(arm, bool(task.get("fair_git_tools")), metrics is not None),
            )
            prompt_options = {
                "reasoning": os.environ.get("REASONING", "low"),
                "extra_api_params": {"max_tokens": MAX_OUTPUT_TOKENS},
            }
            for t in range(1, MAX_TURNS + 1):
                turns = t
                reply = llm.prompt(next_msg, **prompt_options)
                if not (reply or "").strip() and not retried_blank_reply:
                    retried_blank_reply = True
                    retry_options = {**prompt_options, "reasoning": "none", "seed": 1}
                    reply = llm.prompt(
                        f"{next_msg}\nRespond directly with one valid JSON object only.",
                        **retry_options,
                    )
                if not (reply or "").strip():
                    break
                doc, ok = extract_json(reply)
                if not ok or doc is None:
                    next_msg = "Invalid JSON. Reply with one valid JSON object only."
                    continue
                if "tool" in doc:
                    targs = doc.get("args") or {}
                    obs = sb.call(str(doc["tool"]), targs if isinstance(targs, dict) else {})
                    next_msg = f"Tool {doc['tool']} output:\n{obs}"
                    continue
                if "verdict" in doc:
                    if sb.tool_calls == 0:
                        next_msg = "You MUST call at least one tool before answering."
                        continue
                    final_ans = doc
                    parse_ok = True
                    break
                next_msg = "JSON must contain either 'tool' or 'verdict'."
    finally:
        shutil.rmtree(global_dir.parent, ignore_errors=True)

    correct = grade_answer(task, final_ans) if parse_ok else False
    score_val = 1.0 if correct else 0.0
    kbench.assertions.assert_true(
        parse_ok,
        expectation=(
            f"meta={task_id}|{suite}|{arm}|{task['category']} score={score_val:.1f} parse_ok={parse_ok} "
            f"turns={turns} blank_retry={retried_blank_reply} tool_calls={sb.tool_calls} eg_calls={sb.eg_calls} "
            f"seq={','.join(sb.seq) if sb.seq else 'none'}"
        ),
    )
    return score_val


def main() -> int:
    logging.basicConfig(level=logging.INFO, format="%(message)s")
    model_name = os.environ.get("LLM")
    llm = kbench.llms[model_name] if model_name else kbench.llm
    try:
        import pandas as pd  # noqa: PLC0415
        frame = pd.DataFrame(ROWS)
    except ImportError:
        frame = {"task_id": [r["task_id"] for r in ROWS], "suite": [r["suite"] for r in ROWS], "arm": [r["arm"] for r in ROWS]}
    runs = engram_eval_arch_v16.evaluate(llm=[llm], evaluation_data=frame, n_jobs=int(os.environ.get("N_JOBS", "1")), max_attempts=2, retry_delay=15, remove_run_files=False)
    log.info("runs=%d\n%s", len(runs), runs.as_dataframe().to_string())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
