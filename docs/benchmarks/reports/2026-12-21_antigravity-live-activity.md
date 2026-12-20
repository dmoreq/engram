# Era 11 Follow-Up: Antigravity Live Production Activity (Arm `A4`)

- **Date:** `2026-12-21`
- **Observation Window:** `2026-12-18 17:01` to `2026-12-21 06:21` (`~61` hours post-`A4` activation)
- **Host & Surface:** Antigravity (`2,986` MCP calls / `97.9%`; `63` CLI calls / `2.1%`)
- **Engine:** `engram v1.6.0` (`3,034` calls) and `v1.5.0` (`15` calls), `SCHEMA_VERSION = 23`
- **Scope:** `115` live sessions, `3,049` `eg` calls across `9` repositories (`engram` + `8` anonymized private repositories)
- **Related Report:** [`2026-12-18_antigravity-steering-ablation.md`](2026-12-18_antigravity-steering-ablation.md)
- **Provenance:** Aggregated production telemetry from private developer sessions; raw logs and private repositories are withheld for privacy and cannot be independently replayed externally.

---

## TL;DR (Executive Summary)

Over `115` production Antigravity sessions (`3,049` `eg` calls), default lifecycle steering Arm `A4` sustained **`85.0%`** code/symbol navigation adoption (per-session median **`92.5%`**) and **`97.1%`** post-edit `reuse` and `impact` completion. All `>= 75%` compliance targets held in daily production use.

Runtime latency stayed low (`p50 = 23.6 ms`, `p95 = 202.6 ms`, `0.75%` slow calls `> 500 ms`) with a **`99.97%`** engine clean rate (`exit in {0, 1, 2}`), **`99.4%`** `mem_query` hit rate, and **`15,354,370`** estimated net tokens saved (`~5,036` tokens/call).

---

## 1. Compliance & Workflow KPIs (Target `>= 75%`)

| Metric | Measured Result | Notes | Status |
|---|---|---|---|
| **Code / Symbol Navigation Adoption** (`eg_nav / (eg_nav + native_code)`) | **`85.0%`** (`941 / 1,107`) | Per-session median `92.5%`; `66 / 89` (`74.2%`) discovery sessions `>= 75%` | PASS (`+10.0 pp`) |
| **Raw Discovery Adoption** (includes non-code file/text lookups) | **`75.5%`** (`941 / 1,246`) | Denominator includes non-code searches | PASS (`+0.5 pp`) |
| **Post-Edit `reuse` Completion** | **`97.1%`** (`33 / 34` edit sessions) | Verified across sessions with code edits | PASS (`+22.1 pp`) |
| **Post-Edit `impact` Completion** | **`97.1%`** (`33 / 34` edit sessions) | Verified across sessions with code edits | PASS (`+22.1 pp`) |
| **Memory Lookup Before First Edit** | **`85.3%`** (`29 / 34` edit sessions) | Pre-edit project/global recall coverage | PASS |

---

## 2. Arm `A4` Steering Mechanics in Production

| Steering Signal | Count | Behavior Observed |
|---|---:|---|
| `directives_injected` | `279` | Turn-0 and domain-matched directives |
| `recalls_injected` | `57` | Context-matched project and global memory cards |
| `stop_gates` | `25` | One-shot post-edit verification backstop |
| `redirects` (`PreToolUse` search soft-redirect) | `0` | `0` false blocks; `0` search interruptions |

Turn-0 MCP routing, verification-phase reminders, and the one-shot `Stop` backstop kept compliance above `85%`. Zero `PreToolUse` search redirects fired during the observation window.

---

## 3. Runtime Latency, Reliability & Token Economics (`n = 3,049` Calls)

### Summary Metrics

| Metric | Measured Value |
|---|---|
| Latency `p50` / `p95` / `p99` | `23.6 ms` / `202.6 ms` / `442.1 ms` |
| Slow calls (`> 500 ms`) | `23 / 3,049` (`0.75%`) |
| Engine clean rate (`exit in {0, 1, 2}`) | **`99.97%`** (`3,048 / 3,049`) |
| Exit code breakdown | `exit=0`: `2,857` (`93.7%`), `exit=1`: `156`, `exit=2`: `35`, `exit=7`: `1` (worktree with unresolved git merge conflicts) |
| `mem_query` hit rate (`outcome = data`) | **`99.4%`** (`172 / 173`) |
| Stale reads | `26 / 3,049` (`0.85%`) |
| Estimated net saved tokens | **`15,354,370`** (`~5,036` tokens/call; byte-ratio estimator in `eg` usage journal) |

### Per-Tool Latency Breakdown

| Tool | Calls | `p50` (`ms`) | `p95` (`ms`) |
|---|---:|---:|---:|
| `reuse` | `538` | `40.7` | `181.1` |
| `context` | `502` | `5.3` | `38.5` |
| `build` | `466` | `156.3` | `340.0` |
| `impact` | `465` | `43.7` | `190.0` |
| `mem_write` | `189` | `5.1` | `14.1` |
| `mem_query` | `173` | `25.9` | `101.9` |
| `search` | `171` | `5.1` | `173.2` |
| `mem_get` | `152` | `1.8` | `4.4` |
| `mem_touch` | `145` | `3.2` | `15.3` |
| `symbols` | `143` | `0.8` | `26.8` |
| `callers` | `100` | `2.0` | `49.9` |
| `arch` | `4` | `58.0` | `74.9` |

---

## 4. Corpus Scope & Anonymized Distribution

- **Repositories (`9` total):** `1` public open-source Rust repository (`engram`, `64` sessions / `55.7%`) and `8` anonymized private repositories (`51` sessions / `44.3%`; per-repository session counts: `27, 8, 8, 3, 2, 1, 1, 1`).
- **Surface Split:** `2,986` MCP calls (`97.9%`) vs `63` CLI calls (`2.1%`).
- **Version Split:** `3,034` calls on `v1.6.0` (`99.5%`), `15` calls on `v1.5.0` (`0.5%`).

---

## 5. Methodology & Threats to Validity

- **Single-Host, Single-Operator Scope:** All `115` sessions ran on Antigravity under one developer workflow; `engram` itself represents `55.7%` of sessions.
- **Estimator vs Billed Tokens:** `net_saved_tokens` (`15,354,370`) reflects `eg`'s local byte-ratio estimator comparing compact outputs against full source-file sizes, not provider billing invoices.
- **Private Telemetry:** Raw journals, host transcripts, and the `8` private repositories are withheld to prevent private-data leakage; numbers represent aggregated production evidence rather than an externally replayable benchmark.
- **Cross-Host Scope (Deferred):** Headless Arm `A4` lifecycle hooks for Claude Code and Codex are excluded here and deferred to a follow-up report once post-rollout session volume accumulates.
