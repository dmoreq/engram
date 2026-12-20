#!/usr/bin/env python3
"""Kaggle Benchmarks task: Antigravity Arm A4 Lifecycle Steering Ablation (v1.6.0).

Compares 3 arms on 24 stratified tasks (12 cattrs + 12 clap: 4 impact, 4 rootcause, 4 reuse):
- A0 (engram-unrouted): fs + eg_* tools, no Turn-0 routing card, no PreToolUse redirect.
- A1 (turn0-card): adds v1.6.0 Turn-0 MCP routing card.
- A4 (turn0-card + pretool-soft-redirect): mirrors hook.mjs PreToolUse inline eg search
  redirect for pure-symbol grep_search calls, with immediate retry escape and 0 false blocks.
"""

import ast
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

TASK_NAME = "engram-eval-steering-v16"
MAX_TURNS = int(os.environ.get("MAX_TURNS", "10"))
MAX_OUTPUT_TOKENS = int(os.environ.get("MAX_OUTPUT_TOKENS", "4096"))
MAX_TOOL_OUTPUT_CHARS = 5000
MAX_READ_LINES = 150
THINK_RE = re.compile(r"<(think|thinking)>.*?</\1>", re.DOTALL | re.IGNORECASE)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.DOTALL)
PURE_SYMBOL_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_.:-]{2,63}$")

CAUSE_CODES = (
    "wrong-condition", "missing-guard", "wrong-default", "wrong-order", "off-by-one",
    "type-mismatch", "message-format", "cache-staleness", "error-swallow", "alias-resolution",
)

FS_TOOLS_DESC = (
    "Available tools:\n"
    '- grep_search(pattern, path=".", glob="", is_regex=false): search in repo files.\n'
    '- find_files(pattern="*", path="."): list matching repo-relative files.\n'
    f'- read_file(path, start_line=1, end_line=120): read up to {MAX_READ_LINES} lines.\n'
)
EG_TOOLS_DESC = (
    '- eg_search(terms, limit=10): FTS5/RRF symbol search.\n'
    '- eg_context(names, body=false, hops=1): batch def/body/callers/bridges.\n'
    '- eg_callers(name, depth=1, limit=30): inbound call sites.\n'
    '- eg_impact(file="", symbol="", split_tests=false, depth=1): callers of file or symbol.\n'
    '- eg_symbols(path, outline=false, ranked=false, seed=""): file/dir symbols or PPR map.\n'
)
TURN0_CARD = (
    "engram: code graph is indexed for this repo — use `eg_*` tools BEFORE `grep_search` for symbol lookups:\n"
    '- Navigate: `eg_search` ({"terms": "<sym>"}), `eg_context` ({"names": ["<sym>"], "body": true}), `eg_callers` ({"name": "<sym>"})\n'
    '- Impact: `eg_impact` ({"symbol": "<sym>", "split_tests": true})\n'
    "- Fall back to `grep_search` only when `eg_*` returns no match or the target is non-code.\n"
)

log = logging.getLogger(TASK_NAME)
_RUNTIME_EG_BIN: str | None = None


def resolve_bundle_dirs() -> dict[str, Path]:
    out: dict[str, Path] = {}
    candidates = [
        Path("/kaggle/input/engram-eval-v2-bundle"),
        Path("/kaggle/input/engram-eval-v2-scale-clap"),
        Path.cwd() / "results" / "v2.kaggle-dataset",
        Path.cwd() / "results" / "v2-scale-clap.kaggle-dataset",
    ]
    try:
        base = Path(__file__).resolve().parents[1] / "results"
        candidates.extend([base / "v2.kaggle-dataset", base / "v2-scale-clap.kaggle-dataset"])
    except NameError:
        pass
    mount = Path("/kaggle/input")
    if mount.is_dir():
        for p in sorted(mount.rglob("v2_tasks.json")):
            candidates.append(p.parent)
    for c in candidates:
        tf = c / "v2_tasks.json"
        if tf.is_file():
            name = json.loads(tf.read_text(encoding="utf-8")).get("meta", {}).get("name", "cattrs")
            out.setdefault(name, c)
    if "cattrs" not in out or "clap" not in out:
        raise SystemExit(f"missing cattrs/clap v2 bundles (found: {list(out)})")
    return out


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


