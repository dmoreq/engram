#!/usr/bin/env python3
"""Offline ablation and scale benchmark for `eg arch` and hybrid PPR.

Stdlib Python only. Runs against `target/release/eg`:
1. PPR `EG_PPR_COCHANGE_BETA` sweep (`0.0, 0.15, 0.25, 0.40`) on `engram`.
2. Top-10 findings summary per `eg arch` section for manual precision audit.
3. Synthetic ~85k-symbol scale benchmark measuring `eg arch` p95 latency and RSS.
"""

from __future__ import annotations

import argparse
import os
import resource
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]


def run_timed(cmd: list[str], env: dict[str, str] | None = None) -> tuple[int, str, float]:
    t0 = time.perf_counter()
    proc = subprocess.run(cmd, cwd=REPO, env=env, text=True, capture_output=True)
    dt_ms = (time.perf_counter() - t0) * 1000.0
    return proc.returncode, proc.stdout, dt_ms


def p95(samples: list[float]) -> float:
    s = sorted(samples)
    idx = min(len(s) - 1, max(0, int(len(s) * 0.95 + 0.9999) - 1))
    return s[idx]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--eg", default=str(REPO / "target" / "release" / "eg"))
    ap.add_argument("--runs", type=int, default=7)
    args = ap.parse_args()
    eg = args.eg
    if not Path(eg).exists():
        print(f"missing binary: {eg}", file=sys.stderr)
        return 2

    rc, out, dt = run_timed([eg, "--no-journal", "build"])
    if rc != 0:
        print(f"eg build failed ({rc}): {out}", file=sys.stderr)
        return 1
    print(f"[build] engram indexed in {dt:.1f} ms")

    # 1. PPR co-change beta sweep
    print("\n=== 1. PPR Co-Change Beta Ablation (src/ --ranked --seed 'cli tools') ===")
    base_top: list[str] = []
    for beta in ["0.0", "0.15", "0.25", "0.40"]:
        env = dict(os.environ, EG_PPR_COCHANGE_BETA=beta)
        lats = []
        last_out = ""
        for _ in range(args.runs):
            rc, last_out, ms = run_timed(
                [eg, "--no-journal", "symbols", "src", "--ranked", "--seed", "cli tools", "--limit", "15"],
                env=env,
            )
            if rc != 0:
                print(f"ppr failed for beta={beta}: rc={rc}", file=sys.stderr)
                return 1
            lats.append(ms)
        syms = [l.split()[2] for l in last_out.splitlines() if l.startswith("src/") and len(l.split()) >= 3][:10]
        if not base_top:
            base_top = syms
        overlap = len(set(syms) & set(base_top))
        print(f"  beta={beta}: p95={p95(lats):.1f} ms | top10_overlap_vs_0.0={overlap}/10")

    # 2. Precision audit summary on engram
    print("\n=== 2. `eg arch` Top Findings on `engram` ===")
    for focus in ["cycles", "drspaces", "coupling", "slim"]:
        rc, out, ms = run_timed([eg, "--no-journal", "arch", "--focus", focus, "--limit", "10"])
        lines = [l for l in out.splitlines() if l.strip()]
        print(f"-- focus={focus} ({ms:.1f} ms, {len(lines)} lines) --")
        for l in lines[:12]:
            print(" ", l)

    # 3. Synthetic ~85k-symbol scale benchmark
    print("\n=== 3. Synthetic Scale Benchmark (~85k symbols) ===")
    with tempfile.TemporaryDirectory(prefix="eg-arch-scale-") as tmp:
        synth = Path(tmp) / "synth"
        subprocess.run(
            [sys.executable, "-I", str(REPO / "tests" / "scripts" / "make_synth_corpus.py"), str(synth)],
            check=True,
            capture_output=True,
        )
        subprocess.run([eg, "--no-journal", "--root", str(synth), "build"], check=True, capture_output=True)
        rss_before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        lats = []
        for _ in range(args.runs):
            t0 = time.perf_counter()
            p = subprocess.run(
                [eg, "--no-journal", "--root", str(synth), "arch"],
                check=True,
                capture_output=True,
                text=True,
            )
            lats.append((time.perf_counter() - t0) * 1000.0)
        rss_after = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        # macOS ru_maxrss is bytes; Linux is KiB
        rss_mb = (rss_after / (1024 * 1024)) if sys.platform == "darwin" else (rss_after / 1024)
        print(f"  synth eg arch: p95={p95(lats):.1f} ms, child_max_rss={rss_mb:.1f} MB (before={rss_before})")
        if p95(lats) > 250.0:
            print("FAIL: synth eg arch p95 exceeded 250 ms", file=sys.stderr)
            return 1

    print("\nALL ARCH ABLATION & SCALE CHECKS PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
