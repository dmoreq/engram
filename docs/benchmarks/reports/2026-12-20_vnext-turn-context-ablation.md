# Harvest Report: `engram` vNext Turn & Context Economics Ablation (`B1`, `B2a`, `B2b`, `B3`)

- **Date:** `2026-12-20`
- **Base Revision:** `b5d9ec4` (`feat/vnext-ablation` isolated worktree, removed after cleanup)
- **Surviving Raw Data:** [`bench/baselines/vnext-b3-r2-replay.json`](../../../bench/baselines/vnext-b3-r2-replay.json)
- **Surviving Harness:** [`bench/replay_a5_loop_guard.mjs`](../../../bench/replay_a5_loop_guard.mjs)
- **ADR:** [`docs/adr/0002-vnext-turn-context-pruning.md`](../../adr/0002-vnext-turn-context-pruning.md)

## TL;DR (Executive Summary)

We implemented and benchmarked 3 candidate vNext subsystems (`B1: eg scout`, `B2a/B2b: eg spill*`, `B3: Hook A5`) against unmodified `engram v1.6.0` (`Base A4`) under a pre-committed **Strict Pareto Gate** plus **2 independent blind peer reviewers per round**. Round 1 rejected all 3 arms; an EGM Dual-Expert Audit identified `B3` (`Hook A5`) as the sole redeemable item. After Round-2 remediation and replay (`n = 179` real sessions + `20` adversarial cases + `4` live trials), **`B3` (`Hook A5`) passed unanimously as `KEEP (opt-in A4)`**, while **`eg snapshot`, `B1`, and `B2a/B2b` and their Round-1 benchmark files were permanently pruned**.

| Arm | Mechanism | Reviewer 1 (Security / Arch) | Reviewer 2 (Stats / Minimalism) | Final Verdict | Key Decisive Evidence |
| :--- | :--- | :---: | :---: | :---: | :--- |
| **`eg snapshot`** | Pre-rejected repo/arch overview at `SessionStart` | Pre-rejected | Pre-rejected | **`REJECT`** | `arXiv:2602.11988v3` / `arXiv:2607.27250v1`: `+>20%` cost, flat Pass@1; `eg arch` takes `309.7 ms` p95 on `200k` LOC |
| **`B1` (`eg scout`)** | Composite read-only batch MCP/CLI (`<= 8` ops) | **`REJECT`** | **`REJECT`** | **`REJECT` (Pruned)** | Live trials regressed turns `+50.0%` (`4.0 -> 6.0` vs native parallel); sim `-10.05%` (`< 15%` gate); combined schema `+451.0` est. tokens |
| **`B2a` (`eg spill*` core)** | `.engram/ephemeral.db` FTS5 lossless overflow buffer | **`REJECT`** | **`REJECT`** | **`REJECT` (Pruned)** | `1 MB` cold index+query `p95 = 60.255 ms` (`> 25 ms`); FTS5 `marker_recall_query = 0.50` (`< 95%`); `4 KB` pass-through `p95 = 5.229 ms` (`> 1.0 ms`) |
| **`B2b` (host intercept)** | Automatic stdout interception on host commands | **`PRUNE`** | **`REJECT`** | **`REJECT` (Pruned)** | Zero host interception mechanism exists without wrapping shell tools; manual pipe required `6` cmds vs `1` |
| **`B3` (`Hook A5` — Round 2)** | Verify-loop guard (`same_error` + `no_progress`), hashed ledger, human-readable hint, `NAV_EG_RESET` | **`KEEP (opt-in A4)`** | **`KEEP (opt-in A4)`** | **`KEEP` (opt-in)** | Suite A `10/10` (`0%` FP); Suite B `n=179` (`1,154` verify): `6/179` (`3.35%`, all `same_error`), `0` FP (`[0.0%, 2.1%]` CI), `p95=0.0065 ms`, live `p_break=2/2` (`100%`) |

---

## 1. Benchmark Matrix (Offline Microbench, Schema & Cost Simulation)

Harvested via `python3 -I bench/cost_ablation.py target/release/eg --base <baseline_eg> --out bench/baselines/vnext-ablation-results.json` (`warmup=3`, `runs=21`, `macOS-27.3-arm64`, peak child RSS `78.61 MB`).

### 1.1 MCP `tools/list` Fixed Prefix Overhead

| Surface | `Base` Tools / Bytes / Est. Tokens | Candidate Tools / Bytes / Est. Tokens | Delta | `oneOf`/`anyOf` | Gate (`<= +350` tok) |
| :--- | ---: | ---: | ---: | :---: | :---: |
| `eg mcp` (full) | `15` / `9,650 B` / `2,539.5 tok` | `17` / `11,364 B` / `2,990.5 tok` | `+1,714 B` (`+451.0 tok`) | `0` | **FAIL (combined)** |
| `eg mcp --compact` | `10` / `5,956 B` / `1,567.4 tok` | `12` / `7,670 B` / `2,018.4 tok` | `+1,714 B` (`+451.0 tok`) | `0` | **FAIL (combined)** |