def resolve_eg_bin(bdir: Path) -> str:
    global _RUNTIME_EG_BIN
    if _RUNTIME_EG_BIN:
        return _RUNTIME_EG_BIN
    if os.environ.get("EG_BIN"):
        _RUNTIME_EG_BIN = os.environ["EG_BIN"]
        return _RUNTIME_EG_BIN
    if sys.platform.startswith("linux"):
        src = bdir / "eg-linux-x86_64"
        dst = _stage_eg_bin(src, "eg-steer-bin")
        _RUNTIME_EG_BIN = str(dst)
        return _RUNTIME_EG_BIN
    local_rel = bdir.parents[1] / ".." / ".." / "target" / "release" / "eg"
    _RUNTIME_EG_BIN = str(local_rel.resolve()) if local_rel.exists() else "eg"
    return _RUNTIME_EG_BIN


def extract_probe_hits(stdout: str, term: str) -> list[str]:
    hits = []
    target = term.replace("::", ".")
    for raw in (stdout or "").splitlines():
        line = raw.strip()
        match = re.fullmatch(r".+?:\d+\s+(?:\w+\s+)?([^\s\[]+).* \[callers=\d+\]", line)
        if not match:
            continue
        name = match[1].replace("::", ".")
        if name != target and not name.endswith("." + target):
            continue
        hits.append(line)
        if len(hits) >= 5:
            break
    return hits


def is_pure_symbol_query(pattern: str, is_regex: bool = False) -> str:
    if is_regex:
        return ""
    trimmed = (pattern or "").strip()
    return trimmed if PURE_SYMBOL_RE.match(trimmed) else ""


