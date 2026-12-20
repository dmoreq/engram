"""Minimal Kaggle Model Proxy client with retries and telemetry.

The proxy exposes an OpenAI-compatible surface at `$MODEL_PROXY_URL/openapi`.
It rejects `response_format`, so every arm uses prompt-only JSON extraction.
Cost is never estimated here: spend is derived from the Kaggle quota delta
around each batch (see `quota_delta_usd`).
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import time
from dataclasses import asdict, dataclass
from pathlib import Path

from openai import OpenAI

THINK_RE = re.compile(r"<(think|thinking)>.*?</\1>", re.DOTALL | re.IGNORECASE)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.DOTALL)


@dataclass
class Call:
    model: str
    latency_ms: float
    prompt_tokens: int
    completion_tokens: int
    text: str
    error: str = ""


def load_env(env_path: Path) -> None:
    if not env_path.is_file():
        raise SystemExit(f"missing env file: {env_path}")
    for line in env_path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, _, value = line.partition("=")
        os.environ.setdefault(key.strip(), value.strip().strip('"').strip("'"))


class Proxy:
    def __init__(self, env_path: Path, max_attempts: int = 4) -> None:
        load_env(env_path)
        base = os.environ["MODEL_PROXY_URL"].rstrip("/")
        if base.endswith(("/openapi", "/genai")):
            base = base.rsplit("/", 1)[0]
        self.client = OpenAI(base_url=base + "/openapi", api_key=os.environ["MODEL_PROXY_API_KEY"])
        self.max_attempts = max_attempts
        self._no_reasoning_models: set[str] = set()

    def ask(
        self,
        model: str,
        prompt: str,
        max_tokens: int = 256,
        system: str = "",
        reasoning: str = "low",
    ) -> Call:
        messages = []
        if system:
            messages.append({"role": "system", "content": system})
        messages.append({"role": "user", "content": prompt})
        last = ""
        use_reasoning = bool(reasoning) and (model not in self._no_reasoning_models)
        for attempt in range(self.max_attempts):
            started = time.perf_counter()
            try:
                kwargs: dict = {
                    "model": model,
                    "messages": messages,
                    "max_tokens": max_tokens,
                }
                if use_reasoning:
                    kwargs["extra_body"] = {"reasoning_effort": reasoning}
                resp = self.client.chat.completions.create(**kwargs)
                latency = (time.perf_counter() - started) * 1000
                usage = resp.usage
                return Call(
                    model=model,
                    latency_ms=round(latency, 1),
                    prompt_tokens=getattr(usage, "prompt_tokens", 0) or 0,
                    completion_tokens=getattr(usage, "completion_tokens", 0) or 0,
                    text=(resp.choices[0].message.content or "").strip(),
                )
            except Exception as exc:  # noqa: BLE001 - proxy transport errors are retried
                err_str = str(exc)
                if use_reasoning and ("400" in err_str or "reasoning" in err_str.lower()):
                    self._no_reasoning_models.add(model)
                    use_reasoning = False
                    last = f"{type(exc).__name__}: {exc}"
                    continue
                last = f"{type(exc).__name__}: {exc}"
                time.sleep(min(20.0, 1.5 * (2**attempt)))
        return Call(model=model, latency_ms=0.0, prompt_tokens=0, completion_tokens=0, text="", error=last)


def extract_json(text: str) -> dict | None:
    """Robust JSON object extraction for prompt-only responses."""
    cleaned = THINK_RE.sub("", text or "").strip()
    fence = FENCE_RE.search(cleaned)
    if fence:
        cleaned = fence.group(1).strip()
    for candidate in _balanced_objects(cleaned):
        try:
            parsed = json.loads(candidate)
        except json.JSONDecodeError:
            continue
        if isinstance(parsed, dict):
            return parsed
    return None


def _balanced_objects(text: str):
    start = None
    depth = 0
    in_string = False
    escape = False
    for idx, ch in enumerate(text):
        if in_string:
            if escape:
                escape = False
            elif ch == "\\":
                escape = True
            elif ch == '"':
                in_string = False
            continue
        if ch == '"':
            in_string = True
        elif ch == "{":
            if depth == 0:
                start = idx
            depth += 1
        elif ch == "}":
            if depth > 0:
                depth -= 1
                if depth == 0 and start is not None:
                    yield text[start : idx + 1]
                    start = None


def quota(kaggle_bin: Path) -> dict:
    out = subprocess.run(
        [str(kaggle_bin), "benchmarks", "quota", "--format", "json"],
        capture_output=True,
        text=True,
        check=False,
        timeout=30,
    )
    if out.returncode != 0:
        return {}
    try:
        rows = json.loads(out.stdout)
    except json.JSONDecodeError:
        return {}
    return {row["period"].lower(): row for row in rows if "period" in row}


def usd(value: str) -> float:
    return float(str(value).replace("$", "").replace(",", "") or 0)


def quota_delta_usd(before: dict, after: dict) -> dict:
    daily_before = usd(before.get("daily", {}).get("used", "0"))
    daily_after = usd(after.get("daily", {}).get("used", "0"))
    monthly_before = usd(before.get("monthly", {}).get("used", "0"))
    monthly_after = usd(after.get("monthly", {}).get("used", "0"))
    return {
        "daily_usd": round(daily_after - daily_before, 6),
        "monthly_usd": round(monthly_after - monthly_before, 6),
    }


def dump_call(call: Call) -> str:
    return json.dumps(asdict(call), ensure_ascii=False)