### 1.2 Arm `B1` (`eg scout`) Latency & Output

| Workload | `p50` (ms) | `p95` (ms) | `p99` (ms) | Output Bytes | Gate Check |
| :--- | ---: | ---: | ---: | ---: | :--- |
| Warm MCP 6 sequential calls (`Base`) | `5.187` | `5.487` | `5.565` | `3,272 B` | Reference |
| Warm MCP 6-op `scout` (`B1`) | `4.461` | **`4.964`** | `4.989` | `3,028 B` | **PASS (marginal, `0.036 ms` headroom)** |
| Cold CLI 6-op `scout` (`B1`) | `13.867` | `16.053` | `16.830` | — | Informational |

### 1.3 Arm `B2` (`eg spill*`) Latency, Compression & Fidelity

| Scenario | Raw Bytes | Preview Bytes | Reduction | Preview Recall | FTS5 Query Recall | Lossless UTF-8 | Cold Index+Query `p95` | Warm MCP Query `p95` |
| :--- | ---: | ---: | ---: | ---: | ---: | :---: | ---: | ---: |
| `4 KB` pass-through | `~3,600 B` | exact | `0%` | — | — | `true` | `5.229 ms` (spawn floor) | — |
| `100 KB` noisy log | `102,400 B` | `5,012 B` | **`95.11%`** | `1.00` | **`0.50`** | `true` | `18.875 ms` | `1.159 ms` |
| `1 MB` noisy log | `1,048,615 B` | `5,013 B` | **`99.52%`** | `1.00` | **`0.50`** | `true` | **`60.255 ms`** | `1.757 ms` |

- **Gate failures:** `1 MB` cold index+query `p95 = 60.255 ms` (`2.41×` over `< 25 ms` cap); `marker_recall_query = 0.50` (64-line chunk size vs `8,800 B` cap truncated the second matching chunk); `4 KB` CLI pass-through `p95 = 5.229 ms` (`5.2×` over `< 1.0 ms` cap due to subprocess spawn).
- **Security check:** `bash tests/scripts/write_path_check.sh` passed (`EXIT=0`) with zero allowlist weakening.

### 1.4 Arm `B3` (`Hook A5`) Offline Replay

| Metric | Measured Value | Gate | Result |
| :--- | ---: | :---: | :---: |
| Loop Catch Rate (`n = 4` loop cases) | **`100.0%`** (`TP=4, FN=0`) | `>= 70%` | PASS |
| False-Positive Rate (`n = 5` healthy cases) | **`0.0%`** (`FP=0, TN=5`) | `<= 2%` | PASS (underpowered) |
| In-Process Helper Latency (`p50 / p95`) | `0.0011 / 0.0023 ms` | `<= 2.0 ms` | PASS (helper only) |
| Raw Command Leak to Ledger | `false` (SHA-256 12-hex) | `false` | PASS |

### 1.5 Cache-Priced Cost Simulation (`1:0.1:5` and `1:0.25:5`)

| Scenario | Baseline Eq. Cost | Candidate Eq. Cost | Savings |
| :--- | ---: | ---: | ---: |
| 10-action nav vs sequential 6 turns (`w=0.1`) | `35,701.1` | `23,418.4` | **`-34.40%`** |
| 10-action nav vs **native parallel 2 turns** (`w=0.1`) | `26,034.1` | `23,418.4` | **`-10.05%` (FAIL `< 15%`)** |
| `50 KB` log over 10 turns (`w=0.1 / w=0.25`) | `62,150.0 / 119,864.5` | `39,721.0 / 81,499.1` | **`-36.09% / -32.01%`** |
| `200 KB` log over 10 turns (`w=0.1 / w=0.25`) | `138,950.0 / 251,232.9` | `39,721.0 / 81,499.1` | **`-71.41% / -67.56%`** |

---

## 2. Controlled Live LLM Trials (`n = 6` Sandboxed Runs + `B3` Trace)

Executed inside isolated temporary directories outside the repository (`bench/baselines/vnext-live-trials.json`).