class SteeringSandbox:
    def __init__(self, workdir: Path, global_dir: Path, eg_bin: str, arm: str) -> None:
        self.workdir = workdir.resolve()
        self.eg_bin = eg_bin
        self.arm = arm
        self.eg_env = {"PATH": os.environ.get("PATH", ""), "HOME": str(global_dir.parent), "ENGRAM_GLOBAL_DIR": str(global_dir), "EG_AUTO_BUILD": "0"}
        self.tool_calls = 0
        self.eg_calls = 0
        self.grep_calls = 0
        self.read_calls = 0
        self.redirects = 0
        self.retry_escapes = 0
        self.false_blocks = 0
        self.redirected_terms: set[str] = set()
        self.seq: list[str] = []

    def _safe_path(self, rel: str) -> Path:
        norm = norm_path_str(rel)
        if not norm or norm.startswith("/") or ".." in Path(norm).parts or norm == ".engram" or norm.startswith(".engram/"):
            raise ValueError(f"invalid path: {rel!r}")
        resolved = (self.workdir / norm).resolve()
        if resolved != self.workdir and self.workdir not in resolved.parents:
            raise ValueError(f"path escapes repo: {rel!r}")
        return resolved

    def _run_eg(self, argv: list[str]) -> str:
        proc = subprocess.run([self.eg_bin, "--root", str(self.workdir), "--no-journal", *argv], cwd=self.workdir, env=self.eg_env, capture_output=True, text=True)
        out = (proc.stdout or "").strip()
        err = (proc.stderr or "").strip()
        return (out or err or "no results")[:MAX_TOOL_OUTPUT_CHARS]

    def _grep_raw(self, pattern: str, path: str = ".", glob: str = "") -> str:
        base = self.workdir if path in ("", ".") else self._safe_path(path)
        if not base.exists():
            return f"error: path not found: {path}"
        try:
            rx = re.compile(pattern)
        except re.error as exc:
            return f"error: invalid regex: {exc}"
        hits = []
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
                            return "\n".join(hits)[:MAX_TOOL_OUTPUT_CHARS]
            except OSError:
                continue
        return "\n".join(hits)[:MAX_TOOL_OUTPUT_CHARS] if hits else "no matches"

    def dispatch(self, name: str, args: dict) -> str:
        self.tool_calls += 1
        self.seq.append(name)
        try:
            if name == "grep_search":
                pat = str(args.get("pattern", ""))
                is_rx = bool(args.get("is_regex", False))
                if self.arm == "A4" and args.get("path", ".") in ("", ".") and not args.get("glob"):
                    sym = is_pure_symbol_query(pat, is_rx)
                    if sym:
                        if sym in self.redirected_terms:
                            self.retry_escapes += 1
                        else:
                            probe = self._run_eg(["search", sym, "--limit", "5"])
                            hits = extract_probe_hits(probe, sym)
                            if hits:
                                self.redirects += 1
                                self.redirected_terms.add(sym)
                                self.seq.append("pretool_redirect")
                                return (
                                    f"engram PreToolUse soft-redirect: `eg search \"{sym}\" --limit 5` already found {len(hits)} symbol hit(s):\n"
                                    + "\n".join(hits)
                                    + "\nUse `eg_context` or `eg_callers` on the symbol above, or retry `grep_search` if you still need text grep."
                                )
                self.grep_calls += 1
                return self._grep_raw(pat, str(args.get("path", ".")), str(args.get("glob", "")))

            if name == "find_files":
                self.grep_calls += 1
                pat = str(args.get("pattern", "*"))
                sub = str(args.get("path", "."))
                base = self.workdir if sub in ("", ".") else self._safe_path(sub)
                if not base.exists():
                    return f"error: path not found: {sub}"
                out = []
                for f in sorted(base.rglob("*")):
                    if f.is_symlink() or not f.is_file() or not f.resolve().is_relative_to(self.workdir):
                        continue
                    rel = f.relative_to(self.workdir).as_posix()
                    if rel.startswith(".engram/") or "__pycache__" in rel:
                        continue
                    if not pat or fnmatch.fnmatch(rel, pat) or fnmatch.fnmatch(f.name, pat):
                        out.append(rel)
                        if len(out) >= 120:
                            break
                return "\n".join(out)[:MAX_TOOL_OUTPUT_CHARS] if out else "no files"

            if name == "read_file":
                self.read_calls += 1
                target = self._safe_path(str(args.get("path", "")))
                if not target.is_file():
                    return "error: file not found"
                start = max(1, int(args.get("start_line", 1) or 1))
                end = min(start + MAX_READ_LINES - 1, max(start, int(args.get("end_line", start + 119) or start + 119)))
                lines = target.read_text(encoding="utf-8", errors="replace").splitlines()
                sliced = [f"{i}: {lines[i - 1]}" for i in range(start, min(end, len(lines)) + 1)]
                return "\n".join(sliced)[:MAX_TOOL_OUTPUT_CHARS]

            if name == "eg_search":
                self.eg_calls += 1
                return self._run_eg(["search", "--limit", str(min(25, int(args.get("limit", 10)))), "--max-bytes", "5000", "--", str(args.get("terms", ""))])
            if name == "eg_context":
                self.eg_calls += 1
                names = args.get("names") or ([args["name"]] if args.get("name") else [])
                cmd = ["context", "--max-bytes", "5000"]
                if args.get("body"):
                    cmd += ["--body", "--max-lines", "60"]
                if int(args.get("hops", 1) or 1) == 2:
                    cmd += ["--hops", "2"]
                cmd.extend(["--", *[str(n) for n in names[:10]]])
                return self._run_eg(cmd)
            if name == "eg_callers":
                self.eg_calls += 1
                return self._run_eg(["callers", "--depth", str(min(3, int(args.get("depth", 1)))), "--limit", "30", "--", str(args.get("name", ""))])
            if name == "eg_impact":
                self.eg_calls += 1
                cmd = ["impact", "--depth", str(min(3, int(args.get("depth", 1)))), "--limit", "30"]
                if args.get("symbol"):
                    cmd += ["--symbol", str(args["symbol"])]
                if args.get("split_tests"):
                    cmd.append("--split-tests")
                if args.get("file"):
                    safe_file = self._safe_path(str(args["file"])).relative_to(self.workdir).as_posix()
                    cmd.extend(["--", safe_file])
                return self._run_eg(cmd)
            if name == "eg_symbols":
                self.eg_calls += 1
                raw_path = str(args.get("path", ".")).strip()
                safe_path = "." if raw_path in ("", ".") else self._safe_path(raw_path).relative_to(self.workdir).as_posix()
                cmd = ["symbols", "--limit", "30"]
                if args.get("outline"):
                    cmd.append("--outline")
                if args.get("ranked"):
                    cmd.append("--ranked")
                if args.get("seed"):
                    cmd += ["--seed", str(args["seed"])]
                cmd.extend(["--", safe_path])
                return self._run_eg(cmd)
            return f"error: unknown tool {name!r}"
        except Exception as exc:
            return f"error: {exc}"


