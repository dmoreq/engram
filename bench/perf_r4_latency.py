#!/usr/bin/env python3
"""Head-to-head A/B latency benchmark: pre-wave1 (db6c4a2) vs R4 (HEAD).

Stdlib Python only. Copies the repository (including .git/ for DIRC/diff paths,
excluding target/, .engram/, .tmp/) into isolated temporary sandboxes and measures
both Cold CLI (--no-journal) and Warm in-process MCP (`eg mcp`) latency.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]


def pct(samples: list[float], q: float) -> float:
    if not samples:
        return 0.0
    s = sorted(samples)
    pos = (len(s) - 1) * q
    lo = math.floor(pos)
    hi = math.ceil(pos)
    if lo == hi:
        return round(s[lo], 2)
    return round(s[lo] + (s[hi] - s[lo]) * (pos - lo), 2)


def summarize(samples: list[float]) -> dict:
    return {
        "n": len(samples),
        "p50_ms": pct(samples, 0.50),
        "p95_ms": pct(samples, 0.95),
        "p99_ms": pct(samples, 0.99),
        "mean_ms": round(statistics.mean(samples), 2) if samples else 0.0,
    }


def make_sandbox(dst: Path) -> None:
    shutil.copytree(
        REPO,
        dst,
        ignore=shutil.ignore_patterns("target", ".engram", ".tmp", "__pycache__", ".venv", "node_modules"),
    )
    # Apply a deterministic 1-line comment edit for --diff benchmarks (`impact --diff`, `reuse`, `symbols --diff`).
    target = dst / "src" / "cli.rs"
    if target.exists():
        target.write_text(target.read_text(encoding="utf-8") + "\n// bench dirty marker\n", encoding="utf-8")


def sandbox_env(sandbox: Path) -> dict[str, str]:
    home = sandbox.parent / f"{sandbox.name}-home"
    global_dir = sandbox.parent / f"{sandbox.name}-global"
    home.mkdir(parents=True, exist_ok=True)
    global_dir.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["HOME"] = str(home)
    env["ENGRAM_GLOBAL_DIR"] = str(global_dir)
    return env


def seed_memory(eg_bin: Path, sandbox: Path) -> None:
    notes = [
        ("bench/note-1", "decision", "resolver ranking uses PageRank and FTS5 BM25 fusion"),
        ("bench/note-2", "gotcha", "build.lock serializes index.db atomic rename swaps"),
        ("bench/note-3", "fact", "engram-judge-core runs deterministic veto without IPC"),
    ]
    env = sandbox_env(sandbox)
    for key, kind, body in notes:
        subprocess.run(
            [str(eg_bin), "--no-journal", "--root", str(sandbox), "mem", "write", key, "--kind", kind, "--body", body],
            env=env,
            check=True,
            capture_output=True,
            text=True,
        )


def bench_cli(eg_bin: Path, sandbox: Path, args: list[str], warmup: int, runs: int, allow_exit1: bool = False) -> dict:
    cmd = [str(eg_bin), "--no-journal", "--root", str(sandbox), *args]
    env = sandbox_env(sandbox)
    for _ in range(warmup):
        p = subprocess.run(cmd, cwd=sandbox, env=env, capture_output=True, text=True)
        if p.returncode not in ((0, 1) if allow_exit1 else (0,)):
            raise RuntimeError(f"CLI failed ({p.returncode}): {' '.join(args)}\n{p.stderr}")
    samples = []
    for _ in range(runs):
        t0 = time.perf_counter()
        p = subprocess.run(cmd, cwd=sandbox, env=env, capture_output=True, text=True)
        dt = (time.perf_counter() - t0) * 1000.0
        if p.returncode not in ((0, 1) if allow_exit1 else (0,)):
            raise RuntimeError(f"CLI failed ({p.returncode}): {' '.join(args)}\n{p.stderr}")
        samples.append(dt)
    return summarize(samples)


class McpClient:
    def __init__(self, eg_bin: Path, sandbox: Path) -> None:
        self.proc = subprocess.Popen(
            [str(eg_bin), "--no-journal", "mcp"],
            cwd=sandbox,
            env=sandbox_env(sandbox),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self.req_id = 0
        self._rpc(
            "initialize",
            {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "perf-bench", "version": "1.0"},
            },
        )

    def _rpc(self, method: str, params: dict) -> tuple[dict, float]:
        assert self.proc.stdin and self.proc.stdout
        self.req_id += 1
        msg = json.dumps({"jsonrpc": "2.0", "id": self.req_id, "method": method, "params": params})
        t0 = time.perf_counter()
        self.proc.stdin.write(msg + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        dt = (time.perf_counter() - t0) * 1000.0
        if not line:
            err = self.proc.stderr.read() if self.proc.stderr else ""
            raise RuntimeError(f"MCP EOF on {method}: {err}")
        resp = json.loads(line)
        if "error" in resp:
            raise RuntimeError(f"MCP error on {method}: {resp['error']}")
        return resp, dt

    def call_tool(self, name: str, arguments: dict) -> float:
        _, dt = self._rpc("tools/call", {"name": name, "arguments": arguments})
        return dt

    def close(self) -> None:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()


def bench_mcp(eg_bin: Path, sandbox: Path, tools: list[tuple[str, dict]], warmup: int, runs: int) -> dict[str, dict]:
    client = McpClient(eg_bin, sandbox)
    out: dict[str, dict] = {}
    try:
        for label, tool_name, arguments in tools:
            for _ in range(warmup):
                client.call_tool(tool_name, arguments)
            samples = [client.call_tool(tool_name, arguments) for _ in range(runs)]
            out[label] = summarize(samples)
    finally:
        client.close()
    return out


def compare(before_s: dict, after_s: dict) -> dict:
    b50 = before_s["p50_ms"]
    a50 = after_s["p50_ms"]
    speedup = round(b50 / a50, 2) if a50 > 0 else 0.0
    delta_pct = round(100.0 * (a50 - b50) / b50, 1) if b50 > 0 else 0.0
    return {
        "before": before_s,
        "after": after_s,
        "p50_speedup_x": speedup,
        "p50_delta_pct": delta_pct,
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--before-bin", required=True)
    ap.add_argument("--after-bin", required=True)
    ap.add_argument("--before-sha", default="db6c4a2")
    ap.add_argument("--after-sha", default="HEAD")
    ap.add_argument("--runs", type=int, default=21)
    ap.add_argument("--warmup", type=int, default=3)
    ap.add_argument("--build-runs", type=int, default=5)
    ap.add_argument("--out", default=str(REPO / "bench/baselines/perf-r4-latency.json"))
    args = ap.parse_args()

    before_bin = Path(args.before_bin).resolve()
    after_bin = Path(args.after_bin).resolve()

    with tempfile.TemporaryDirectory(prefix="eg-perf-r4-") as tmp_str:
        tmp = Path(tmp_str)
        sb_before = tmp / "before"
        sb_after = tmp / "after"
        make_sandbox(sb_before)
        make_sandbox(sb_after)
        seed_memory(before_bin, sb_before)
        seed_memory(after_bin, sb_after)

        cli_cases = [
            ("build --force", ["build", "--force"], 1, args.build_runs, False),
            ("build (no-op)", ["build"], args.warmup, args.runs, False),
            ("search", ["search", "resolve_call"], args.warmup, args.runs, False),
            ("context --hops 2", ["context", "run_build", "--hops", "2"], args.warmup, args.runs, False),
            ("symbols --ranked", ["symbols", ".", "--ranked", "--seed", "resolver"], args.warmup, args.runs, False),
            ("impact --diff", ["impact", "--diff"], args.warmup, args.runs, True),
            ("reuse", ["reuse"], args.warmup, args.runs, True),
            ("arch", ["arch"], args.warmup, args.runs, False),
            ("mem query", ["mem", "query", "resolver"], args.warmup, args.runs, False),
        ]

        cli_before = {}
        cli_after = {}
        for label, cmd_args, w, r, allow_1 in cli_cases:
            cli_before[label] = bench_cli(before_bin, sb_before, cmd_args, w, r, allow_1)
            cli_after[label] = bench_cli(after_bin, sb_after, cmd_args, w, r, allow_1)

        mcp_cases_before = [
            ("search", "search", {"terms": "resolve_call", "root": str(sb_before)}),
            ("context (hops=2)", "context", {"name": "run_build", "hops": 2, "root": str(sb_before)}),
            ("symbols (ranked)", "symbols", {"file": ".", "ranked": True, "seed": "resolver", "root": str(sb_before)}),
            ("impact (diff)", "impact", {"diff": True, "root": str(sb_before)}),
            ("reuse", "reuse", {"root": str(sb_before)}),
            ("arch", "arch", {"root": str(sb_before)}),
            ("mem_query", "mem_query", {"terms": "resolver", "root": str(sb_before)}),
        ]
        mcp_cases_after = [
            (lbl, tool, {**params, "root": str(sb_after)}) for lbl, tool, params in mcp_cases_before
        ]
        mcp_before = bench_mcp(before_bin, sb_before, mcp_cases_before, args.warmup, args.runs)
        mcp_after = bench_mcp(after_bin, sb_after, mcp_cases_after, args.warmup, args.runs)

    payload = {
        "era": 11,
        "date": "2026-12-18",
        "before_sha": args.before_sha,
        "after_sha": args.after_sha,
        "platform": {
            "system": platform.system(),
            "machine": platform.machine(),
            "cpu_count": os.cpu_count(),
        },
        "config": {"runs": args.runs, "warmup": args.warmup, "build_runs": args.build_runs},
        "cold_cli": {lbl: compare(cli_before[lbl], cli_after[lbl]) for lbl, *_ in cli_cases},
        "warm_mcp": {lbl: compare(mcp_before[lbl], mcp_after[lbl]) for lbl, *_ in mcp_cases_before},
    }
    out_path = Path(args.out)
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path}")
    for section in ("cold_cli", "warm_mcp"):
        print(f"=== {section} ===")
        for k, v in payload[section].items():
            print(
                f"  {k:18s}: before_p50={v['before']['p50_ms']:7.2f}ms -> after_p50={v['after']['p50_ms']:7.2f}ms "
                f"({v['p50_speedup_x']}x, {v['p50_delta_pct']:+.1f}%)"
            )


if __name__ == "__main__":
    main()
