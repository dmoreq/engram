# engram evaluation report (v4c: `eg 1.5.0`, `SCHEMA_VERSION = 21`)

Date: 2026-12-17. Latest campaign: `eg 1.5.0` (`SCHEMA_VERSION = 21`, `MEMORY_SCHEMA_VERSION = 7`), superseding the earlier `v4` (`1.5.0-rc`, `71` runs) snapshot recorded below.

## TL;DR (`v4c`, `eg 1.5.0`)

1. **Offline `eg impact --symbol` F1 (`$0`):** Symbol-scoped self-file exclusion and `depth >= 2` module-frontier guards lift `depth=2` F1 on `cattrs` (`0.475 -> 0.841`, `depth=1 = 1.000`) and `clap` (`depth=1 = 0.973`, `depth=2 = 0.832`), with `0` self-file hits. Both `scripts/test_v2_sandbox.py` and `scripts/test_v2_scale_sandbox.py` pass `ALL PASSED`.
2. **Campaign C1 (`320` multi-turn runs, `$2.9548` total across `cattrs` + `clap`):** On `anthropic/claude-sonnet-5@default`, `engram-routed` lifts `memory` (`+50.0 pp` on `cattrs`, `+30.0 pp` on `clap`, `-46%` to `-74%` input tokens), `impact` (`+5.3 pp` on `cattrs`, `+11.2 pp` on `clap` at `-35%` tokens), and `reuse` (`+10.0 pp` on both). On `google/gemini-3.1-flash-lite-preview`, `engram-routed` lifts `memory` (`+10.0 pp` at `-48%` to `-87%` tokens) and `clap` `impact` (`+4.2 pp` at `-45%` tokens). Pooled core (`impact + rootcause`, `n = 40`) crosses zero on both models (`-0.9 pp [-11.6, +9.6]` Claude, `-1.4 pp [-13.5, +10.4]` Gemini).
3. **Campaign C2 (`168` Track B2 agentic episodes across `cattrs` + `clap`):** Both `engram-static` (`0.393`, `+7.2 pp`) and `engram-judge` (`--deep`, `0.393`, `+7.2 pp`) beat `baseline-fs` (`0.321`) on `claude-sonnet-5` (`parse_ok = 0.929 / 0.964` vs `0.857`). On `gemini-3.1-flash-lite-preview`, `engram-static` reaches `0.393 (+7.2 pp, parse_ok = 0.964)` while `engram-judge` ties `baseline-fs` at `0.321` (`parse_ok = 0.679` vs `0.571`).

---

## Method & Harness Sync (`v4c`)

| Item | Value |
|---|---|
| Binary & Schema | `eg 1.5.0`, `SCHEMA_VERSION = 21`, `MEMORY_SCHEMA_VERSION = 7` |
| Corpora | `python-attrs/cattrs` @ `150d96fa` (MIT); `clap-rs/clap` @ `275db34e` (MIT OR Apache-2.0) |
| Isolation | `EG_AUTO_BUILD=0`, `--no-journal`, isolated `ENGRAM_GLOBAL_DIR`, `MAX_TURNS=10` |
| Arms (C1) | `baseline-fs` (`grep_search`, `find_files`, `read_file`) vs `engram-routed` (`eg_search`, `eg_context`, `eg_callers`, `eg_impact`, `eg_symbols`, `eg_mem_query`) |
| Arms (C2) | `baseline-fs`, `engram-static`, `engram-judge` (`--deep`), `n = 28` episodes per arm/model |
| Prompt & Tool-Args Fixes | `depth=1` routing (`<= 750` chars) and arm-neutral flat JSON tool arguments (`engram_eval_v2.py`, `track_b2_agentic.py`) |

---

## Result A — `v4c` Campaign C1 (`320` Multi-Turn Runs)

Harvesting command:

```sh
.venv/bin/python scripts/summarize_runs_v2.py --root results/v4c-v2-cattrs --root results/v4c-v2-clap --out results/v4c-summary.md
```

### `cattrs` — `anthropic/claude-sonnet-5@default` (`n = 80`)