def norm_path_str(p: str) -> str:
    norm = str(p).strip().replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    return norm


def norm(p: str) -> str:
    return norm_path_str(p)


def _norm_symbol(sym: object) -> str:
    return str(sym or "").strip().replace("::", ".").removeprefix("src.")


def f1(pred: set[str], truth: set[str]) -> float:
    if not truth and not pred:
        return 1.0
    if not truth or not pred:
        return 0.0
    h = len(pred & truth)
    return 0.0 if h == 0 else 2 * h / (len(pred) + len(truth))


def grade(row: dict, parsed: dict) -> float:
    cat, gt = row["category"], row["gt"]
    if cat == "impact":
        return round((f1({norm(p) for p in (parsed.get("affected_files") or [])}, {norm(p) for p in gt["affected_files"]}) + f1({norm(p) for p in (parsed.get("affected_tests") or [])}, {norm(p) for p in gt["affected_tests"]})) / 2, 4)
    if cat == "rootcause":
        gf = norm(parsed.get("root_file", "")) == gt["root_file"]
        gs = str(parsed.get("root_symbol", "")).strip().replace(".src.", ".").removeprefix("src.") == gt["root_symbol"].replace(".src.", ".").removeprefix("src.")
        gc = str(parsed.get("cause_code", "")).strip() == gt["cause_code"]
        return 1.0 if (gf and gs and gc) else 0.0
    expected = gt.get("expected_call")
    code = parsed.get("code")
    if not isinstance(code, str) or not code.strip():
        return 0.0
    declared = parsed.get("reused_symbol")
    if expected is None:
        return 1.0 if declared in (None, "") else 0.0
    expected_sym = _norm_symbol(gt.get("reused_symbol"))
    declared_ok = bool(expected_sym) and _norm_symbol(declared) == expected_sym
    if not declared_ok:
        return 0.0
    if row["repo"] == "cattrs":
        try:
            tree = ast.parse(code)
            redefined = any(
                isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef)) and n.name == expected
                for n in ast.walk(tree)
            )
            if redefined:
                return 0.0
            used = any((isinstance(n, ast.Call) and ((isinstance(n.func, ast.Name) and n.func.id == expected) or (isinstance(n.func, ast.Attribute) and n.func.attr == expected))) for n in ast.walk(tree))
            return 1.0 if used else 0.0
        except SyntaxError:
            return 0.0
    redefined = re.search(rf"\bfn\s+{re.escape(expected)}\b", code) is not None
    if redefined:
        return 0.0
    return 1.0 if re.search(rf"\b{re.escape(expected)}\b", code) else 0.0


def output_schema_hint(cat: str) -> str:
    if cat == "impact":
        return '{"affected_files": [repo-relative paths], "affected_tests": [paths under tests/]}'
    if cat == "rootcause":
        return f'{{"root_file": "...", "root_symbol": "...", "cause_code": one of {json.dumps(CAUSE_CODES)}}}'
    return '{"reused_symbol": "<existing qualname or null>", "code": "<valid source>"}'


def clean_question(text: str) -> str:
    cleaned = re.sub(r"\s*Reply with JSON only:.*?(?=\n\nPytest failure excerpt:|$)", "", text, flags=re.DOTALL)
    cleaned = re.sub(r"\s*Output protocol:.*", "", cleaned, flags=re.DOTALL)
    return re.sub(r"\s*Answer only with JSON:.*", "", cleaned, flags=re.DOTALL).strip()


def extract_json(text: str) -> tuple[dict | None, bool]:
    cleaned = THINK_RE.sub("", text or "").strip()
    fence = FENCE_RE.search(cleaned)
    if fence:
        cleaned = fence.group(1).strip()
    s, e = cleaned.find("{"), cleaned.rfind("}")
    if s == -1 or e <= s:
        return None, False
    try:
        obj = json.loads(cleaned[s : e + 1])
        return (obj, True) if isinstance(obj, dict) else (None, False)
    except json.JSONDecodeError:
        return None, False


