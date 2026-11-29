#!/usr/bin/env python3
"""Reproducible incremental-build benchmark for `eg build`.

Usage:
    cargo build --release --locked
    python3 -I bench/build_bench.py --bin target/release/eg \
        --corpus engram --corpus synthetic-500 --corpus synthetic-5000 \
        --runs 15 --warmup 3

Each corpus is copied into a private temporary directory before any mutation,
so the live checkout is never touched. Three edit workloads run per corpus:

    body       one-file body edit in a leaf module (comment line appended)
    hub_body   body-only edit inside a high fan-in module (CUJ1 shape)
    hub_iface  interface edit in a high fan-in module (new/typed signature)

Every sample records two independent clocks: the wall time of the `eg build`
process (spawn included) and the phase timings the build itself reports. Phase
milliseconds come from the `build` object of the `usage.log` line when the
binary writes one, else from the stdout stats bracket. Both are reported, so a
regression in either clock is visible instead of averaged away.

Synthetic corpora are generated from a fixed seed (`42`) with exactly 500 or
5,000 files and 25 Python/TypeScript hub modules; leaves in those two languages
import their hub, so a hub edit has real inbound fan-in. Rust files are
self-contained because cross-file Rust resolution needs a crate root the
generator does not fabricate.

The Post-B1 gate reads this report: body-edit p50 against 50 ms (500 files) and
250 ms (5,000 files), plus the db share of wall time. `--save-baseline` and
`--baseline` compare a run against a recorded pre-change binary.
"""

from __future__ import annotations

import argparse
import json
import math
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import NamedTuple

REPO_ROOT = Path(__file__).resolve().parents[1]
HUB_COUNT = 25
PY_HUBS = 13
TS_HUBS = HUB_COUNT - PY_HUBS
SEED = 42
STATS_RE = re.compile(
    r"wall=([\d.]+)s \(walk=([\d.]+)s parse=([\d.]+)s extract=([\d.]+)s db=([\d.]+)s\)"
)
WORKLOADS = ("body", "hub_body", "hub_iface")

# Post-B1 profiling gate (spec: incremental-build-speedup §B2 trigger).
BODY_P50_MS = {"synthetic-500": 50.0, "synthetic-5000": 250.0}
DB_SHARE_MAX = 0.30


def pct(values: list[float], percentile: float) -> float:
    """Nearest-rank percentile (no interpolation, no extrapolation)."""
    if not values:
        return 0.0
    ordered = sorted(values)
    rank = math.ceil(percentile / 100.0 * len(ordered)) - 1
    return ordered[max(0, min(len(ordered) - 1, rank))]


def median(values: list[float]) -> float:
    return pct(values, 50.0)


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def append(path: Path, text: str) -> None:
    with path.open("a", encoding="utf-8") as handle:
        handle.write(text)


# ---------------------------------------------------------------------------
# Synthetic corpora
# ---------------------------------------------------------------------------

HUB_PY = """class HubTag{variant}:
    pass


def hub_{n:02d}(value: int) -> int:
    if value <= 0:
        return value
    return value - 1
"""

LEAF_PY = """from py.hub_{a:02d} import hub_{a:02d}
from py.hub_{b:02d} import hub_{b:02d}
from py.hub_{c:02d} import hub_{c:02d}


def leaf_{idx}(value: int) -> int:
    return hub_{a:02d}(value) + hub_{b:02d}(value) + hub_{c:02d}(value)
"""

HUB_TS = """export class HubTag{variant} {{}}

export function hub_{n:02d}(value: number): number {{
  return value - 1;
}}
"""

LEAF_TS = """import {{ hub_{a:02d} }} from "./hub_{a:02d}";
import {{ hub_{b:02d} }} from "./hub_{b:02d}";
import {{ hub_{c:02d} }} from "./hub_{c:02d}";

export function leaf_{idx}(value: number): number {{
  return hub_{a:02d}(value) + hub_{b:02d}(value) + hub_{c:02d}(value);
}}
"""

LEAF_RS = """pub fn helper_{idx}(value: i64) -> i64 {{
    value - 1
}}

pub fn leaf_{idx}(value: i64) -> i64 {{
    helper_{idx}(value) + 1
}}
"""


def py_hub_files() -> list[str]:
    return [f"py/hub_{i:02d}.py" for i in range(PY_HUBS)]


def ts_hub_files() -> list[str]:
    return [f"ts/hub_{i:02d}.ts" for i in range(TS_HUBS)]


