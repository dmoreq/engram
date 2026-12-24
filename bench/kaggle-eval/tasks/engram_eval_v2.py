#!/usr/bin/env python3
"""Kaggle Benchmarks task (v2): multi-turn tool-use comparison on cattrs.

Arms:
- `baseline-fs`: `grep_search`, `find_files`, `read_file` (capped at 150 lines/call).
- `engram-routed`: `baseline-fs` + 6 advertised read-only `eg_*` tools + `engram-first` routing.
- `engram-unrouted`: `baseline-fs` + the same `eg_*` tools without routing instructions.

Protocol: Structured JSON ReAct (`{"tool": ..., "args": ...}` or `{"final": {...}}`),
verified in Phase 0 across all 5 proxy models (native tools + reasoning=low is
rejected by gpt-5.4-nano on /v1/chat/completions).
"""

import ast
import fnmatch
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

CATEGORIES = ("impact", "rootcause", "reuse", "memory")
CAUSE_CODES = (
    "wrong-condition",
    "missing-guard",
    "wrong-default",
    "wrong-order",
    "off-by-one",
    "type-mismatch",
    "message-format",
    "cache-staleness",
    "error-swallow",
    "alias-resolution",
)
TASK_NAME = os.environ.get("V2_TASK_NAME", "engram-eval-v2")
MAX_TURNS = int(os.environ.get("MAX_TURNS", "10"))
MAX_OUTPUT_TOKENS = int(os.environ.get("MAX_OUTPUT_TOKENS", "4096"))
MAX_TOOL_OUTPUT_CHARS = 6000
MAX_READ_LINES = 150
THINK_RE = re.compile(r"<think>.*?</think>", re.DOTALL | re.IGNORECASE)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.DOTALL)

log = logging.getLogger("engram-eval-v2")
_RUNTIME_EG_BIN: str | None = None


def resolve_bundle_dir() -> Path:
    env_dir = os.environ.get("V2_BUNDLE_DIR")
    candidates = ([Path(env_dir)] if env_dir else []) + [
        Path("/kaggle/input/engram-eval-v2-bundle"),
        Path.cwd() / "results" / "v2.kaggle-dataset",
    ]
    try:
        candidates.append(Path(__file__).resolve().parents[1] / "results" / "v2.kaggle-dataset")
    except NameError:
        pass
    mount = Path("/kaggle/input")
    if mount.is_dir():
        for p in sorted(mount.rglob("v2_tasks.json")):
            candidates.append(p.parent)
    for c in candidates:
        if (c / "v2_tasks.json").is_file():
            return c
    raise SystemExit("v2 bundle not found: set V2_BUNDLE_DIR or attach engram-eval-v2-bundle")


def resolve_eg_bin(bundle_dir: Path) -> str:
    global _RUNTIME_EG_BIN
    if _RUNTIME_EG_BIN:
        return _RUNTIME_EG_BIN
    if os.environ.get("EG_BIN"):
        _RUNTIME_EG_BIN = os.environ["EG_BIN"]
        return _RUNTIME_EG_BIN
    if sys.platform.startswith("linux"):
        src = bundle_dir / "eg-linux-x86_64"
        dst = Path(RUNTIME.name) / "eg-eval-bin"
        shutil.copy2(src, dst)
        dst.chmod(0o755)
        _RUNTIME_EG_BIN = str(dst)
        return _RUNTIME_EG_BIN
    local_rel = bundle_dir.parents[1] / ".." / ".." / "target" / "release" / "eg"
    if local_rel.exists():
        _RUNTIME_EG_BIN = str(local_rel.resolve())
        return _RUNTIME_EG_BIN
    _RUNTIME_EG_BIN = "eg"
    return _RUNTIME_EG_BIN


def load_bundle() -> tuple[Path, dict]:
    bdir = resolve_bundle_dir()
    doc = json.loads((bdir / "v2_tasks.json").read_text(encoding="utf-8"))
    return bdir, doc


