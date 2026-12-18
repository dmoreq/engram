# engram-eval-v5: Track C Graph-Guided Architectural Diagnosis Report

- **Date:** `2026-12-18`
- **Commit:** `fbb6b66` + Arm `A1` ablation (`src/query/arch/slim.rs`)
- **Models:** `google/gemini-3.1-flash-lite-preview`, `anthropic/claude-sonnet-5@default`
- **Dataset:** [`bench/kaggle-eval/groundtruth/parts/arch_smells.json`](groundtruth/parts/arch_smells.json) (`20` tasks: `16` positives + `4` decoys across `cattrs`, `clap`, `zod`, `engram`, `manifest_sha256=2f2494f79e955e08b21cf0cf159e682f96cccb4c1644c3ecb8ee36573bd0ddd2`)
- **Total Episodes:** `120` (`20` tasks × `3` arms × `2` models)
- **Measured Kaggle Quota Spend:** `$0.95` (`daily_usd = 0.95`, well below the `$3.00` ceiling)

---

## Executive Summary

1. **Pooled Accuracy (`n = 40` paired episodes per arm):** `engram-arch` (`70.0%`, `28/40`) outperforms both `baseline-fs` (`65.0%`, `26/40`, `+5.0 pp`, 95% bootstrap CI `[-12.5, +22.5]`, `W/T/L = 7/28/5`, exact McNemar `p = 0.7744`) and `engram-nav` (`65.0%`, `26/40`, `+5.0 pp [-10.0, +20.0]`, `W/T/L = 6/30/4`, `p = 0.7539`). Because `n = 40` per arm, pooled CIs cross zero.
2. **Model-Stratified Behavior:**
   - On `google/gemini-3.1-flash-lite-preview`, `engram-arch` improves accuracy monotonically (`50.0%` -> `60.0%` -> **`65.0%`**, `+15.0 pp [-10.0, +40.0]`, `W/T/L = 5/13/2`), positive recall (`43.8%` -> `62.5%`), and JSON parse rate (`65.0%` -> `75.0%`).
   - On `anthropic/claude-sonnet-5@default`, `baseline-fs` achieves `80.0%` vs `engram-arch` `75.0%` (`-5.0 pp [-25.0, +15.0]`, `W/T/L = 2/15/3`), while `engram-arch` cuts **mean prompt tokens by `15.2%`** (`4,738.6` vs `5,588.4`), **tool calls by `12.1%`** (`2.55` vs `2.90`), **latency by `7.8%`** (`4,912.4 ms` vs `5,326.7 ms`), and reaches `100%` (`4/4`) decoy rejection.
3. **Where `eg arch` Wins vs Where It Loses:** `engram-arch` reaches **`100.0%` (`8/8`)** on `hub_real` (vs `75.0%` `baseline-fs` and `engram-nav`) and **`62.5%` (`5/8`)** on `cycle_real` (vs `37.5%` `baseline-fs`, `25.0%` `engram-nav`), but ties at `37.5%` (`3/8`) on `god_module_real` and drops to `5/8` on `seeded_mutation` due to Arm `A1` suppressing `tc_13_cattrs_seeded_feature_envy` (`_compat.py` stable hub guard).

---

## Methodology & Ground-Truth Independence

- **Corpora (Pinned SHAs):** `cattrs` (`150d96fa`), `clap` (`275db34e`), `zod` (`4690a905`), `engram` (`fbb6b66`).
- **Independence Contract:** All `12` real-repo structural facts (`4` cycles, `4` hubs, `4` god-modules) and `4` clean decoys were derived independently via Python `ast`, regex import/use counters, and file line counts—never from `eg` output. The remaining `4` tasks apply controlled seeded mutations into isolated temporary sandboxes.
- **Fair 3-Arm Harness (`MAX_TURNS = 6`, `MAX_TOOL_CHARS = 3500`, `max_tokens = 384`):**
  - `baseline-fs`: `find_files`, `grep_search`, `read_file`
  - `engram-nav`: `baseline-fs` + `eg_symbols`, `eg_context(hops=2)`, `eg_callers`, `eg_callees`, `eg_impact`, `eg_search`
  - `engram-arch`: `engram-nav` + `eg_arch`

---

## Per-Model Results (`n = 20` per arm)

| Model | Arm | Accuracy [Wilson 95% CI] | Pos Recall | Decoy Reject | Parse OK | Mean Tools | Mean Prompt Tok | Mean Latency (ms) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| `gemini-3.1-flash-lite-preview` | `baseline-fs` | `50.0%` `[29.9, 70.1]` | `43.8%` | `75.0%` | `65.0%` | `3.55` | `7,169.9` | `6,208.2` |
| `gemini-3.1-flash-lite-preview` | `engram-nav` | `60.0%` `[38.7, 78.1]` | `50.0%` | **`100.0%`** | `70.0%` | `3.55` | `7,892.6` | `6,562.3` |
| `gemini-3.1-flash-lite-preview` | `engram-arch` | **`65.0%`** `[43.3, 81.9]` | **`62.5%`** | `75.0%` | **`75.0%`** | **`3.40`** | `7,539.6` | `6,420.3` |
| `claude-sonnet-5@default` | `baseline-fs` | **`80.0%`** `[58.4, 91.9]` | **`75.0%`** | **`100.0%`** | **`90.0%`** | `2.90` | `5,588.4` | `5,326.7` |
| `claude-sonnet-5@default` | `engram-nav` | `70.0%` `[48.1, 85.5]` | `62.5%` | **`100.0%`** | `80.0%` | `3.10` | `6,781.3` | `5,657.4` |
| `claude-sonnet-5@default` | `engram-arch` | `75.0%` `[53.1, 88.8]` | `68.8%` | **`100.0%`** | `85.0%` | **`2.55`** | **`4,738.6`** | **`4,912.4`** |

