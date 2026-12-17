# engram evaluation report (v4: `eg 1.5.0-rc`, `SCHEMA_VERSION = 19`)

Date: 2026-12-17. Binary: `eg 1.5.0-rc` (`a40cf60`, `SCHEMA_VERSION = 19`, `MEMORY_SCHEMA_VERSION = 6`).

## TL;DR

1. **Harness & Sandbox Parity (`$0`):** Updated `build_v2_bundle.py`, `engram_eval_v2.py`, and `track_b2_agentic.py` for `1.5.0-rc` (`--hops`, `--ranked`, `--seed`, `--deep`, `--all` fallback). Both `test_v2_sandbox.py` and `test_v2_scale_sandbox.py` pass `ALL PASSED`.
2. **Live Multi-Turn Eval (Campaign C1, `71` runs across `cattrs` + `clap`):** On `openai/gpt-5.4-nano-2026-03-17` (`64/64` complete episodes), `engram-routed` lifted `clap` `reuse` (`+25.0 pp`, `0.500 -> 0.750`) and cut `clap` `memory` input tokens by **`84%`** (`23,563 -> 3,660`, `11.0 -> 3.0` turns) while matching `cattrs` `rootcause` (`0.250`). Core `impact + rootcause` pooled delta on `gpt-5.4-nano` was `-16.6 pp` (`95% CI [-41.7, +8.1]`), driven by `clap` `impact` (`-39.5 pp`) and `0%` `eg_context` adoption.
3. **Quota Stop:** Daily Kaggle quota reached `$0.02` remaining (`$0.76` daily delta, `refillAt: 2026-12-17T07:49:52Z`) after `7` `google/gemini-3.1-flash-lite-preview` runs; the remaining `57` Gemini C1 runs and Campaign C2 (`track_b2_agentic.py`) were not executed.

---

## Method & Harness Sync

| Item | Value |
|---|---|
| Binary & Schema | `eg 1.5.0-rc` (`a40cf60`), `SCHEMA_VERSION = 19`, `MEMORY_SCHEMA_VERSION = 6` |
| Corpora | `python-attrs/cattrs` @ `150d96fa` (MIT); `clap-rs/clap` @ `275db34e` (MIT OR Apache-2.0) |
| Isolation | `EG_AUTO_BUILD=0`, `--no-journal`, isolated `ENGRAM_GLOBAL_DIR`, `MAX_TURNS=10` |
| Arms | `baseline-fs` (`grep_search`, `find_files`, `read_file`) vs `engram-routed` (adds `eg_search`, `eg_context(hops)`, `eg_callers`, `eg_impact`, `eg_symbols(ranked, seed)`, `eg_mem_query`) |
| Prompt Budget | `len(EG_TOOLS_DOC) + len(ROUTING_DOC) = 712` chars (`<= 750` cap) |
| Sandbox Verification | `scripts/test_v2_sandbox.py` (`ALL PASSED`), `scripts/test_v2_scale_sandbox.py` (`ALL PASSED`) |

---

## Result 1 — Multi-Turn 4-Category Eval (`openai/gpt-5.4-nano-2026-03-17`, `n = 64`)

Harvesting command:

```sh
.venv/bin/python scripts/summarize_runs_v2.py --root results/v4-v2-cattrs --root results/v4-v2-clap --out results/v4-summary.md
```

### `cattrs` (`n = 32`: `4` samples x `4` categories x `2` arms)

| Category | n | Base | Engram | Delta (pp) | 95% CI | W/T/L | In-Tok Base | In-Tok Eg | Savings | Turns (B/E) | `eg_share` | $/pass (B/E) |
|---|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|---|
| `impact` | 4 | 0.859 | 0.842 | -1.8 | [-5.4, +0.0] | 0/3/1 | 12,046 | 14,554 | -21% | 8.5/9.5 | 30% | $0.006/$0.006 |
| `rootcause` | 4 | 0.250 | 0.250 | +0.0 | [-75.0, +75.0] | 1/2/1 | 7,979 | 15,554 | -95% | 6.0/6.5 | 50% | $0.019/$0.021 |
| `reuse` | 4 | 0.250 | 0.250 | +0.0 | [+0.0, +0.0] | 0/4/0 | 7,385 | 14,213 | -92% | 6.0/7.0 | 50% | $0.016/$0.020 |
| `memory` | 4 | 0.750 | 0.500 | -25.0 | [-100.0, +50.0] | 1/1/2 | 10,140 | 9,118 | +10% | 5.5/7.0 | 35% | $0.005/$0.006 |