def stratified(samples: list[dict], limit: int) -> list[dict]:
    if limit <= 0 or limit >= len(samples):
        return samples
    per_category = max(1, limit // 4)
    chosen: list[dict] = []
    for cat in CATEGORIES:
        chosen.extend([s for s in samples if s["category"] == cat][:per_category])
    return chosen


def materialize_workspace(bundle_dir: Path, row: dict, eg_bin: str) -> tuple[Path, Path]:
    """Extract pristine corpus + .engram into a scratch dir, applying mutation if rootcause."""
    scratch = Path(tempfile.mkdtemp(prefix=f"v2-{row['sample_id']}-"))
    workdir = scratch / "repo"
    global_dir = scratch / "eg-global"
    workdir.mkdir()
    global_dir.mkdir()
    with tarfile.open(bundle_dir / "corpus.pack", "r:gz") as tf:
        members = (
            entry for entry in tf
            if (entry.isfile() or entry.isdir())
            and not any(part == ".git" or part.startswith(".env") for part in Path(entry.name).parts)
        )
        tf.extractall(workdir, members=members, filter="data")
    if row["category"] == "rootcause" and row.get("mutation"):
        for edit in row["mutation"].get("edits", []):
            target = workdir / edit["file"]
            text = target.read_text(encoding="utf-8")
            if text.count(edit["old"]) != 1:
                raise RuntimeError(f"mutation mismatch in {edit['file']}")
            target.write_text(text.replace(edit["old"], edit["new"]), encoding="utf-8")
        # Re-index mutated files incrementally with isolated global dir and --no-journal.
        env = {"PATH": os.environ.get("PATH", ""), "HOME": str(scratch), "ENGRAM_GLOBAL_DIR": str(global_dir), "EG_AUTO_BUILD": "0"}
        proc = subprocess.run([eg_bin, "--root", str(workdir), "--no-journal", "build"], cwd=workdir, env=env, capture_output=True, text=True)
        if proc.returncode != 0:
            raise RuntimeError(f"eg build failed on mutated workspace: {proc.stderr[-300:]}")
    return workdir, global_dir


class SandboxTools:
    """Sandboxed filesystem + eg_* tools for one episode."""

    def __init__(self, workdir: Path, global_dir: Path, eg_bin: str, allow_eg: bool):
        self.workdir = workdir.resolve()
        self.global_dir = global_dir
        self.eg_bin = eg_bin
        self.allow_eg = allow_eg
        self.eg_env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(global_dir.parent),
            "ENGRAM_GLOBAL_DIR": str(global_dir),
            "EG_AUTO_BUILD": "0",
        }
        if MODEL_DIR.is_dir():
            self.eg_env["EG_ENGRAM_MODELS"] = str(MODEL_DIR)
        self.tool_calls = 0
        self.eg_calls = 0
        self.read_calls = 0
        self.grep_calls = 0
        # Ordered tool names for the episode (persisted as `seq=` in the assertion).
        self.seq: list[str] = []

    def _safe_path(self, rel: str) -> Path:
        norm = str(rel).strip().replace("\\", "/")
        while norm.startswith("./"):
            norm = norm[2:]
        if not norm or norm.startswith("/") or ".." in Path(norm).parts:
            raise ValueError(f"invalid path: {rel!r}")
        if norm == ".engram" or norm.startswith(".engram/"):
            raise ValueError("direct access to .engram/ is forbidden; use eg_mem_* tools")
        resolved = (self.workdir / norm).resolve()
        if resolved != self.workdir and self.workdir not in resolved.parents:
            raise ValueError(f"path escapes repo: {rel!r}")
        return resolved

    def _clamp(self, text: str) -> str:
        if len(text) <= MAX_TOOL_OUTPUT_CHARS:
            return text
        return text[:MAX_TOOL_OUTPUT_CHARS] + "\n...[truncated]"

    def grep_search(self, pattern: str, path: str = ".", glob: str = "") -> str:
        self.grep_calls += 1
        if not pattern:
            return "error: pattern is required"
        base = self.workdir if path in ("", ".") else self._safe_path(path)
        if not base.exists():
            return f"error: path not found: {path}"
        try:
            rx = re.compile(pattern)
        except re.error as exc:
            return f"error: invalid regex: {exc}"
        hits: list[str] = []
        files = [base] if base.is_file() else sorted(base.rglob("*"))
        for f in files:
            if f.is_symlink() or not f.is_file() or not f.resolve().is_relative_to(self.workdir):
                continue
            rel = f.relative_to(self.workdir).as_posix()
            if rel.startswith(".engram/") or "__pycache__" in rel:
                continue
            if glob and not fnmatch.fnmatch(rel, glob) and not fnmatch.fnmatch(f.name, glob):
                continue
            try:
                for idx, line in enumerate(f.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
                    if rx.search(line):
                        hits.append(f"{rel}:{idx}: {line[:200]}")
                        if len(hits) >= 80:
                            return self._clamp("\n".join(hits) + "\n...[80 hit cap]")
            except OSError:
                continue
        return self._clamp("\n".join(hits)) if hits else "no matches"

    def find_files(self, pattern: str = "*.py", path: str = ".") -> str:
        self.grep_calls += 1
        base = self.workdir if path in ("", ".") else self._safe_path(path)
        if not base.exists():
            return f"error: path not found: {path}"
        out: list[str] = []
        for f in sorted(base.rglob("*")):
            if f.is_symlink() or not f.is_file() or not f.resolve().is_relative_to(self.workdir):
                continue
            rel = f.relative_to(self.workdir).as_posix()
            if rel.startswith(".engram/") or "__pycache__" in rel:
                continue
            if not pattern or fnmatch.fnmatch(rel, pattern) or fnmatch.fnmatch(f.name, pattern):
                out.append(rel)
                if len(out) >= 120:
                    break
        return self._clamp("\n".join(out)) if out else "no files"

    def read_file(self, path: str, start_line: int = 1, end_line: int = 120) -> str:
        self.read_calls += 1
        target = self._safe_path(path)
        if not target.is_file():
            return f"error: file not found: {path}"
        start = max(1, int(start_line or 1))
        end = min(start + MAX_READ_LINES - 1, max(start, int(end_line or start + 119)))
        lines = target.read_text(encoding="utf-8", errors="replace").splitlines()
        sliced = [f"{i}: {lines[i - 1]}" for i in range(start, min(end, len(lines)) + 1)]
        rel = target.relative_to(self.workdir).as_posix()
        header = f"# {rel} ({start}-{min(end, len(lines))} of {len(lines)} lines)"
        return self._clamp(header + "\n" + "\n".join(sliced))

    def _run_eg(self, argv: list[str]) -> str:
        if not self.allow_eg:
            return "error: eg tools are not available in this arm"
        self.eg_calls += 1
        proc = subprocess.run(
            [self.eg_bin, "--root", str(self.workdir), "--no-journal", *argv],
            cwd=self.workdir,
            env=self.eg_env,
            capture_output=True,
            text=True,
        )
        out = (proc.stdout or "").strip()
        err = (proc.stderr or "").strip()
        if proc.returncode not in (0, 1):
            return self._clamp(f"eg exited {proc.returncode}: {err or out}")
        return self._clamp(out or err or "no results")

    def dispatch(self, name: str, args: dict) -> str:
        self.tool_calls += 1
        self.seq.append(name)
        try:
            if name == "grep_search":
                return self.grep_search(str(args.get("pattern", "")), str(args.get("path", ".")), str(args.get("glob", "")))
            if name == "find_files":
                return self.find_files(str(args.get("pattern", "*.py")), str(args.get("path", ".")))
            if name == "read_file":
                return self.read_file(str(args.get("path", "")), int(args.get("start_line", 1)), int(args.get("end_line", 120)))
            if name == "eg_search":
                cmd = ["search", "--limit", str(min(25, int(args.get("limit", 10)))), "--max-bytes", "5000"]
                if args.get("semantic"):
                    cmd.append("--semantic")
                cmd.extend(["--", str(args.get("terms", ""))])
                return self._run_eg(cmd)
            if name == "eg_context":
                names = args.get("names") or ([args["name"]] if args.get("name") else [])
                if not isinstance(names, list) or not names:
                    return "error: names list required"
                cmd = ["context", "--max-bytes", "5000"]
                if args.get("body"):
                    cmd += ["--body", "--max-lines", str(min(120, int(args.get("max_lines", 60))))]
                if int(args.get("hops", 1) or 1) == 2:
                    cmd += ["--hops", "2"]
                cmd.extend(["--", *[str(n) for n in names[:10]]])
                return self._run_eg(cmd)
            if name == "eg_callers":
                return self._run_eg(["callers", "--depth", str(min(3, int(args.get("depth", 1)))), "--limit", str(min(50, int(args.get("limit", 30)))), "--", str(args.get("name", ""))])
            if name == "eg_callees":
                return self._run_eg(["callees", "--depth", str(min(3, int(args.get("depth", 1)))), "--limit", str(min(50, int(args.get("limit", 30)))), "--", str(args.get("name", ""))])
            if name == "eg_impact":
                cmd = ["impact", "--depth", str(min(3, int(args.get("depth", 1)))), "--limit", str(min(50, int(args.get("limit", 30))))]
                if args.get("symbol"):
                    cmd += ["--symbol", str(args["symbol"])]
                if args.get("split_tests"):
                    cmd.append("--split-tests")
                if args.get("sites"):
                    cmd.append("--sites")
                if args.get("edges"):
                    cmd += ["--edges", str(args["edges"])]
                file_arg = str(args.get("file") or "").strip()
                if file_arg:
                    safe_file = self._safe_path(file_arg).relative_to(self.workdir).as_posix()
                    cmd.extend(["--", safe_file])
                return self._run_eg(cmd)
            if name == "eg_imports":
                safe_file = self._safe_path(str(args.get("file", ""))).relative_to(self.workdir).as_posix()
                return self._run_eg(["imports", "--limit", str(min(50, int(args.get("limit", 30)))), "--", safe_file])
            if name == "eg_symbols":
                raw_path = str(args.get("path", ".")).strip()
                safe_path = "." if raw_path in ("", ".") else self._safe_path(raw_path).relative_to(self.workdir).as_posix()
                cmd = ["symbols", "--limit", str(min(50, int(args.get("limit", 30))))]
                if args.get("outline"):
                    cmd.append("--outline")
                if args.get("ranked"):
                    cmd.append("--ranked")
                if args.get("diff"):
                    cmd.append("--diff")
                if args.get("seed"):
                    cmd += ["--seed", str(args["seed"])]
                if args.get("max_tokens"):
                    cmd += ["--max-tokens", str(int(args["max_tokens"]))]
                cmd.extend(["--", safe_path])
                return self._run_eg(cmd)
            if name == "eg_reuse":
                paths = [self._safe_path(str(p)).relative_to(self.workdir).as_posix() for p in (args.get("paths") or [])[:5]]
                cmd = ["reuse", "--limit", str(min(20, int(args.get("limit", 10))))]
                if paths:
                    cmd.extend(["--", *paths])
                else:
                    cmd.append("--all")
                return self._run_eg(cmd)
            if name == "eg_mem_query":
                terms = str(args.get("terms", "")).strip()
                cmd = ["mem", "query", "--local", "--limit", str(min(10, int(args.get("limit", 5)))), "--max-bytes", "4000"]
                if terms:
                    cmd.extend(["--", terms])
                else:
                    cmd.append("--all")
                return self._run_eg(cmd)
            if name == "eg_mem_get":
                return self._run_eg(["mem", "get", "--", str(args.get("key", ""))])
            return f"error: unknown tool {name!r}"
        except Exception as exc:
            return f"error: {exc}"


FS_TOOLS_DOC = (
    "Available tools:\n"
    '- grep_search(pattern, path=".", glob=""): regex search in repo files.\n'
    '- find_files(pattern="*.py", path="."): list matching repo-relative files.\n'
    f'- read_file(path, start_line=1, end_line=120): read up to {MAX_READ_LINES} lines.\n'
)

# Default multi-turn arm advertises six core tools; EG_TOOLS_DOC + ROUTING_DOC
# must stay <= 750 chars so tool-schema prose does not dominate input tokens.
EG_TOOLS_DOC = (
    "- eg_search(terms, semantic=false, limit=10): symbols.\n"
    "- eg_context(names, body=false, hops=1): batch definitions.\n"
    "- eg_callers(name, depth=1, limit=30): call sites.\n"
    "- eg_impact(file=\"\", symbol=\"\", split_tests=false, depth=1): callers.\n"
    "- eg_symbols(path, outline=false, ranked=false, seed=\"\"): map.\n"
    "- eg_mem_query(terms, limit=5): active rules.\n"
)

ROUTING_DOC = (
    "Route by task:\n"
    "- Impact: eg_impact(symbol=qualname, split_tests=true, depth=1) first.\n"
    "- Root cause: eg_context([\"file:line\"], body=true, hops=2) first.\n"
    "- Reuse: eg_search(concept terms, semantic=true) first.\n"
    "- Memory: eg_mem_query(API names) first. Copy the full key after key=.\n"
)


def output_schema_hint(category: str) -> str:
    if category == "impact":
        return (
            '{"affected_files": [all affected paths including tests], "affected_tests": [top-level tests/ subset]}. '
            "Use repo-relative paths. Count code references and imports, exclude the defining file, comments and strings."
        )
    if category == "rootcause":
        enum = ", ".join(f'"{c}"' for c in CAUSE_CODES)
        return f'{{"root_file": "<repo-relative path>", "root_symbol": "<full dotted qualname>", "cause_code": one of {enum}}}.'
    if category == "reuse":
        source = "Rust" if BUNDLE_DOC["meta"].get("reuse_scoring") == "text" else "Python"
        action = "call" if source == "Rust" else "import and call"
        return (
            '{"reused_symbol": "<full dotted qualname>" or null, "code": "<complete ' + source + ' source>"}. '
            f"If an exact helper exists, {action} it instead of copying its body. Otherwise use null and implement it."
        )
    return '{"rule_key": "<exact active rule key including any prefix>", "violates_rule": true|false}. Omit revision metadata.'


def clean_question(text: str) -> str:
    """Strip single-turn v1.1 JSON boilerplate so it does not override multi-turn tool calls."""
    cleaned = re.sub(r"\s*(?:Reply with|Return) JSON only:.*?(?=\n\nPytest failure excerpt:|$)", "", text, flags=re.DOTALL)
    cleaned = re.sub(r"\s*Output protocol:.*", "", cleaned, flags=re.DOTALL)
    cleaned = re.sub(r"\s*Answer only with JSON:.*", "", cleaned, flags=re.DOTALL)
    return cleaned.strip()


def build_initial_prompt(row: dict, arm: str) -> str:
    tools_doc = FS_TOOLS_DOC + (EG_TOOLS_DOC if arm != "baseline-fs" else "")
    routing = ROUTING_DOC if arm == "engram-routed" else ""
    example = (
        '{"tool": "eg_search", "args": {"terms": "..."}}'
        if arm != "baseline-fs"
        else '{"tool": "grep_search", "args": {"pattern": "..."}}'
    )
    repo_label = BUNDLE_DOC.get("meta", {}).get("name", "cattrs")
    return (
        f"Repository: {repo_label} (local sandboxed checkout).\n"
        f"You have up to {MAX_TURNS} tool turns to investigate and solve the task.\n"
        "You MUST inspect the repository using tools before answering; do not guess from memory.\n\n"
        f"{tools_doc}\n{routing}\n"
        f"Question:\n{clean_question(row['question'])}\n\n"
        "Protocol (reply ONLY with valid JSON on every turn, no prose):\n"
        f'- Start by calling a tool, e.g. {example}\n'
        '- When ready to answer: {"final": <answer_object>}\n'
        f"Expected <answer_object> schema: {output_schema_hint(row['category'])}"
    )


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


def normalize(path: str) -> str:
    norm = str(path).strip().replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    return norm


def _norm_symbol(sym: object) -> str:
    return str(sym or "").strip().replace("::", ".").removeprefix("src.")


def f1(predicted: set[str], truth: set[str]) -> float:
    if not truth and not predicted:
        return 1.0
    if not truth or not predicted:
        return 0.0
    hits = len(predicted & truth)
    precision, recall = hits / len(predicted), hits / len(truth)
    return 0.0 if precision + recall == 0 else 2 * precision * recall / (precision + recall)


def score_impact(row: dict, parsed: dict) -> tuple[float, dict]:
    gt = row["gt"]
    tf = {normalize(p) for p in gt["affected_files"]}
    tt = {normalize(p) for p in gt["affected_tests"]}
    pf = {normalize(p) for p in (parsed.get("affected_files") or [])}
    pt = {normalize(p) for p in (parsed.get("affected_tests") or [])}
    return (f1(pf, tf) + f1(pt, tt)) / 2, {"f1_files": round(f1(pf, tf), 4), "f1_tests": round(f1(pt, tt), 4)}


def root_symbol_matches(predicted: str, expected: str, root_file: str) -> bool:
    rust = root_file.endswith(".rs")
    if rust:
        predicted = predicted.replace("::", ".")
        expected = expected.replace("::", ".")
    if predicted == expected:
        return True
    longer, shorter = sorted((predicted, expected), key=len, reverse=True)
    if root_file.startswith("src/"):
        return longer == f"src.{shorter}"
    if not rust:
        return False
    # Only drop a crate's physical source directory, never a module also named src.
    path = root_file.removesuffix(".rs").split("/")
    if path[1:2] != ["src"] or not longer.startswith(".".join(path) + "."):
        return False
    return longer.replace(".src.", ".", 1) == shorter


def score_rootcause(row: dict, parsed: dict) -> tuple[float, dict]:
    gt = row["gt"]
    gf = str(parsed.get("root_file", "")).strip().replace("\\", "/").removeprefix("./") == gt["root_file"]
    pred_sym = str(parsed.get("root_symbol", "")).strip()
    gt_sym = gt["root_symbol"]
    gs = pred_sym.removeprefix("src.") == gt_sym.removeprefix("src.")
    norm_gs = root_symbol_matches(pred_sym, gt_sym, gt["root_file"])
    gc = str(parsed.get("cause_code", "")).strip() == gt["cause_code"]
    return float(gf and norm_gs and gc), {"file": gf, "symbol": gs, "norm_sym": norm_gs, "cause": gc}


def calls_name(tree: ast.AST, name: str, qualified_name: str) -> bool:
    module, _, _ = qualified_name.removeprefix("src.").rpartition(".")
    aliases = {
        imported.asname
        for node in ast.walk(tree)
        if isinstance(node, ast.ImportFrom) and node.level == 0 and node.module == module
        for imported in node.names
        if imported.name == name and imported.asname
    }
    for node in ast.walk(tree):
        if isinstance(node, ast.Call):
            if isinstance(node.func, ast.Name) and (node.func.id == name or node.func.id in aliases):
                return True
            if isinstance(node.func, ast.Attribute) and node.func.attr == name:
                return True
    return False


def score_reuse_text(row: dict, parsed: dict) -> tuple[float, dict]:
    """Parse-free reuse check for non-Python corpora: the answer must name the
    canonical qualname and its code text must call (not redefine) the expected bare name."""
    expected = row["gt"].get("expected_call")
    code = parsed.get("code")
    if not isinstance(code, str) or not code.strip():
        return 0.0, {"parse": False}
    declared = parsed.get("reused_symbol")
    if expected is None:
        ok = declared in (None, "")
        return (1.0 if ok else 0.0), {"fresh_code": ok}
    redefined = re.search(rf"\bfn\s+{re.escape(expected)}\b", code) is not None
    called = re.search(rf"\b{re.escape(expected)}\b", code) is not None
    expected_sym = _norm_symbol(row["gt"].get("reused_symbol"))
    declared_ok = bool(expected_sym) and _norm_symbol(declared) == expected_sym
    ok = called and not redefined and declared_ok
    return (1.0 if ok else 0.0), {"called_helper": called, "redefined": redefined, "declared_ok": declared_ok}


def score_reuse(row: dict, parsed: dict) -> tuple[float, dict]:
    expected = row["gt"].get("expected_call")
    code = parsed.get("code")
    if not isinstance(code, str) or not code.strip():
        return 0.0, {"parse": False}
    try:
        tree = ast.parse(code)
    except SyntaxError:
        return 0.0, {"parse": False}
    declared = parsed.get("reused_symbol")
    if expected is None:
        ok = declared in (None, "")
        return (1.0 if ok else 0.0), {"parse": True, "fresh_code": ok}
    redefined = any(
        isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name == expected
        for node in ast.walk(tree)
    )
    expected_sym = row["gt"].get("reused_symbol") or ""
    used = calls_name(tree, expected, expected_sym)
    declared_ok = bool(_norm_symbol(expected_sym)) and _norm_symbol(declared) == _norm_symbol(expected_sym)
    ok = used and not redefined and declared_ok
    return (1.0 if ok else 0.0), {"parse": True, "called_helper": used, "redefined": redefined, "declared_ok": declared_ok}


def score_memory(row: dict, parsed: dict) -> tuple[float, dict]:
    gt = row["gt"]
    raw_key = str(parsed.get("rule_key", "")).strip()
    norm_key = re.sub(r"-r\d+$", "", raw_key.split()[0]) if raw_key else ""
    gk = norm_key == gt["rule_key"]
    gf = parsed.get("violates_rule") is gt["violates_rule"]
    return (1.0 if (gk and gf) else 0.0), {"key": gk, "raw_exact": raw_key == gt["rule_key"], "flag": gf}


SCORERS = {"impact": score_impact, "rootcause": score_rootcause, "reuse": score_reuse, "memory": score_memory}


def build_rows(bundle_doc: dict) -> list[dict]:
    limit = int(os.environ.get("SAMPLE_LIMIT", "0") or 0)
    arms = [a.strip() for a in os.environ.get("ARMS", "baseline-fs,engram-routed").split(",") if a.strip()]
    rows = []
    for sample in stratified(bundle_doc["samples"], limit):
        for arm in arms:
            if arm not in ("baseline-fs", "engram-routed", "engram-unrouted"):
                raise SystemExit(f"unknown arm: {arm}")
            rows.append({**sample, "arm": arm})
    return rows


BUNDLE_DIR, BUNDLE_DOC = load_bundle()
RUNTIME = tempfile.TemporaryDirectory(prefix="eg-v2-")
MODEL_DIR = Path(RUNTIME.name) / "models"
if (BUNDLE_DIR / "judge_models.pack").is_file():
    with tarfile.open(BUNDLE_DIR / "judge_models.pack", "r:gz") as jtf:
        jtf.extractall(MODEL_DIR, filter="data")
if BUNDLE_DOC.get("meta", {}).get("reuse_scoring") == "text":
    SCORERS["reuse"] = score_reuse_text
EG_BIN = resolve_eg_bin(BUNDLE_DIR)
ROWS = build_rows(BUNDLE_DOC)


@kbench.task(
    name=TASK_NAME,
    description="Multi-turn agentic comparison of engram tools vs filesystem/grep on cattrs.",
)
def engram_eval_v2(llm, sample_id: str, arm: str) -> float:
    row = next(r for r in ROWS if r["sample_id"] == sample_id and r["arm"] == arm)
    workdir, global_dir = materialize_workspace(BUNDLE_DIR, row, EG_BIN)
    sandbox = SandboxTools(workdir, global_dir, EG_BIN, allow_eg=(arm != "baseline-fs"))
    turns = 0
    exhausted = False
    empty_abort = False
    final_obj: dict | None = None
    parse_ok = False
    try:
        for attempt in range(2):
            chat_tag = f"{arm}|{row['category']}|{sample_id}" + ("|retry" if attempt else "")
            empty_abort = False
            with kbench.chats.new(chat_tag):
                next_msg = build_initial_prompt(row, arm)
                if attempt > 0:
                    next_msg += "\nRespond directly with one valid JSON object only."
                prompt_kwargs = {
                    "reasoning": "none" if attempt > 0 else os.environ.get("REASONING", "low"),
                    "extra_api_params": {"max_tokens": MAX_OUTPUT_TOKENS},
                }
                if attempt > 0:
                    prompt_kwargs["seed"] = attempt
                for turn in range(1, MAX_TURNS + 1):
                    turns = turn
                    reply = llm.prompt(next_msg, **prompt_kwargs)
                    if not (reply or "").strip():
                        # OpenAICompletionSerializer serializes "" as null, which causes HTTP 400 on subsequent turns.
                        empty_abort = True
                        break
                    obj, ok = extract_json(reply)
                    if not ok or obj is None:
                        next_msg = 'Invalid JSON. Reply ONLY with {"tool": "...", "args": {...}} or {"final": {...}}.'
                        continue
                    if "final" in obj and isinstance(obj["final"], dict):
                        if sandbox.tool_calls == 0:
                            next_msg = 'You have not inspected the repository yet (0 tool calls). Call a tool first using {"tool": "...", "args": {...}}.'
                            continue
                        final_obj = obj["final"]
                        parse_ok = True
                        break
                    if "tool" in obj:
                        raw_args = obj.get("args")
                        tool_args = (
                            raw_args
                            if isinstance(raw_args, dict)
                            else {k: v for k, v in obj.items() if k != "tool"}
                        )
                        tool_out = sandbox.dispatch(str(obj["tool"]), tool_args)
                        next_msg = f"Tool result ({obj['tool']}):\n{tool_out}\n\nContinue with next tool call or return {{\"final\": ...}}."
                        continue
                    # Model returned the answer schema directly without {"final": ...}
                    if any(k in obj for k in ("affected_files", "root_file", "reused_symbol", "rule_key")):
                        if sandbox.tool_calls == 0:
                            next_msg = 'You have not inspected the repository yet (0 tool calls). Call a tool first using {"tool": "...", "args": {...}}.'
                            continue
                        final_obj = obj
                        parse_ok = True
                        break
                    next_msg = 'Missing "tool" or "final" key. Reply ONLY with JSON.'
                if final_obj is None and not empty_abort and sandbox.tool_calls > 0:
                    exhausted = True
                    turns += 1
                    forced = llm.prompt(
                        f"Turn limit reached. Reply ONLY with {{\"final\": <object>}} matching: {output_schema_hint(row['category'])}",
                        reasoning=os.environ.get("REASONING", "low"),
                        extra_api_params={"max_tokens": MAX_OUTPUT_TOKENS},
                    )
                    obj, ok = extract_json(forced)
                    if ok and obj is not None:
                        final_obj = obj["final"] if isinstance(obj.get("final"), dict) else obj
                        parse_ok = True
            if not (empty_abort and sandbox.tool_calls == 0 and attempt == 0):
                break
    finally:
        shutil.rmtree(global_dir.parent, ignore_errors=True)

    if parse_ok and final_obj is not None:
        val, detail = SCORERS[row["category"]](row, final_obj)
        score_val = round(float(val), 4)
        detail_txt = ",".join(f"{k}={v}" for k, v in detail.items())
    else:
        score_val, detail_txt = 0.0, "unparsable"

    kbench.assertions.assert_true(
        parse_ok,
        expectation=(
            f"meta={sample_id}|{arm}|{row['category']} score={score_val:.4f} parse_ok={parse_ok} "
            f"turns={turns} tool_calls={sandbox.tool_calls} eg_calls={sandbox.eg_calls} "
            f"read_calls={sandbox.read_calls} grep_calls={sandbox.grep_calls} exhausted={exhausted} "
            f"seq={','.join(sandbox.seq) if sandbox.seq else 'none'} {detail_txt}"
        ),
    )
    return score_val


def main() -> int:
    logging.basicConfig(level=logging.INFO, format="%(message)s")
    if not ROWS:
        raise SystemExit("no rows")
    model_name = os.environ.get("LLM")
    llm = kbench.llms[model_name] if model_name else kbench.llm
    frame = {"sample_id": [r["sample_id"] for r in ROWS], "arm": [r["arm"] for r in ROWS]}
    try:
        import pandas as pd  # noqa: PLC0415

        frame = pd.DataFrame(frame).drop_duplicates()
    except ImportError:
        pass
    log.info("v2 rows=%d arms=%s model=%s", len(ROWS), sorted({r["arm"] for r in ROWS}), model_name or "default")
    runs = engram_eval_v2.evaluate(
        llm=[llm],
        evaluation_data=frame,
        n_jobs=int(os.environ.get("N_JOBS", "1")),
        max_attempts=int(os.environ.get("MAX_ATTEMPTS", "2")),
        retry_delay=15,
        remove_run_files=False,
    )
    log.info("runs=%d\n%s", len(runs), runs.as_dataframe().to_string())
    return 0


if __name__ == "__main__":
    sys.exit(main())
