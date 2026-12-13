#!/usr/bin/env python3
"""Kaggle Benchmarks task: engram-pack vs naive-grep on the pinned cattrs corpus.

Two arms share one prompt template, one output schema and one output-token cap;
only the context block changes. Scoring is deterministic (JSON sets, AST checks,
exact match), never an LLM judge.

Local run (smoke):
    SNAPSHOT_PATH=results/snapshot.json SAMPLE_LIMIT=8 ARMS=naive-grep,engram-pack \
        .venv/bin/python tasks/engram_eval_bench.py

Remote run:
    kaggle b t push engram-eval-bench -f tasks/engram_eval_bench.py --wait
    kaggle b t run engram-eval-bench -m <model> --wait
"""

import ast
import json
import logging
import os
import re
import sys
import zlib
from base64 import b64decode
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
MAX_OUTPUT_TOKENS = {"impact": 4096, "rootcause": 4096, "reuse": 6144, "memory": 4096}
KAGGLE_SNAPSHOT = Path("/kaggle/input/engram-eval-snapshot/snapshot.json")
THINK_RE = re.compile(r"<think>.*?</think>", re.DOTALL | re.IGNORECASE)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.DOTALL)

log = logging.getLogger("engram-eval-bench")


def snapshot_candidates() -> list[Path]:
    """Candidate snapshot paths; the task also runs as a notebook without __file__."""
    candidates = [KAGGLE_SNAPSHOT]
    try:
        candidates.append(Path(__file__).resolve().parents[1] / "results" / "snapshot.json")
    except NameError:
        pass
    candidates.append(Path.cwd() / "results" / "snapshot.json")
    mount = Path("/kaggle/input")
    if mount.is_dir():
        candidates.extend(sorted(mount.rglob("snapshot.json")))
    return candidates


def load_snapshot() -> dict:
    """Resolve the snapshot from env, the Kaggle dataset mount, or the inline blob."""
    path_env = os.environ.get("SNAPSHOT_PATH")
    candidates = ([Path(path_env)] if path_env else []) + snapshot_candidates()
    for path in candidates:
        if path.is_file():
            return json.loads(path.read_text(encoding="utf-8"))
    try:
        from _snapshot_inline import SNAPSHOT_ZB64  # noqa: PLC0415

        return json.loads(zlib.decompress(b64decode(SNAPSHOT_ZB64)))
    except ImportError:
        pass
    raise SystemExit("snapshot not found: set SNAPSHOT_PATH or attach the dataset")


