#!/usr/bin/env python3
"""Shared utilities for the frozen engram evaluation harness."""

from __future__ import annotations

import math
import os
import re
import shutil
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any

HARNESS_ROOT = Path(__file__).resolve().parent.parent
CORPORA_DIR = HARNESS_ROOT / "corpora"
BIN_DIR = HARNESS_ROOT / "bin"
RESULTS_DIR = HARNESS_ROOT / "results"
TMP_WORK_DIR = HARNESS_ROOT / "tmp_work"
TMP_GLOBAL_DIR = HARNESS_ROOT / "tmp_global"

DEFAULT_ARMS = ("baseline", "opt-a", "opt-b", "opt-c", "opt-d3")

REUSE_CANDIDATE_RE = re.compile(
    r"^symbol\s+'([^']+)'\s+.*?'([^']+)'.*?\[confidence=([a-z]+)\](?:\s+detector=([^\s;]+))?"
)
REUSE_YAGNI_RE = re.compile(
    r"^symbol\s+'([^']+)'\s+is a newly added\s+.*?\(in\s+[^)]+:\d+\)\s+\[confidence=([a-z]+)\](?:\s+detector=(YAGNI-ORPHAN|YAGNI-SINGLE-IMPL))?"
)
SEARCH_LINE_RE = re.compile(r"^(\S+:\d+)\s+\S+\s+(\S+)")
RSS_MAC_RE = re.compile(r"^\s*(\d+)\s+maximum resident set size", re.MULTILINE)


@dataclass
class EgRunResult:
    returncode: int
    stdout: str
    stderr: str
    wall_ms: float
    peak_rss_mb: float | None = None


def arm_binary(arm: str) -> Path:
    return BIN_DIR / f"eg-{arm}"


def isolated_env(arm: str, extra: dict[str, str] | None = None) -> dict[str, str]:
    global_dir = TMP_GLOBAL_DIR / arm
    global_dir.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env["ENGRAM_GLOBAL_DIR"] = str(global_dir)
    if extra:
        env.update(extra)
    return env


def run_eg(
    binary: Path,
    args: list[str],
    *,
    cwd: Path | None = None,
    env: dict[str, str],
    measure_rss: bool = False,
    timeout: int = 120,
) -> EgRunResult:
    cmd = [str(binary), *args]
    if measure_rss and Path("/usr/bin/time").exists():
        cmd = ["/usr/bin/time", "-l", *cmd]
    t0 = time.perf_counter()
    proc = subprocess.run(
        cmd,
        cwd=str(cwd) if cwd else None,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    wall_ms = (time.perf_counter() - t0) * 1000.0
    rss_mb = None
    stderr = proc.stderr
    if measure_rss:
        m = RSS_MAC_RE.search(stderr)
        if m:
            rss_mb = round(int(m.group(1)) / (1024.0 * 1024.0), 3)
    return EgRunResult(
        returncode=proc.returncode,
        stdout=proc.stdout,
        stderr=stderr,
        wall_ms=round(wall_ms, 3),
        peak_rss_mb=rss_mb,
    )


def parse_reuse_candidates(stdout: str) -> list[dict[str, str]]:
    candidates: list[dict[str, str]] = []
    for raw_line in stdout.splitlines():
        line = raw_line.strip()
        ym = REUSE_YAGNI_RE.match(line)
        if ym:
            detector = ym.group(3) or (
                "YAGNI-SINGLE-IMPL" if "trait/interface" in line else "YAGNI-ORPHAN"
            )
            candidates.append(
                {
                    "target": ym.group(1),
                    "canonical": ym.group(1),
                    "confidence": ym.group(2),
                    "detector": detector,
                    "raw": line,
                }
            )
            continue
        m = REUSE_CANDIDATE_RE.match(line)
        if m:
            candidates.append(
                {
                    "target": m.group(1),
                    "canonical": m.group(2),
                    "confidence": m.group(3),
                    "detector": m.group(4) or "",
                    "raw": line,
                }
            )
    return candidates


def parse_search_symbols(stdout: str) -> list[str]:
    symbols: list[str] = []
    for line in stdout.splitlines():
        m = SEARCH_LINE_RE.match(line.strip())
        if m:
            symbols.append(m.group(2))
    return symbols


def prepare_work_repo(arm: str, repo_name: str) -> Path:
    src = CORPORA_DIR / repo_name
    dst = TMP_WORK_DIR / arm / repo_name
    if dst.exists():
        shutil.rmtree(dst)
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(src, dst, symlinks=True)
    # Remove any pre-existing .engram so each arm builds fresh
    engram_dir = dst / ".engram"
    if engram_dir.exists():
        shutil.rmtree(engram_dir)
    return dst


def compute_binary_metrics(tp: int, fp: int, fn: int, tn: int) -> dict[str, Any]:
    total = tp + fp + fn + tn
    precision = tp / (tp + fp) if (tp + fp) > 0 else 0.0
    recall = tp / (tp + fn) if (tp + fn) > 0 else 0.0
    f1 = (2 * precision * recall / (precision + recall)) if (precision + recall) > 0 else 0.0
    accuracy = (tp + tn) / total if total > 0 else 0.0
    return {
        "tp": tp,
        "fp": fp,
        "fn": fn,
        "tn": tn,
        "total": total,
        "precision": round(precision, 4),
        "recall": round(recall, 4),
        "f1": round(f1, 4),
        "accuracy": round(accuracy, 4),
    }


def percentile(values: list[float], p: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    idx = (len(ordered) - 1) * (p / 100.0)
    lo = math.floor(idx)
    hi = math.ceil(idx)
    if lo == hi:
        return round(ordered[lo], 3)
    frac = idx - lo
    return round(ordered[lo] * (1.0 - frac) + ordered[hi] * frac, 3)