Core groups (`impact + rootcause`, `n = 8`): mean delta `-0.9 pp` `[-37.5, +36.6]`.

### `clap` (`n = 32`: `4` samples x `4` categories x `2` arms)

| Category | n | Base | Engram | Delta (pp) | 95% CI | W/T/L | In-Tok Base | In-Tok Eg | Savings | Turns (B/E) | `eg_share` | $/pass (B/E) |
|---|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|---|
| `impact` | 4 | 0.957 | 0.562 | -39.5 | [-83.9, +5.0] | 1/1/2 | 10,691 | 14,490 | -36% | 6.5/8.0 | 81% | $0.004/$0.008 |
| `rootcause` | 4 | 0.250 | 0.000 | -25.0 | [-75.0, +0.0] | 0/3/1 | 17,506 | 14,943 | +15% | 8.5/5.5 | 53% | $0.023/n/a |
| `reuse` | 4 | 0.500 | **0.750** | **+25.0** | [-50.0, +100.0] | 2/1/1 | 23,718 | 25,126 | -6% | 11.0/9.5 | 68% | $0.015/$0.011 |
| `memory` | 4 | 0.250 | 0.250 | +0.0 | [+0.0, +0.0] | 0/4/0 | 23,563 | **3,660** | **+84%** | 11.0/**3.0** | 89% | $0.022/**$0.005** |

Core groups (`impact + rootcause`, `n = 8`): mean delta `-32.2 pp` `[-65.7, -3.5]`. Pooled core across both repos (`n = 16`): `-16.6 pp` `[-41.7, +8.1]`.

### Partial `google/gemini-3.1-flash-lite-preview` (`n = 7` before quota stop)

- `cattrs` `impact` (`n = 2` paired): `0.969` vs `0.969` (`+0.0 pp`, `eg_share = 80%`, `0%` parse errors).

---

## Result 2 — Tool Trajectory Diagnostics (`seq=`, all `71` runs)

| Arm | Calls | Tool Mix |
|---|---:|---|
| `baseline-fs` | 176 | `grep_search` 60%, `read_file` 30%, `find_files` 11% |
| `engram-routed` | 164 | `eg_search` 29%, `read_file` 24%, `eg_mem_query` 17%, `grep_search` 16%, `eg_impact` 6%, `find_files` 4%, `eg_callers` 2%, `eg_symbols` 1% |

Observed failure modes in `gpt-5.4-nano`:
1. **`eg_context` adoption remained `0%`:** Small models defaulted to `eg_mem_query` + `eg_search` rather than `eg_context` or `eg_symbols(ranked=true)` even when given `Pytest` / `cargo test` failure excerpts.
2. **Parse & exhaustion losses on `clap`:** `12%` parse errors occurred on `engram-routed` `impact` and `rootcause` (`clap`), explaining the `-39.5 pp` `impact` gap against `baseline-fs` at `n = 4`.

---

## Quota Accounting & Limits

| Metric | Before | After | Delta |
|---|---:|---:|---:|
| Daily Quota Used | `$9.22` | `$9.98` | **`$0.76`** |
| Monthly Quota Used | `$53.27` | `$54.03` | **`$0.76`** |
| Remaining Daily Quota | `$0.78` | `$0.02` | Refills `2026-12-17T07:49:52Z` |

Limits:
- Sample size is small (`n = 4` per category on `gpt-5.4-nano`; `n = 2` on `gemini-3.1-flash-lite-preview`), so all CIs cross zero except `clap` `core` (`n = 8`).
- Campaign C2 (`scripts/track_b2_agentic.py`) and the full `gemini-3.1-flash-lite-preview` C1 batch require waiting for the daily quota refill.