def stratified(samples: list[dict], limit: int) -> list[dict]:
    """Take `limit // 4` paired samples from each category, never a raw prefix slice."""
    if limit <= 0 or limit >= len(samples):
        return samples
    per_category = max(1, limit // 4)
    chosen: list[dict] = []
    for category in CATEGORIES:
        chosen.extend([s for s in samples if s["category"] == category][:per_category])
    return chosen


def extract_json(text: str) -> tuple[dict | None, bool]:
    """Strip reasoning text and fences, then parse the outermost JSON object."""
    cleaned = THINK_RE.sub("", text or "").strip()
    fence = FENCE_RE.search(cleaned)
    if fence:
        cleaned = fence.group(1).strip()
    start, end = cleaned.find("{"), cleaned.rfind("}")
    if start == -1 or end <= start:
        return None, False
    try:
        parsed = json.loads(cleaned[start : end + 1])
    except json.JSONDecodeError:
        return None, False
    return (parsed, True) if isinstance(parsed, dict) else (None, False)


def build_prompt(row: dict, context: str) -> str:
    """One template for every arm; only the context block differs."""
    category = row["category"]
    if category == "impact":
        schema = (
            'Answer with one JSON object: {"affected_files": [repo-relative paths], '
            '"affected_tests": [repo-relative paths under tests/]}. '
            "Both lists may be empty. Exclude the defining file itself."
        )
    elif category == "rootcause":
        enum = ", ".join(f'"{code}"' for code in CAUSE_CODES)
        schema = (
            'Answer with one JSON object: {"root_file": "src/...py", '
            '"root_symbol": "src.module.Class.method", "cause_code": "<code>"}. '
            f"cause_code is one of: {enum}."
        )
    elif category == "reuse":
        schema = (
            'Answer with one JSON object: {"reused_symbol": "<existing dotted qualname '
            'or null>", "code": "<python source>"}. The code must be valid Python. '
            "If an existing helper already implements the behavior, call it instead of "
            "reimplementing; otherwise use null and write fresh code."
        )
    else:
        schema = (
            'Answer with one JSON object: {"rule_key": "<memory note key>", '
            '"violates_rule": true|false}. Use the active rule; superseded keys are wrong. '
            "Return only the bare key (e.g. mem.foo-bar), without revision or metadata suffixes."
        )
    return (
        f"Repository: python-attrs/cattrs at commit {row.get('commit', 'pinned')}.\n"
        f"Retrieved context for this question is between the <context> tags.\n\n"
        f"<context>\n{context}\n</context>\n\n"
        f"Question: {row['question']}\n\n"
        f"{schema}\nReply with the JSON object only, no prose."
    )


def normalize(path: str) -> str:
    return str(path).strip().lstrip("./").replace("\\", "/")


def f1(predicted: set[str], truth: set[str]) -> float:
    if not truth and not predicted:
        return 1.0
    if not truth or not predicted:
        return 0.0
    hits = len(predicted & truth)
    precision = hits / len(predicted)
    recall = hits / len(truth)
    return 0.0 if precision + recall == 0 else 2 * precision * recall / (precision + recall)


def score_impact(row: dict, parsed: dict) -> tuple[float, dict]:
    gt = row["gt"]
    truth_files = {normalize(p) for p in gt["affected_files"]}
    truth_tests = {normalize(p) for p in gt["affected_tests"]}
    pred_files = {normalize(p) for p in parsed.get("affected_files", []) or []}
    pred_tests = {normalize(p) for p in parsed.get("affected_tests", []) or []}
    score = (f1(pred_files, truth_files) + f1(pred_tests, truth_tests)) / 2
    return score, {"f1_files": round(f1(pred_files, truth_files), 4), "f1_tests": round(f1(pred_tests, truth_tests), 4)}


def score_rootcause(row: dict, parsed: dict) -> tuple[float, dict]:
    gt = row["gt"]
    got_file = normalize(parsed.get("root_file", "")) == gt["root_file"]
    pred_sym = str(parsed.get("root_symbol", "")).strip().removeprefix("src.")
    gt_sym = gt["root_symbol"].removeprefix("src.")
    got_symbol = pred_sym == gt_sym
    got_cause = str(parsed.get("cause_code", "")).strip() == gt["cause_code"]
    score = 1.0 if (got_file and got_symbol and got_cause) else 0.0
    return score, {"file": got_file, "symbol": got_symbol, "cause": got_cause}


def calls_name(tree: ast.AST, name: str) -> bool:
    for node in ast.walk(tree):
        if isinstance(node, ast.Call):
            func = node.func
            if isinstance(func, ast.Name) and func.id == name:
                return True
            if isinstance(func, ast.Attribute) and func.attr == name:
                return True
    return False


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
    used = calls_name(tree, expected)
    declared_ok = declared not in (None, "")
    passed = used and declared_ok
    return (1.0 if passed else 0.0), {"parse": True, "called_helper": used, "declared_ok": declared == row["gt"]["reused_symbol"]}


def score_memory(row: dict, parsed: dict) -> tuple[float, dict]:
    gt = row["gt"]
    raw_key = str(parsed.get("rule_key", "")).strip()
    norm_key = re.sub(r"-r\d+$", "", raw_key.split()[0]) if raw_key else ""
    got_key = norm_key == gt["rule_key"]
    got_flag = parsed.get("violates_rule") is gt["violates_rule"]
    return (1.0 if (got_key and got_flag) else 0.0), {"key": got_key, "raw_exact": raw_key == gt["rule_key"], "flag": got_flag}


SCORERS = {
    "impact": score_impact,
    "rootcause": score_rootcause,
    "reuse": score_reuse,
    "memory": score_memory,
}


def score(row: dict, response: str) -> tuple[float, bool, str]:
    parsed, parse_ok = extract_json(response)
    if not parse_ok:
        return 0.0, False, "unparsable"
    value, detail = SCORERS[row["category"]](row, parsed)
    detail_text = ",".join(f"{k}={v}" for k, v in detail.items())
    return round(float(value), 4), True, detail_text


def build_rows(snapshot: dict) -> list[dict]:
    limit = int(os.environ.get("SAMPLE_LIMIT", "0") or 0)
    arms = [a.strip() for a in os.environ.get("ARMS", "naive-grep,engram-pack").split(",") if a.strip()]
    rows = []
    for sample in stratified(snapshot["samples"], limit):
        for arm in arms:
            if arm not in sample["arms"]:
                raise SystemExit(f"unknown arm: {arm}")
            rows.append({**sample, "arm": arm, "commit": snapshot["meta"]["commit"]})
    return rows


ROWS = build_rows(load_snapshot())
INDEX = {row["sample_id"]: row for row in ROWS}


@kbench.task(
    name="engram-eval-bench",
    description="Deterministic comparison of engram context packs against naive grep on cattrs.",
)
def engram_eval_bench(llm, sample_id: str, arm: str) -> float:
    row = next(r for r in ROWS if r["sample_id"] == sample_id and r["arm"] == arm)
    context = row["arms"][arm]["context"]
    prompt = build_prompt(row, context)
    with kbench.chats.new(f"{arm}|{row['category']}|{sample_id}"):
        response = llm.prompt(
            prompt,
            reasoning=os.environ.get("REASONING", "low"),
            extra_api_params={"max_tokens": MAX_OUTPUT_TOKENS[row["category"]]},
        )
    value, parse_ok, detail = score(row, response)
    kbench.assertions.assert_true(
        parse_ok,
        expectation=(
            f"meta={sample_id}|{arm}|{row['category']} score={value:.4f} "
            f"parse_ok={parse_ok} {detail}"
        ),
    )
    return value


def main() -> int:
    logging.basicConfig(level=logging.INFO, format="%(message)s")
    if not ROWS:
        raise SystemExit("no rows: check SNAPSHOT_PATH and ARMS")
    model_name = os.environ.get("LLM")
    llm = kbench.llms[model_name] if model_name else kbench.llm
    frame = {"sample_id": [r["sample_id"] for r in ROWS], "arm": [r["arm"] for r in ROWS]}
    try:
        import pandas as pd  # noqa: PLC0415

        frame = pd.DataFrame(frame).drop_duplicates()
    except ImportError:
        pass
    log.info("rows=%d arms=%s model=%s", len(ROWS), sorted({r["arm"] for r in ROWS}), model_name or "default")
    runs = engram_eval_bench.evaluate(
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