### Paired Statistical Comparisons (`10,000`-resample bootstrap + exact McNemar)

| Scope | Comparison | Mean Delta (pp) | Bootstrap 95% CI | W / T / L | Exact McNemar `p` |
|---|---|---:|---:|---:|---:|
| `gemini-3.1-flash-lite-preview` (`n=20`) | `engram-arch` vs `baseline-fs` | `+15.0` | `[-10.0, +40.0]` | `5 / 13 / 2` | `0.4531` |
| `gemini-3.1-flash-lite-preview` (`n=20`) | `engram-arch` vs `engram-nav` | `+5.0` | `[-15.0, +25.0]` | `3 / 15 / 2` | `1.0000` |
| `claude-sonnet-5@default` (`n=20`) | `engram-arch` vs `baseline-fs` | `-5.0` | `[-25.0, +15.0]` | `2 / 15 / 3` | `1.0000` |
| `claude-sonnet-5@default` (`n=20`) | `engram-arch` vs `engram-nav` | `+5.0` | `[-15.0, +25.0]` | `3 / 15 / 2` | `1.0000` |
| **Pooled (`n=40`)** | **`engram-arch` vs `baseline-fs`** | **`+5.0`** | **`[-12.5, +22.5]`** | **`7 / 28 / 5`** | **`0.7744`** |
| **Pooled (`n=40`)** | **`engram-arch` vs `engram-nav`** | **`+5.0`** | **`[-10.0, +20.0]`** | **`6 / 30 / 4`** | **`0.7539`** |

---

## Breakdown by Smell Category (Pooled `n = 8` per category/arm)

| Category | `baseline-fs` | `engram-nav` | `engram-arch` | Mechanism |
|---|---:|---:|---:|---|
| `cycle_real` | `3/8` (`37.5%`) | `2/8` (`25.0%`) | **`5/8` (`62.5%`)** | `eg arch --focus cycles` surfaces contracted SCCs directly in 1–2 turns |
| `hub_real` | `6/8` (`75.0%`) | `6/8` (`75.0%`) | **`8/8` (`100.0%`)** | `eg arch --focus coupling` lists `(deg, Ca, Ce, I)` directly |
| `god_module_real` | `3/8` (`37.5%`) | `3/8` (`37.5%`) | `3/8` (`37.5%`) | `eg arch` ranks function `cut_loc`, not file-level `LOC` god modules |
| `seeded_mutation` | **`7/8` (`87.5%`)** | **`7/8` (`87.5%`)** | `5/8` (`62.5%`) | Arm `A1` `Ca>=8, I<=0.25` suppressed `tc_13` (`ext_sync -> _compat.py`) |
| `decoy_negative` | `7/8` (`87.5%`) | **`8/8` (`100.0%`)** | `7/8` (`87.5%`) | One `parse=False` turn-cap miss on `tc_18` under Gemini |

---

## Failure Taxonomy & Actionable Diagnostics

1. **Arm `A1` Over-Suppression on Seeded Utility Feature-Envy (`tc_13`, 2 failures):** Both `claude-sonnet-5` and `gemini-3.1-flash-lite-preview` trusted `eg arch --focus slim` when `src/cattrs/_compat.py` (`Ca >= 8, I <= 0.25`) suppressed `ext_sync.py -> _compat.py`, picking the next `slim` candidate instead of reading `ext_sync.py`.
2. **God-Module Blind Spot (`god_module_real`, 5/8 misses in `engram-arch`):** `eg arch` reports function-level `slim` candidates (`[cut_loc=...]`) rather than a top-LOC file leaderboard (`file_loc` / `symbol_count`), causing agents to exhaust 6 turns probing individual files.
3. **Path-Scoped `eg arch` Masking Cross-Module Cycles (`tc_03`, 2 failures):** Calling `eg arch --path src/db` filtered out `src/repo.rs` from the `SCC(size=5)`, leading both models to emit `verdict: "none"`.

---

## Threats to Validity

- **Sample Size (`n = 20` per model, `n = 40` pooled):** Wide Wilson/bootstrap CIs (`[-12.5, +22.5]`) reflect modest task count under the `$3.00` budget ceiling.
- **No `.git` in Sandboxed Track C Copies:** Sandboxes strip `.git` to avoid leaking commit history, disabling `drspaces` co-change violations during Track C runs.
- **Turn Budget (`MAX_TURNS = 6`):** Stricter than interactive coding sessions; penalized `baseline-fs` and `engram-nav` on multi-file `god_module_real` scans.

## Reproduction

```sh
python3 -I bench/kaggle-eval/scripts/track_c_arch_agentic.py --dry-run
bench/kaggle-eval/.venv/bin/python bench/kaggle-eval/scripts/track_c_arch_agentic.py --live \
  --eg target/release/eg --budget-cap 2.85 --min-remaining 0.12 \
  --out bench/baselines/graph-v22-track-c.json
```
