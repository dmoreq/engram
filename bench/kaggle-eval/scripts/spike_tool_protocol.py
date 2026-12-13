#!/usr/bin/env python3
"""Phase 0 spike: verify Structured JSON ReAct loop across all 5 proxy models."""

import json
import re
import sys
import traceback
import kaggle_benchmarks as kbench

MODELS = [
    "google/gemini-3-flash-preview",
    "google/gemini-3.1-flash-lite-preview",
    "openai/gpt-5.4-nano-2026-03-17",
    "openai/gpt-oss-120b",
    "anthropic/claude-sonnet-5@default",
]
THINK_RE = re.compile(r"<think>.*?</think>", re.DOTALL | re.IGNORECASE)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.DOTALL)


def extract_json(text: str) -> dict | None:
    cleaned = THINK_RE.sub("", text or "").strip()
    fence = FENCE_RE.search(cleaned)
    if fence:
        cleaned = fence.group(1).strip()
    start, end = cleaned.find("{"), cleaned.rfind("}")
    if start == -1 or end <= start:
        return None
    try:
        obj = json.loads(cleaned[start : end + 1])
        return obj if isinstance(obj, dict) else None
    except json.JSONDecodeError:
        return None


def run_react_probe(model_slug: str) -> tuple[bool, str]:
    llm = kbench.llms[model_slug]
    sys_prompt = (
        "You have one tool: add_numbers(a: int, b: int).\n"
        'To call it, reply ONLY with JSON: {"tool": "add_numbers", "args": {"a": 1, "b": 2}}.\n'
        'When done, reply ONLY with JSON: {"final": {"sum": 3}}.'
    )
    with kbench.chats.new(f"react-spike-{model_slug}"):
        r1 = llm.prompt(
            f"{sys_prompt}\n\nTask: Compute 17 + 25 using add_numbers.",
            reasoning="low",
            extra_api_params={"max_tokens": 1024},
        )
        obj1 = extract_json(r1)
        if not obj1 or obj1.get("tool") != "add_numbers":
            return False, f"turn1 bad: {r1!r}"
        args = obj1.get("args") or {}
        res = int(args["a"]) + int(args["b"])
        r2 = llm.prompt(
            f"Tool result (add_numbers): {res}\nNow return the final JSON.",
            reasoning="low",
            extra_api_params={"max_tokens": 1024},
        )
        obj2 = extract_json(r2)
        ok = bool(obj2 and (obj2.get("final") or {}).get("sum") == 42)
        return ok, f"t1={obj1} t2={obj2}"


def main() -> int:
    all_ok = True
    for slug in MODELS:
        try:
            ok, detail = run_react_probe(slug)
        except Exception as exc:
            ok = False
            detail = f"{type(exc).__name__}: {exc}"
            traceback.print_exc(limit=2)
        print(f"{slug:38s} -> {'PASS' if ok else 'FAIL'} | {detail}", flush=True)
        all_ok = all_ok and ok
    print(f"LOCKED_PROTOCOL: {'json-react' if all_ok else 'FAILED'}", flush=True)
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
