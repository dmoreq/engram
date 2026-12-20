# ADR: Prune Rejected vNext Arms (`eg snapshot`, `B1`, `B2`) & Keep `B3` (`Hook A5` Opt-In)

**Date:** `2026-12-20` | **Status:** `Accepted & Pruned` | **Base Revision:** `b5d9ec4`

## TL;DR (Decision)

Under pre-committed **Strict Pareto Gating**, an **EGM Dual-Expert Audit**, and **2 independent blind peer reviews per round**, we **permanently rejected and pruned `eg snapshot`, `B1` (`eg scout`), and `B2a/B2b` (`eg spill*`)**, and **kept `B3` (`Hook A5` Verify-Loop Guard) as opt-in (`ENGRAM_STEER_ARM=A5`, `DEFAULT_STEER_ARM = 'A4'`)** after Round-2 remediation. Full metrics and reviewer findings live in [`docs/benchmarks/reports/2026-12-20_vnext-turn-context-ablation.md`](../benchmarks/reports/2026-12-20_vnext-turn-context-ablation.md).

## 1. Per-Arm Decision Summary

| Arm | Verdict | Primary Reason |
| :--- | :---: | :--- |
| `eg snapshot` (overview) | Pre-rejected | `arXiv:2602.11988v3` / `arXiv:2607.27250v1` show repo overviews increase cost `>20%` without Pass@1 gain; `eg arch` takes `309.7 ms` p95 on `200k` LOC. |
| `B1` (`eg scout`) | **REJECT** | Regressed live LLM turns `+50.0%` (`4.0 -> 6.0` vs native parallel calls), analytical delta `-10.05%` (`< 15%` gate), combined schema delta `+451.0` est. tokens. |
| `B2a` / `B2b` (`eg spill*`) | **REJECT** | `1 MB` cold index+query `p95 = 60.255 ms` (`> 25 ms`), FTS5 `marker_recall_query = 0.50` (`< 95%`), `4 KB` CLI pass-through `p95 = 5.229 ms` (`> 1.0 ms`), no host-side interception mechanism. |
| `B3` (`Hook A5` — Round 2) | **KEEP (opt-in `A4`)** | Both blind reviewers unanimously approved opt-in (`ENGRAM_STEER_ARM=A5`, `DEFAULT_STEER_ARM = 'A4'`). `0` Rust LOC, `0` MCP schema tokens; Suite A `10/10` (`0%` FP); Suite B `n=179` (`1,154` verify): `6/179` (`3.35%`, all `same_error`), `0` FP (`[0.0%, 2.1%]` CI), `p95=0.0065 ms`; live `p_break=2/2` (`100%`), `Pass@1=100%` (`turns 12.5 vs 12.0`). |

## 2. Clean-Break Execution

- Deleted rejected runtime files: `src/service/scout.rs`, `src/spill.rs`, `schema/ephemeral.sql`, `tests/mcp/scout.rs`, `tests/cli/spill.rs`.
- Deleted failed Round-1 benchmark artifacts: `bench/cost_ablation.py`, `bench/baselines/vnext-ablation-results.json`, `bench/baselines/vnext-live-trials.json`, and reverted the `bench/README.md` reference.
- Kept surviving Round-2 `B3` (`Hook A5`) evidence: `bench/replay_a5_loop_guard.mjs`, `bench/baselines/vnext-b3-r2-replay.json`.

## 3. Conditions to Re-Open / Promote

- **Do not re-open `B1` (`eg scout`)** unless evaluating on a host that forbids native parallel tool calling.
- **Re-open `B2` (`eg spill`)** only if a target host supports transparent `PostToolUse` stdout mutation, using flat-file lazy scanning instead of eager SQLite FTS5.
- **Promote `B3` (`Hook A5`) from opt-in to default** only after expanding real-transcript replay to `n >= 188` sessions (Wilson 95% FP upper bound `<= 2.0%`), verifying end-to-end `handleHook` latency, and running a larger live A/B (`n >= 10`/arm).