def build_rows(bundles: dict[str, Path]) -> tuple[dict[tuple[str, str], dict], list[dict]]:
    task_map: dict[tuple[str, str], dict] = {}
    rows: list[dict] = []
    for repo in ("cattrs", "clap"):
        doc = json.loads((bundles[repo] / "v2_tasks.json").read_text(encoding="utf-8"))
        chosen = []
        for cat in ("impact", "rootcause", "reuse"):
            chosen.extend([s for s in doc["samples"] if s["category"] == cat][:4])
        for s in chosen:
            task_map[(repo, s["sample_id"])] = {**s, "repo": repo, "bundle_dir": bundles[repo]}
            for arm in ("A0", "A1", "A4"):
                rows.append({"repo": repo, "sample_id": s["sample_id"], "arm": arm})
    limit = int(os.environ.get("SAMPLE_LIMIT", "0") or 0)
    if limit > 0:
        rows = rows[:limit]
    return task_map, rows


def materialize(row: dict, eg_bin: str) -> tuple[Path, Path]:
    scratch = Path(tempfile.mkdtemp(prefix=f"steer-{row['repo']}-{row['sample_id']}-"))
    workdir, global_dir = scratch / "repo", scratch / "eg-global"
    workdir.mkdir()
    global_dir.mkdir()
    with tarfile.open(row["bundle_dir"] / "corpus.pack", "r:gz") as tf:
        members = (
            entry for entry in tf
            if (entry.isfile() or entry.isdir())
            and not any(part == ".git" or part.startswith(".env") for part in Path(entry.name).parts)
        )
        tf.extractall(workdir, members=members, filter="data")
    if row["category"] == "rootcause" and row.get("mutation"):
        for edit in row["mutation"].get("edits", []):
            t = workdir / edit["file"]
            txt = t.read_text(encoding="utf-8")
            t.write_text(txt.replace(edit["old"], edit["new"]), encoding="utf-8")
        env = {"PATH": os.environ.get("PATH", ""), "HOME": str(scratch), "ENGRAM_GLOBAL_DIR": str(global_dir), "EG_AUTO_BUILD": "0"}
        subprocess.run([eg_bin, "--root", str(workdir), "--no-journal", "build"], cwd=workdir, env=env, check=True, capture_output=True)
    return workdir, global_dir


def self_test() -> int:
    bundles = resolve_bundle_dirs()
    eg_bin = resolve_eg_bin(bundles["cattrs"])
    task_map, rows = build_rows(bundles)
    assert len(rows) == 72, f"expected 72 rows, got {len(rows)}"
    assert is_pure_symbol_query("BaseConverter", False) == "BaseConverter"
    assert is_pure_symbol_query("def\\s+foo", False) == ""
    assert is_pure_symbol_query("BaseConverter", True) == ""
    assert extract_probe_hits("x.py:1 function x.BaseConverterFactory [callers=1]", "BaseConverter") == []
    sample = next(v for v in task_map.values() if v["repo"] == "cattrs" and v["category"] == "impact")
    w, g = materialize(sample, eg_bin)
    try:
        sb = SteeringSandbox(w, g, eg_bin, "A4")
        r1 = sb.dispatch("grep_search", {"pattern": "BaseConverter"})
        assert "PreToolUse soft-redirect" in r1 and sb.redirects == 1
        r2 = sb.dispatch("grep_search", {"pattern": "BaseConverter"})
        assert sb.retry_escapes == 1 and "PreToolUse soft-redirect" not in r2
        r3 = sb.dispatch("grep_search", {"pattern": "def\\s+is_sequence", "is_regex": True})
        assert "is_sequence" in r3 and sb.redirects == 1 and sb.false_blocks == 0
        scoped = sb.dispatch("grep_search", {"pattern": "BaseConverter", "path": "src/cattrs"})
        assert "PreToolUse soft-redirect" not in scoped and sb.redirects == 1
    finally:
        shutil.rmtree(g.parent, ignore_errors=True)
    print(f"engram_eval_steering_v16 self-test: ALL PASSED (rows={len(rows)})")
    return 0


if "--self-test" not in sys.argv:
    BUNDLES = resolve_bundle_dirs()
    EG_BIN = resolve_eg_bin(BUNDLES["cattrs"])
    TASK_MAP, ROWS = build_rows(BUNDLES)
else:
    BUNDLES, EG_BIN, TASK_MAP, ROWS = {}, "", {}, []