| Pair / Task | Arm | `Pass@1` | Tool Calls | LLM Turns | Extra Notes |
| :--- | :--- | :---: | ---: | ---: | :--- |
| **Pair 1 — Task A** | `Base` | `1.0` | `11` | **`4`** | Native parallel tool calls |
| **Pair 1 — Task A** | `B1 (scout)` | `1.0` | `6` | **`7`** (`+75%`) | `batch=[4, 3, 1]` (`33.3%` `batch=1`), `2` exit-2 usage errors |
| **Pair 1 — Task B** | `Base` | `1.0` | `9` | **`4`** | Native parallel tool calls |
| **Pair 1 — Task B** | `B1 (scout)` | `1.0` | `4` | **`5`** (`+25%`) | `batch=[5, 5, 3]`, `0` usage errors |
| **Pair 2 — 111 KB Log** | `Base` | `2/2` (`1.0`) | `1` | — | `111,347 B` stdout ingested |
| **Pair 2 — 111 KB Log** | `B2 (spill)` | `2/2` (`1.0`) | `6` | — | **`31,459 B` (`-71.75%`)**, required `spill-query` |

- **Pair 1 aggregate:** `B1` halved `eg_calls` (`10.0 -> 5.0`, `-50.0%`) **but increased LLM turns `+50.0%` (`4.0 -> 6.0`)** because modern hosts already issue native parallel calls while `scout`'s custom JSON syntax triggered `--help` discovery and schema retry overhead.
- **Pair 2 takeaway:** `eg spill` genuinely reduced raw bytes ingested (`-71.75%`) with `100%` failure recall, but required manual command chaining (`6` commands vs `1`).

---

## 3. Independent Blind Dual Peer Review Findings

Two isolated blind reviewers audited `/tmp/vnext-ablation.diff`, new source files, and both JSON result files without author rationale.

- **Critical defects flagged (all resolved by clean-break pruning):**
  1. `hygiene_check.sh` failed on 3 files crossing `> 500` LOC (`src/db.rs` `560`, `src/mcp.rs` `516`, `src/service/args.rs` `516`).
  2. Stripped `// GENERATED` headers in 4 synced integration copies (`integrations/{hooks,antigravity/engram-sidebar}/shared/{ledger,steer}.ts`).
  3. Unbounded `stdin().read_to_end` (OOM risk) and lossy UTF-8 pass-through via `from_utf8_lossy` in `src/spill.rs`.
  4. `lazy_gc` self-exclusion allowed single spills `> 50 MiB` to exceed cap; `open_ephemeral_db` deleted `ephemeral.db` on any error including lock contention.
  5. `LOOP_CONTEXT_RESET` in `B3` omitted `eg:search` (despite recommending it) while printing opaque 12-hex SHA-256 hashes in the advisory text.
  6. `src/service/journal_args.rs` logged raw `spill-query` `terms` into the usage journal (inconsistent with privacy hashing).

---

## 4. Clean-Break Pruning Outcome & Lessons

- **Kept after Round 2:** `B3` (`Hook A5` Verify-Loop Guard) behind opt-in `ENGRAM_STEER_ARM=A5` (`DEFAULT_STEER_ARM = 'A4'`), adding `0` Rust LOC and `0` MCP schema tokens. Synced via `scripts/sync-sidebar-view.sh`.
- **Removed permanently (`0` dead code or failed artifacts left):** `src/service/scout.rs`, `src/spill.rs`, `schema/ephemeral.sql`, `tests/mcp/scout.rs`, `tests/cli/spill.rs`, `bench/cost_ablation.py`, `bench/baselines/vnext-ablation-results.json`, `bench/baselines/vnext-live-trials.json`, plus `eg snapshot` overview and temporary `.worktrees/vnext-ablation`.
- **Retained evidence:** `bench/replay_a5_loop_guard.mjs`, `bench/baselines/vnext-b3-r2-replay.json`, this report (retaining Round-1 tables as historical record), and ADR `0002`.
- **Core engineering takeaways:**
  1. **Native parallel tool calling already solves `eg_scout`'s problem** on modern coding hosts; adding a polymorphic batch wrapper costs permanent prefix tokens (`+451 tok`) and increases LLM turns via schema friction.
  2. **Lossless spill buffers only pay off with host-level output interception** (so agents don't spend extra turns piping) and flat-file lazy scanning instead of eager SQLite FTS5.
  3. **Hook `A5` Verify-Loop Guard (`B3`)** passed Round 2 with `0` Rust LOC, `0` MCP schema tokens, `100%` Suite A catch (`10/10`, `0%` FP), `0` potential FP across `n = 179` real sessions (`[0.0%, 2.1%]` Wilson 95% CI), and `2/2` live `p_break`. Keep opt-in until `n >= 188` sessions tighten the FP CI upper bound to `<= 2.0%`.

## 5. Threats to Validity

- Live trials used `n = 2` tasks for Pair 1 and `n = 1` pair for Pair 2; directional failures (turn regression `+50%` on `B1`) are strong, while zero-FP estimates on `B3` (`n = 9`) carry wide confidence intervals.
- Offline latency for `B2` includes subprocess spawn overhead on macOS (`~4.6 ms` floor); in-process warm MCP query latency was `1.16–1.76 ms`.