| Category | n | Base | Engram | Delta (pp) | 95% CI | W/T/L | In-Tok Base | In-Tok Eg | Savings | Turns (B/E) | `eg_share` | $/pass (B/E) |
|---|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|---|
| `impact` | 10 | 0.799 | **0.852** | **+5.3** | [+0.0, +15.8] | 1/9/0 | 1756 | 1941 | -11% | 2.0/2.0 | 91% | $0.007/$0.007 |
| `rootcause` | 10 | 0.400 | 0.400 | +0.0 | [-30.0, +30.0] | 1/8/1 | 4067 | 6507 | -60% | 3.0/3.0 | 14% | $0.023/$0.034 |
| `reuse` | 10 | 0.300 | **0.400** | **+10.0** | [+0.0, +30.0] | 1/9/0 | 2805 | 3983 | -42% | 2.5/3.0 | 50% | $0.029/$0.029 |
| `memory` | 10 | 0.500 | **1.000** | **+50.0** | [+20.0, +80.0] | 5/5/0 | 3936 | **2124** | **46%** | 2.0/2.0 | 100% | $0.018/**$0.005** |

Core groups (`impact + rootcause`, `n = 20`): `+2.6 pp` `[-12.4, +17.6]`.

### `cattrs` — `google/gemini-3.1-flash-lite-preview` (`n = 80`)

| Category | n | Base | Engram | Delta (pp) | 95% CI | W/T/L | In-Tok Base | In-Tok Eg | Savings | Turns (B/E) | `eg_share` | $/pass (B/E) |
|---|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|---|
| `impact` | 10 | 0.799 | 0.799 | +0.0 | [-14.7, +15.0] | 2/6/2 | 1695 | 3407 | -101% | 2.0/4.0 | 48% | $0.002/$0.003 |
| `rootcause` | 10 | 0.500 | 0.500 | +0.0 | [-40.0, +40.0] | 2/6/2 | 11539 | 18866 | -64% | 6.0/8.0 | 6% | $0.015/$0.023 |
| `reuse` | 10 | 0.700 | 0.600 | -10.0 | [-40.0, +20.0] | 1/7/2 | 5335 | 8119 | -52% | 4.0/4.0 | 24% | $0.005/$0.008 |
| `memory` | 10 | 0.800 | **0.900** | **+10.0** | [-20.0, +40.0] | 2/7/1 | 10626 | **5572** | **48%** | 4.0/3.5 | 59% | $0.009/**$0.006** |

Core groups (`impact + rootcause`, `n = 20`): `+0.0 pp` `[-20.3, +22.2]`.

### `clap` — `anthropic/claude-sonnet-5@default` (`n = 80`)

| Category | n | Base | Engram | Delta (pp) | 95% CI | W/T/L | In-Tok Base | In-Tok Eg | Savings | Turns (B/E) | `eg_share` | $/pass (B/E) |
|---|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|---|
| `impact` | 10 | 0.704 | **0.816** | **+11.2** | [-0.0, +24.9] | 6/3/1 | 3191 | **2072** | **35%** | 2.0/2.0 | 100% | $0.012/**$0.007** |
| `rootcause` | 10 | 0.400 | 0.200 | -20.0 | [-50.0, +0.0] | 0/8/2 | 19002 | 16902 | 11% | 5.5/5.0 | 29% | $0.077/$0.133 |
| `reuse` | 10 | 0.900 | **1.000** | **+10.0** | [+0.0, +30.0] | 1/9/0 | 8069 | 9235 | -14% | 3.0/3.5 | 43% | $0.018/**$0.015** |
| `memory` | 10 | 0.300 | **0.600** | **+30.0** | [-20.0, +70.0] | 5/3/2 | 9590 | **2526** | **74%** | 4.0/2.0 | 100% | $0.059/**$0.010** |

Core groups (`impact + rootcause`, `n = 20`): `-4.4 pp` `[-21.5, +9.7]`. Both `rootcause` losses still matched `file=True, cause=True` (`rootcause-10` had a `.src.` scorer-format mismatch).

### `clap` — `google/gemini-3.1-flash-lite-preview` (`n = 80`)

| Category | n | Base | Engram | Delta (pp) | 95% CI | W/T/L | In-Tok Base | In-Tok Eg | Savings | Turns (B/E) | `eg_share` | $/pass (B/E) |
|---|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|---|
| `impact` | 10 | 0.660 | **0.703** | **+4.2** | [-7.4, +17.0] | 5/4/1 | 4386 | **2400** | **45%** | 2.0/2.5 | 65% | $0.003/**$0.002** |
| `rootcause` | 10 | 0.200 | 0.100 | -10.0 | [-30.0, +0.0] | 0/9/1 | 25769 | 23957 | 7% | 8.5/8.5 | 15% | $0.048/$0.107 |
| `reuse` | 10 | 0.700 | 0.700 | +0.0 | [-30.0, +30.0] | 1/8/1 | 11503 | 13144 | -14% | 6.5/5.0 | 15% | $0.011/$0.009 |
| `memory` | 10 | 0.200 | **0.300** | **+10.0** | [+0.0, +30.0] | 1/9/0 | 35682 | **4593** | **87%** | 8.5/2.5 | 95% | $0.075/**$0.014** |

Core groups (`impact + rootcause`, `n = 20`): `-2.9 pp` `[-16.1, +7.0]`.

### Pooled Core & Tool Mix (`v4c`, `n = 320`)

- Pooled core (`impact + rootcause`, `n = 40`): `anthropic/claude-sonnet-5@default` `-0.9 pp [-11.6, +9.6]`; `google/gemini-3.1-flash-lite-preview` `-1.4 pp [-13.5, +10.4]`.
- `baseline-fs` (`487` calls): `grep_search` `55%`, `read_file` `35%`, `find_files` `10%`.
- `engram-routed` (`451` calls): `read_file` `32%`, `grep_search` `29%`, `eg_search` `14%`, `eg_mem_query` `12%`, `eg_impact` `8%`, `eg_callers` `2%`, `find_files` `2%`.

---

## Result B — `v4c` Campaign C2 (`168` Track B2 Agentic Episodes)

Source: `results/track-b2/episodes_v4c.jsonl` (`28` episodes per arm x `3` arms x `2` models).

| Model | Arm | n | Exact | Correct File | Parse OK | Mean Turns | Mean Tokens | Mean `eg_calls` |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| `claude-sonnet-5` | `baseline-fs` | 28 | 0.321 | 1.000 | 0.857 | 6.000 | 1323.0 | 0.000 |
| `claude-sonnet-5` | `engram-static` | 28 | **0.393** (`+7.2 pp`) | 1.000 | 0.929 | 5.929 | 1363.9 | 1.000 |
| `claude-sonnet-5` | `engram-judge` (`--deep`) | 28 | **0.393** (`+7.2 pp`) | 1.000 | **0.964** | 6.000 | 1460.6 | 1.000 |
| `gemini-3.1-flash-lite-preview` | `baseline-fs` | 28 | 0.321 | 1.000 | 0.571 | 5.321 | 1865.8 | 0.000 |
| `gemini-3.1-flash-lite-preview` | `engram-static` | 28 | **0.393** (`+7.2 pp`) | 1.000 | **0.964** | 6.000 | 1875.3 | 1.000 |
| `gemini-3.1-flash-lite-preview` | `engram-judge` (`--deep`) | 28 | 0.321 (`+0.0 pp`) | 1.000 | 0.679 | 5.679 | 1821.5 | 1.000 |

---

## Earlier Snapshot — `v4` (`eg 1.5.0-rc`, `71` runs before quota stop)

1. **Harness & Sandbox Parity (`$0`):** Updated `build_v2_bundle.py`, `engram_eval_v2.py`, and `track_b2_agentic.py` for `1.5.0-rc` (`--hops`, `--ranked`, `--seed`, `--deep`, `--all` fallback). Both `test_v2_sandbox.py` and `test_v2_scale_sandbox.py` pass `ALL PASSED`.
2. **Live Multi-Turn Eval (Campaign C1, `71` runs across `cattrs` + `clap`):** On `openai/gpt-5.4-nano-2026-03-17` (`64/64` complete episodes), `engram-routed` lifted `clap` `reuse` (`+25.0 pp`, `0.500 -> 0.750`) and cut `clap` `memory` input tokens by **`84%`** (`23,563 -> 3,660`, `11.0 -> 3.0` turns) while matching `cattrs` `rootcause` (`0.250`). Core `impact + rootcause` pooled delta on `gpt-5.4-nano` was `-16.6 pp` (`95% CI [-41.7, +8.1]`), driven by `clap` `impact` (`-39.5 pp`) and `0%` `eg_context` adoption.
3. **Quota Stop:** Daily Kaggle quota reached `$0.02` remaining (`$0.76` daily delta, `refillAt: 2026-12-17T07:49:52Z`) after `7` `google/gemini-3.1-flash-lite-preview` runs; this snapshot was superseded by `v4c` above after the quota refill and `impact` + harness fixes.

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