@kbench.task(name="engram-eval-steering-v16", description="Antigravity Arm A4 lifecycle steering ablation (A0 vs A1 vs A4).")
def engram_eval_steering_v16(llm, repo: str, sample_id: str, arm: str) -> float:
    row = TASK_MAP[(repo, sample_id)]
    workdir, global_dir = materialize(row, EG_BIN)
    sb = SteeringSandbox(workdir, global_dir, EG_BIN, arm)
    final_obj: dict | None = None
    parse_ok = False
    turns = 0
    try:
        card = (TURN0_CARD + "\n") if arm in ("A1", "A4") else ""
        for attempt in range(2):
            empty_abort = False
            with kbench.chats.new(f"{arm}|{repo}|{sample_id}" + ("|retry" if attempt else "")):
                next_msg = (
                    f"Repository: {repo} (local sandboxed checkout).\n"
                    f"You have up to {MAX_TURNS} tool turns. You MUST inspect the repository using tools before answering.\n\n"
                    f"{FS_TOOLS_DESC}{EG_TOOLS_DESC}\n{card}"
                    f"Question:\n{clean_question(row['question'])}\n\n"
                    "Protocol (reply ONLY with valid JSON on every turn, no prose):\n"
                    '- Start by calling a tool, e.g. {"tool": "eg_search", "args": {"terms": "..."}} or {"tool": "grep_search", "args": {"pattern": "..."}}\n'
                    '- When ready to answer: {"final": <answer_object>}\n'
                    f"Expected <answer_object>: {output_schema_hint(row['category'])}"
                )
                for t in range(1, MAX_TURNS + 1):
                    turns = t
                    reply = llm.prompt(next_msg, reasoning=os.environ.get("REASONING", "low"), extra_api_params={"max_tokens": MAX_OUTPUT_TOKENS})
                    if not (reply or "").strip():
                        empty_abort = True
                        break
                    obj, ok = extract_json(reply)
                    if not ok or obj is None:
                        next_msg = 'Invalid JSON. Reply ONLY with {"tool": "...", "args": {...}} or {"final": {...}}.'
                        continue
                    if "final" in obj and isinstance(obj["final"], dict):
                        if sb.tool_calls == 0:
                            next_msg = "Call a tool first before answering."
                            continue
                        final_obj = obj["final"]
                        parse_ok = True
                        break
                    if "tool" in obj:
                        raw_args = obj.get("args")
                        targs = raw_args if isinstance(raw_args, dict) else {k: v for k, v in obj.items() if k != "tool"}
                        obs = sb.dispatch(str(obj["tool"]), targs)
                        next_msg = f"Tool result ({obj['tool']}):\n{obs}\n\nContinue or return {{\"final\": ...}}."
                        continue
                    if any(k in obj for k in ("affected_files", "root_file", "reused_symbol")):
                        if sb.tool_calls == 0:
                            next_msg = "Call a tool first before answering."
                            continue
                        final_obj = obj
                        parse_ok = True
                        break
                    next_msg = 'Missing "tool" or "final" key. Reply ONLY with JSON.'
            if not (empty_abort and sb.tool_calls == 0 and attempt == 0):
                break
    finally:
        shutil.rmtree(global_dir.parent, ignore_errors=True)

    score_val = grade(row, final_obj) if (parse_ok and final_obj is not None) else 0.0
    kbench.assertions.assert_true(
        parse_ok,
        expectation=(
            f"meta={repo}|{sample_id}|{arm}|{row['category']} score={score_val:.4f} parse_ok={parse_ok} "
            f"turns={turns} tool_calls={sb.tool_calls} eg_calls={sb.eg_calls} grep_calls={sb.grep_calls} "
            f"redirects={sb.redirects} retry_escapes={sb.retry_escapes} false_blocks={sb.false_blocks} "
            f"seq={','.join(sb.seq) if sb.seq else 'none'}"
        ),
    )
    return score_val


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        raise SystemExit(self_test())
    logging.basicConfig(level=logging.INFO, format="%(message)s")
    llm = kbench.llms[os.environ["LLM"]] if os.environ.get("LLM") else kbench.llm
    try:
        import pandas as pd  # noqa: PLC0415
        frame = pd.DataFrame(ROWS)
    except ImportError:
        frame = {"repo": [r["repo"] for r in ROWS], "sample_id": [r["sample_id"] for r in ROWS], "arm": [r["arm"] for r in ROWS]}
    runs = engram_eval_steering_v16.evaluate(llm=[llm], evaluation_data=frame, n_jobs=1, max_attempts=2, retry_delay=15, remove_run_files=False)
    print(f"runs={len(runs)}")
