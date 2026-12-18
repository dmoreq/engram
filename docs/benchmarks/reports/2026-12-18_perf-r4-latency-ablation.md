# Era 11: Core Engine Caching & Pure-Rust Fast-Path Latency Ablation (`db6c4a2` vs `baded7a`)

- **Date:** `2026-12-18`
- **Comparison:** `db6c4a2` (pre-wave1) vs `baded7a` (R4 optimization suite, 15 performance/fix commits)
- **Platform:** `Darwin arm64`, `8` CPUs, default `--locked` release profile
- **Protocol:** Isolated repository copies (including `.git/` with 1 dirty source edit for `--diff`), `warmup = 3`, `N = 21` (`build --force`: `warmup = 1`, `N = 5`)
- **Baseline Artifact:** [`bench/baselines/perf-r4-latency.json`](../../../bench/baselines/perf-r4-latency.json)

---

## Executive Summary

1. **Warm In-Process MCP (`eg mcp`) Latency Drops Up to `13.83x`:** Keeping `CsrGraph`, `ReuseCorpus`, `FileExtraction`, `JudgeSession`, and dual `memory.db` handles cached in-process and replacing git subprocesses with pure-Rust DIRC/HEAD reads slashes interactive agent latency: `impact (diff)` drops `21.43 -> 1.55 ms` (**`13.83x`**, `-92.8%`), `context --hops 2` drops `7.96 -> 0.94 ms` (**`8.47x`**, `-88.2%`), `arch` drops `11.16 -> 2.34 ms` (**`4.77x`**, `-79.0%`), and `symbols --ranked` drops `10.12 -> 3.01 ms` (**`3.36x`**, `-70.3%`).
2. **Cold CLI Search & Build Speedups:** `search` improves **`2.21x`** (`16.02 -> 7.25 ms`), `mem query` **`2.00x`** (`18.55 -> 9.28 ms`), `arch` **`1.45x`** (`26.21 -> 18.06 ms`), and `build --force` **`1.22x`** (`519.54 -> 426.17 ms`).
3. **Honest Cold-CLI Trade-Off:** `impact --diff` (`39.87 -> 70.31 ms`, `+76.3%`) and `reuse` (`85.25 -> 103.92 ms`, `+21.9%`) pay upfront pure-Rust DIRC index/diff hydration per cold process spawn, which amortizes into `13.83x` and `1.34x` wins inside persistent `eg mcp` sessions.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../assets/2026-12-18_perf-r4-latency/latency-comparison-dark.svg" />
    <img src="../assets/2026-12-18_perf-r4-latency/latency-comparison-light.svg" width="100%" alt="Warm in-process MCP p50 latency comparison: db6c4a2 vs baded7a" />
  </picture>
</p>

---

## Warm In-Process MCP Results (`N = 21`, `warmup = 3`)

| MCP Tool | `db6c4a2` `p50` (`ms`) | `baded7a` `p50` (`ms`) | `baded7a` `p95` (`ms`) | Speedup (`p50`) | Delta |
|---|---:|---:|---:|---:|---:|
| `impact` (`diff: true`) | `21.43` | **`1.55`** | `1.78` | **`13.83x`** | `-92.8%` |
| `context` (`hops: 2`) | `7.96` | **`0.94`** | `1.11` | **`8.47x`** | `-88.2%` |
| `arch` | `11.16` | **`2.34`** | `2.57` | **`4.77x`** | `-79.0%` |
| `symbols` (`ranked: true`) | `10.12` | **`3.01`** | `3.25` | **`3.36x`** | `-70.3%` |
| `mem_query` | `2.55` | **`1.31`** | `1.52` | **`1.95x`** | `-48.6%` |
| `reuse` | `63.88` | **`47.68`** | `50.14` | **`1.34x`** | `-25.4%` |
| `search` | `1.02` | `1.03` | `1.18` | `0.99x` | `+1.0%` |

---

## Cold CLI Results (`--no-journal`, `N = 21`, `build --force` `N = 5`)

| CLI Command | `db6c4a2` `p50` (`ms`) | `baded7a` `p50` (`ms`) | `baded7a` `p95` (`ms`) | Speedup (`p50`) | Delta |
|---|---:|---:|---:|---:|---:|
| `eg search resolve_call` | `16.02` | **`7.25`** | `7.90` | **`2.21x`** | `-54.7%` |
| `eg mem query resolver` | `18.55` | **`9.28`** | `10.13` | **`2.00x`** | `-50.0%` |
| `eg arch` | `26.21` | **`18.06`** | `18.83` | **`1.45x`** | `-31.1%` |
| `eg symbols . --ranked --seed resolver` | `27.87` | **`20.47`** | `24.67` | **`1.36x`** | `-26.6%` |
| `eg context run_build --hops 2` | `23.77` | **`17.47`** | `21.89` | **`1.36x`** | `-26.5%` |
| `eg build` (no-op) | `34.73` | **`27.87`** | `29.92` | **`1.25x`** | `-19.8%` |
| `eg build --force` | `519.54` | **`426.17`** | `474.15` | **`1.22x`** | `-18.0%` |
| `eg reuse` | `85.25` | `103.92` | `122.06` | `0.82x` | `+21.9%` |
| `eg impact --diff` | `39.87` | `70.31` | `73.83` | `0.57x` | `+76.3%` |

---

## Threats to Validity & Reproduction

- **Single-Host Workstation Timing:** Measured on Apple Silicon (`Darwin arm64`, `8` CPUs) with warm OS page cache; absolute milliseconds vary by hardware, though relative speedups reflect algorithmic and caching changes.
- **Dirty State Scope:** Only one modified file (`src/cli.rs`) was dirty in the `--diff` sandbox; larger working-tree diffs scale with modified file count.
- **Reproduction:**
  ```sh
  python3 -I bench/perf_r4_latency.py --before-bin <path-to-db6c4a2-eg> --after-bin target/release/eg
  ```