def hub_source(rel: str, variant: int) -> str:
    """Hub module text; `variant` flips an exported class (interface edit).

    The edit must change a field `ResolvedInterface` carries: a primitive
    return annotation resolves to no class and would be a body-only no-op.
    """
    name = Path(rel).stem
    number = int(name.rsplit("_", 1)[1])
    tag = variant % 2
    if rel.endswith(".py"):
        return HUB_PY.format(n=number, variant=tag)
    return HUB_TS.format(n=number, variant=tag)


def generate_synthetic(root: Path, total_files: int) -> None:
    """Exactly `total_files` files: 25 hubs plus deterministic leaves."""
    rng = random.Random(SEED)
    py_hubs, ts_hubs = py_hub_files(), ts_hub_files()
    for rel in py_hubs + ts_hubs:
        write(root / rel, hub_source(rel, 0))
    leaves = total_files - HUB_COUNT
    for idx in range(leaves):
        language = ("py", "ts", "rs")[idx % 3]
        # Three hubs per leaf: at 500 files every hub still has >= 25 inbound
        # callers, which is what makes a hub edit expensive to propagate.
        if language == "py":
            start = rng.randrange(PY_HUBS)
            picks = [(start + step) % PY_HUBS for step in range(3)]
            write(root / f"py/leaf_{idx:05d}.py", LEAF_PY.format(a=picks[0], b=picks[1], c=picks[2], idx=idx))
        elif language == "ts":
            start = rng.randrange(TS_HUBS)
            picks = [(start + step) % TS_HUBS for step in range(3)]
            write(root / f"ts/leaf_{idx:05d}.ts", LEAF_TS.format(a=picks[0], b=picks[1], c=picks[2], idx=idx))
        else:
            write(root / f"rs/leaf_{idx:05d}.rs", LEAF_RS.format(idx=idx))


def copy_engram(root: Path) -> None:
    """Copy the tracked files of this checkout, never `.git` or `target/`."""
    listed = subprocess.run(
        ["git", "-C", str(REPO_ROOT), "ls-files", "-z"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if listed.returncode == 0:
        names = listed.stdout.split("\0")
    else:  # No git: walk the checkout, skipping derived directories.
        names = [
            str(path.relative_to(REPO_ROOT))
            for path in REPO_ROOT.rglob("*")
            if path.is_file()
            and not path.parts[len(REPO_ROOT.parts)] in {".git", "target", ".engram"}
        ]
    for name in names:
        if not name:
            continue
        source = REPO_ROOT / name
        if not source.is_file():
            continue
        target = root / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)


# ---------------------------------------------------------------------------
# Mutations
# ---------------------------------------------------------------------------


class Mutator:
    """Deterministic per-run edit for one workload."""

    def __init__(self, root: Path, corpus: str, workload: str) -> None:
        self.root = root
        self.workload = workload
        self.counter = 0
        if corpus == "engram":
            self.body_files = ["src/hash.rs", "src/time.rs"]
            self.hub_files = ["src/error.rs", "src/db.rs"]
        else:
            self.body_files = sorted(
                str(p.relative_to(root))
                for p in root.rglob("*")
                if p.is_file() and "leaf_" in p.name
            )
            self.hub_files = py_hub_files() + ts_hub_files()

    def mutate(self) -> None:
        self.counter += 1
        n = self.counter
        if self.workload == "body":
            rel = self.body_files[n % len(self.body_files)]
            append(self.root / rel, self._comment(rel, n))
        elif self.workload == "hub_body":
            rel = self.hub_files[n % len(self.hub_files)]
            append(self.root / rel, self._comment(rel, n))
        else:
            rel = self.hub_files[n % len(self.hub_files)]
            if self.root.joinpath(rel).suffix == ".rs":
                append(self.root / rel, f"\npub fn bench_probe_{n}() -> u32 {{\n    {n}\n}}\n")
            else:
                write(self.root / rel, hub_source(rel, n))

    @staticmethod
    def _comment(rel: str, n: int) -> str:
        marker = "#" if rel.endswith(".py") else "//"
        return f"\n{marker} bench note {n}\n"


# ---------------------------------------------------------------------------
# Measurement
# ---------------------------------------------------------------------------


def parse_build_stdout(stdout: str) -> dict[str, float]:
    match = STATS_RE.search(stdout)
    if not match:
        return {}
    wall, walk, parse, extract, db = (float(value) for value in match.groups())
    return {
        "internal_wall_ms": wall * 1000.0,
        "walk_ms": walk * 1000.0,
        "parse_ms": parse * 1000.0,
        "extract_ms": extract * 1000.0,
        "db_ms": db * 1000.0,
    }


def read_journal_build(log: Path, offset: int) -> tuple[dict[str, float], int]:
    """Build-entry timings appended since `offset`, plus the new offset."""
    if not log.exists():
        return {}, offset
    with log.open("rb") as handle:
        handle.seek(offset)
        chunk = handle.read()
        new_offset = offset + len(chunk)
    timings: dict[str, float] = {}
    for raw in chunk.decode("utf-8", "replace").splitlines():
        try:
            entry = json.loads(raw)
        except json.JSONDecodeError:
            continue
        if entry.get("tool") != "build":
            continue
        build = entry.get("build")
        if isinstance(build, dict):
            for key in ("walk_ms", "parse_ms", "resolve_ms", "db_ms"):
                if isinstance(build.get(key), (int, float)):
                    timings[key] = float(build[key])
            if isinstance(build.get("mode"), str):
                timings["mode_" + build["mode"]] = 1.0
        if isinstance(entry.get("latency_us"), (int, float)):
            timings["journal_wall_ms"] = float(entry["latency_us"]) / 1000.0
    return timings, new_offset


def run_build(binary: Path, root: Path) -> dict[str, float]:
    log = root / ".engram/usage.log"
    offset = log.stat().st_size if log.exists() else 0
    started = time.perf_counter()
    completed = subprocess.run(
        [str(binary), "--root", str(root), "build"],
        capture_output=True,
        text=True,
        check=False,
    )
    wall_ms = (time.perf_counter() - started) * 1000.0
    if completed.returncode != 0:
        raise SystemExit(
            f"build failed ({completed.returncode}) for {root}:\n"
            f"{completed.stdout}\n{completed.stderr}"
        )
    sample = {"wall_ms": wall_ms}
    sample.update(parse_build_stdout(completed.stdout))
    journal, _ = read_journal_build(log, offset)
    for key in ("walk_ms", "parse_ms", "resolve_ms", "db_ms", "journal_wall_ms"):
        if key in journal:  # Prefer the in-process clock over the bracket text.
            sample[key] = journal[key]
    return sample


class RunPlan(NamedTuple):
    corpus: str
    workload: str
    runs: int
    warmup: int


def measure(binary: Path, root: Path, plan: RunPlan) -> list[dict[str, float]]:
    mutator = Mutator(root, plan.corpus, plan.workload)
    samples: list[dict[str, float]] = []
    for index in range(plan.warmup + plan.runs):
        mutator.mutate()
        sample = run_build(binary, root)
        if index >= plan.warmup:
            samples.append(sample)
    return samples


def summarize(samples: list[dict[str, float]]) -> dict:
    walls = [s["wall_ms"] for s in samples]
    dbs = [s.get("db_ms", 0.0) for s in samples]
    phases = {
        key: median([s[key] for s in samples if key in s])
        for key in ("walk_ms", "parse_ms", "resolve_ms", "db_ms", "extract_ms")
        if any(key in s for s in samples)
    }
    summary = {
        "n": len(samples),
        "wall_p50_ms": pct(walls, 50.0),
        "wall_p95_ms": pct(walls, 95.0),
        "phases_p50_ms": phases,
        "db_share_of_wall_p50": (median(dbs) / median(walls)) if median(walls) > 0 else 0.0,
    }
    if any("mode_delta" in s for s in samples):
        summary["delta_builds"] = sum(1 for s in samples if "mode_delta" in s)
    return summary


# ---------------------------------------------------------------------------
# Reporting
# ---------------------------------------------------------------------------


def print_report(results: dict, baseline: dict | None) -> None:
    print("\n== eg build benchmark ==")
    header = f"{'corpus':<16} {'workload':<10} {'n':>3} {'p50 ms':>8} {'p95 ms':>8} {'db ms':>7} {'db %':>6}"
    print(header)
    print("-" * len(header))
    for corpus, workloads in results.items():
        for workload, summary in workloads.items():
            print(
                f"{corpus:<16} {workload:<10} {summary['n']:>3} "
                f"{summary['wall_p50_ms']:>8.1f} {summary['wall_p95_ms']:>8.1f} "
                f"{summary.get('phases_p50_ms', {}).get('db_ms', 0.0):>7.1f} "
                f"{summary['db_share_of_wall_p50'] * 100:>5.1f}%"
            )
    if baseline:
        print("\n-- hub body-edit p95 vs baseline --")
        for corpus, workloads in results.items():
            base = baseline.get(corpus, {}).get("hub_body")
            if not base:
                continue
            current = workloads["hub_body"]["wall_p95_ms"]
            delta = (current - base["wall_p95_ms"]) / base["wall_p95_ms"] * 100.0
            verdict = "PASS" if delta <= -50.0 else "UNMET"
            print(
                f"{corpus:<16} baseline {base['wall_p95_ms']:>7.1f} ms  "
                f"now {current:>7.1f} ms  delta {delta:>+6.1f}%  G2 {verdict}"
            )


def print_gate(results: dict) -> None:
    """Post-B1 decision: any breached bound sends the work on to Phase B2."""
    triggers: list[str] = []
    for corpus, bound in BODY_P50_MS.items():
        summary = results.get(corpus, {}).get("body")
        if not summary:
            continue
        if summary["wall_p50_ms"] > bound:
            triggers.append(f"{corpus} body p50 {summary['wall_p50_ms']:.1f} ms > {bound:.0f} ms")
        share = summary["db_share_of_wall_p50"]
        if share > DB_SHARE_MAX:
            triggers.append(f"{corpus} db share {share * 100:.1f}% > {DB_SHARE_MAX * 100:.0f}%")
    print("\n-- Post-B1 profiling gate --")
    if triggers:
        for line in triggers:
            print(f"TRIGGER  {line}")
        print("DECISION: proceed to Phase B2")
    else:
        print("all bounds met (p50 and db share)")
        print("DECISION: stop after Phase B1")


def run_case(binary: Path, scratch: Path, corpus: str, workload: str, args: argparse.Namespace) -> dict:
    """Materialize, measure, and (unless `--keep`) drop one corpus tree."""
    root = scratch / f"{corpus}-{workload}"
    root.mkdir(parents=True)
    if corpus == "engram":
        copy_engram(root)
    else:
        generate_synthetic(root, int(corpus.rsplit("-", 1)[1]))
    print(f"[bench] {corpus}/{workload}: {args.warmup} warmup + {args.runs} runs", flush=True)
    samples = measure(binary, root, RunPlan(corpus, workload, args.runs, args.warmup))
    if not args.keep:
        shutil.rmtree(root, ignore_errors=True)
    return summarize(samples)


def run_matrix(binary: Path, corpora: list[str], workloads: list[str], args: argparse.Namespace) -> dict[str, dict]:
    results: dict[str, dict] = {}
    scratch = Path(tempfile.mkdtemp(prefix="eg-build-bench-"))
    try:
        for corpus in corpora:
            results[corpus] = {}
            for workload in workloads:
                results[corpus][workload] = run_case(binary, scratch, corpus, workload, args)
    finally:
        if args.keep:
            print(f"[bench] corpora kept under {scratch}")
        else:
            shutil.rmtree(scratch, ignore_errors=True)
    return results


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", default="target/release/eg", help="eg binary to benchmark")
    parser.add_argument(
        "--corpus",
        action="append",
        choices=["engram", "synthetic-500", "synthetic-5000"],
        help="corpus to run (repeatable; default: all)",
    )
    parser.add_argument("--runs", type=int, default=15, help="measured builds per workload")
    parser.add_argument("--warmup", type=int, default=3, help="unmeasured builds per workload")
    parser.add_argument(
        "--workloads",
        default=",".join(WORKLOADS),
        help=f"comma-separated subset of {','.join(WORKLOADS)}",
    )
    parser.add_argument("--json", help="write the raw results to this path")
    parser.add_argument("--baseline", help="compare hub_body p95 against this saved baseline")
    parser.add_argument("--save-baseline", help="write this run's summaries as a baseline")
    parser.add_argument("--keep", action="store_true", help="keep the temporary corpora")
    args = parser.parse_args()

    binary = Path(args.bin)
    if not binary.is_absolute():
        binary = (Path.cwd() / binary).resolve()
    if not binary.is_file():
        print(f"eg binary not found: {binary} (run cargo build --release --locked)", file=sys.stderr)
        return 2
    workloads = [w.strip() for w in args.workloads.split(",") if w.strip()]
    corpora = args.corpus or ["engram", "synthetic-500", "synthetic-5000"]

    results: dict[str, dict] = run_matrix(binary, corpora, workloads, args)

    baseline = json.loads(Path(args.baseline).read_text(encoding="utf-8")) if args.baseline else None
    print_report(results, baseline)
    print_gate(results)
    if args.json:
        Path(args.json).write_text(json.dumps(results, indent=2), encoding="utf-8")
    if args.save_baseline:
        Path(args.save_baseline).write_text(json.dumps(results, indent=2), encoding="utf-8")
        print(f"\nbaseline written to {args.save_baseline}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
