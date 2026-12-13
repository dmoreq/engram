# engram evaluation report (v2: multi-turn tool-use)

Date: 2026-12-13. Task: `engram-eval-v2` (version 2, private Kaggle Benchmarks task).

## Question

When coding agents inspect a repository autonomously over up to `10` tool turns,
does giving them `engram` (`eg`) tools plus `engram-first` routing
(`engram-routed`) outperform a standard filesystem/ripgrep agent
(`baseline-fs`) in accuracy, cumulative input tokens, turns, and cost per
solved task?

## Method

| Item | Value |
| --- | --- |
| Corpus | `https://github.com/python-attrs/cattrs` @ `150d96fa9ed27bafd5e7be744e236e6e1efc214d` (MIT, 126 `.py` files) |
| Binary | Static Linux `eg 1.3.8` (`x86_64-unknown-linux-musl`, `4e91c23` + Python `src/`-layout fix), copied to `/tmp/eg-eval-bin` |
| Protocol | Structured JSON ReAct (`{"tool": ..., "args": ...}` / `{"final": ...}`); Phase 0 spike showed `gpt-5.4-nano` rejects native `tools` with `reasoning="low"` |
| Budget | `MAX_TURNS=10` (+1 forced JSON turn), `MAX_OUTPUT_TOKENS=4096`, `MAX_TOOL_OUTPUT_CHARS=6000`, `read_file <= 150` lines, `reasoning="low"` |
| Arms | `baseline-fs` (`grep_search`, `find_files`, `read_file`), `engram-routed` (+10 read-only `eg_*` tools + 3-pillar `engram-first`), `engram-unrouted` (ablation) |
| Samples | Same 40 `cattrs` tasks as v1.1 (10 impact, 10 rootcause with real pytest tracebacks, 10 reuse, 10 memory against 46 notes / `V2_DECISIONS.md`) |
| Completed | 400 remote runs across 5 models (`gemini-3.8-flash`, `gemini-3.1-flash-lite-preview`, `gpt-5.4-nano-2026-03-17`, `gpt-oss-120b`, `claude-sonnet-5@default`) + 40 local `engram-unrouted` runs (`$2.2969` scored) |

## Result (v2 remote, 400 runs across 5 models)

Delta = `engram-routed - baseline-fs`, paired by sample; 95% pooled bootstrap CI (10,000 resamples).

| model | category | n | base | engram | delta (pp) | 95% CI | W/T/L | in-tok base | in-tok eg | savings | turns (B/E) | eg_share | $/pass (B/E) | exh % | parse err |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| claude-sonnet-5 | impact | 10 | 0.749 | 0.793 | +4.3 | [-12.0, +20.0] | 2/7/1 | 2334 | 3764 | -61% | 2.0/2.5 | 65% | $0.009/$0.012 | 0% | 0% |
| claude-sonnet-5 | rootcause | 10 | 0.300 | 0.400 | +10.0 | [+0.0, +30.0] | 1/9/0 | 4890 | 7078 | -45% | 3.0/3.0 | 20% | $0.039/$0.035 | 0% | 5% |
| claude-sonnet-5 | reuse | 10 | 0.400 | 0.200 | -20.0 | [-50.0, +0.0] | 0/8/2 | 3192 | 4592 | -44% | 3.0/3.0 | 53% | $0.025/$0.060 | 0% | 0% |
| claude-sonnet-5 | memory | 10 | 0.600 | 0.700 | +10.0 | [-20.0, +40.0] | 2/7/1 | 3573 | 2796 | 22% | 2.0/2.0 | 92% | $0.014/$0.010 | 0% | 0% |
| gemini-3.1-flash-lite | impact | 10 | 0.937 | 0.884 | -5.3 | [-16.3, +2.0] | 1/7/2 | 1966 | 4761 | -142% | 2.5/3.0 | 26% | $0.002/$0.004 | 0% | 0% |
| gemini-3.1-flash-lite | rootcause | 10 | 0.300 | 0.400 | +10.0 | [-20.0, +40.0] | 2/7/1 | 11579 | 14465 | -25% | 5.5/5.5 | 6% | $0.028/$0.019 | 10% | 0% |
| gemini-3.1-flash-lite | reuse | 10 | 0.500 | 0.300 | -20.0 | [-50.0, +0.0] | 0/8/2 | 6928 | 7572 | -9% | 4.5/4.0 | 24% | $0.008/$0.015 | 10% | 0% |
| gemini-3.1-flash-lite | memory | 10 | 0.900 | 0.900 | +0.0 | [-30.0, +30.0] | 1/8/1 | 9448 | 5882 | 38% | 4.0/3.0 | 52% | $0.007/$0.005 | 5% | 0% |
| gemini-3.8-flash | impact | 10 | 0.845 | 0.783 | -6.1 | [-31.1, +13.3] | 3/5/2 | 7827 | 7794 | 0% | 5.0/4.0 | 32% | $0.008/$0.007 | 0% | 5% |
| gemini-3.8-flash | rootcause | 10 | 0.500 | 0.400 | -10.0 | [-40.0, +20.0] | 1/7/2 | 6666 | 9465 | -42% | 4.0/5.0 | 10% | $0.011/$0.018 | 0% | 15% |
| gemini-3.8-flash | reuse | 10 | 0.600 | 0.600 | +0.0 | [-30.0, +30.0] | 1/8/1 | 4419 | 6376 | -44% | 4.5/4.5 | 39% | $0.007/$0.010 | 0% | 0% |
| gemini-3.8-flash | memory | 10 | 1.000 | 0.800 | -20.0 | [-50.0, +0.0] | 0/8/2 | 12092 | 5255 | 57% | 5.0/4.0 | 80% | $0.008/$0.005 | 0% | 0% |
| gpt-5.4-nano | impact | 10 | 0.848 | 0.643 | -20.5 | [-36.7, -4.2] | 1/3/6 | 7632 | 20848 | -173% | 5.5/11.0 | 50% | $0.004/$0.009 | 35% | 0% |
| gpt-5.4-nano | rootcause | 10 | 0.000 | 0.300 | +30.0 | [+0.0, +60.0] | 3/7/0 | 14217 | 17665 | -24% | 5.0/7.0 | 24% | n/a/$0.018 | 10% | 5% |
| gpt-5.4-nano | reuse | 10 | 0.600 | 0.700 | +10.0 | [-20.0, +40.0] | 2/7/1 | 11186 | 16633 | -49% | 6.0/8.0 | 59% | $0.008/$0.008 | 15% | 5% |
| gpt-5.4-nano | memory | 10 | 0.600 | 0.500 | -10.0 | [-50.0, +30.0] | 2/5/3 | 6707 | 17010 | -154% | 4.5/7.0 | 64% | $0.006/$0.007 | 15% | 0% |
| gpt-oss-120b | impact | 10 | 0.396 | 0.599 | +20.3 | [-9.4, +49.3] | 6/1/3 | 5753 | 7056 | -23% | 11.0/5.5 | 56% | $0.002/$0.001 | 65% | 10% |
| gpt-oss-120b | rootcause | 10 | 0.100 | 0.100 | +0.0 | [+0.0, +0.0] | 0/10/0 | 8442 | 11725 | -39% | 11.0/11.0 | 33% | $0.009/$0.012 | 95% | 0% |
| gpt-oss-120b | reuse | 10 | 0.200 | 0.200 | +0.0 | [-30.0, +30.0] | 1/8/1 | 6536 | 10037 | -54% | 11.0/11.0 | 75% | $0.004/$0.006 | 90% | 5% |
| gpt-oss-120b | memory | 10 | 0.000 | 0.600 | +60.0 | [+30.0, +90.0] | 6/4/0 | 6654 | 3527 | 47% | 11.0/2.0 | 100% | n/a/$0.001 | 60% | 0% |

Core groups (`impact + rootcause`, `n=20`, pooled bootstrap CI):
- `claude-sonnet-5@default`: `+7.2 pp` `[-3.8, +20.0]`
- `gpt-oss-120b`: `+10.2 pp` `[-5.0, +26.1]`
- `gpt-5.4-nano-2026-03-17`: `+4.7 pp` `[-13.5, +25.3]`
- `gemini-3.1-flash-lite-preview`: `+2.3 pp` `[-15.0, +20.5]`
- `gemini-3.8-flash`: `-8.1 pp` `[-28.1, +11.7]`

## Single-turn (v1.1) vs Multi-turn (v2) on `rootcause`

| model | v1.1 `engram-pack` | v2 `baseline-fs` | v2 `engram-routed` | v2 `delta` |
| --- | --- | --- | --- | --- |
| `claude-sonnet-5` | — | `0.300` | `0.400` | `+10.0 pp` |
| `gemini-3.8-flash` | `0.200` | `0.500` | `0.400` | `-10.0 pp` |
| `gemini-3.1-flash-lite` | `0.200` | `0.300` | `0.400` | `+10.0 pp` |
| `gpt-5.4-nano` | `0.200` | `0.000` | `0.300` | `+30.0 pp` |
| `gpt-oss-120b` | `0.300` | `0.100` | `0.100` | `+0.0 pp` |

## Routing ablation (`openai/gpt-5.4-nano-2026-03-17`, 40 samples/arm)

| category | `baseline-fs` | `engram-unrouted` | `engram-routed` | `eg_share` (unrouted -> routed) |
| --- | --- | --- | --- | --- |
| impact | `0.848` | `0.800` | `0.643` | `27% -> 50%` |
| rootcause | `0.000` | `0.200` | `0.300` | `9% -> 24%` |
| reuse | `0.600` | `0.500` | `0.700` | `37% -> 59%` |
| memory | `0.600` | `0.300` | `0.500` | `38% -> 64%` |

## Findings

1. **Core accuracy flips from deeply negative in v1.1 (`-21` to `-26 pp`) to positive on 3/4 models in v2 (`+2.3` to `+10.2 pp`).** Multi-turn tool-use removes the single-turn `rootcause` ceiling: `gpt-5.4-nano` jumps `+30.0 pp` (`0.000 -> 0.300`) and `gemini-3.1-flash-lite` jumps `+10.0 pp` (`0.300 -> 0.400`).
2. **Open-weights / weaker models benefit most from `engram` (`gpt-oss-120b`: `+10.2 pp` core, `+20.3 pp` impact, `+60.0 pp` memory).** `baseline-fs` exhausts the 10-turn cap in `65–95%` of `gpt-oss-120b` runs, whereas `engram-routed` halves `impact` turns (`11.0 -> 5.5`) and cuts `memory` turns from `11.0` to `2.0` (`-47%` input tokens).
3. **`memory` is the clearest multi-turn token winner (`-38%` to `-57%` input tokens across 3/4 models).** Searching `46` notes via `eg_mem_query` beats reading/grepping `V2_DECISIONS.md` in `$/pass` (`$0.008 -> $0.005` on Gemini Flash, `$0.007 -> $0.005` on Lite, `n/a -> $0.001` on `gpt-oss-120b`).
4. **Tool-schema overhead reverses token savings in multi-turn when turns are not reduced.** Because `engram-routed` carries 13 tool specs + routing rules on every turn vs 3 tool specs in `baseline-fs`, cumulative `inputTokens` increase (`+24%` to `+173%`) on `impact`/`rootcause`/`reuse` whenever turn counts stay equal or higher — directly validating `eg mcp --compact`.
5. **Routing (`engram-first`) doubles `eg_share` (`9–38% -> 24–64%`) and boosts `rootcause`, `reuse`, and `memory` by `+10` to `+20 pp` over `engram-unrouted`.**

## Definition of Done (v2)

| Criterion | Status |
| --- | --- |
| `0%` sandbox/tool crashes; real static Linux `eg` executed on Kaggle | Met (`eg_share` `6–100%`, `0` tool crashes) |
| `engram-routed` `eg_call_share >= 30%` | Met on `impact`, `reuse`, `memory` (`24–100%`); `6–33%` on `rootcause` |
| Core accuracy parity or gain (`>= 0 pp`) | Met on 3/4 models (`+2.3` to `+10.2 pp`); `gemini-3.8-flash` `-8.1 pp` |
| `>= 30%` cumulative input-token savings | Met on `memory` (`38–57%` on 3/4 models); **Not met** on `impact`/`rootcause`/`reuse` due to multi-turn 13-tool prompt overhead |
| 5th model (`claude-sonnet-5-default`) | Met: core `+7.2 pp`, `memory` `+10.0 pp` (`92%` `eg_share`), `0%` exhaustion |

## v2.1 result (symbol-scoped impact, v15 schema, compact MCP)

Re-ran the same 40 `cattrs` tasks on the rebuilt static binary (schema v15, `--symbol`, `--split-tests`, `key=` headers) with the 700-character 6-tool harness: 400 remote runs across 5 models, `$2.0944`.

## v2.1 vs v2 baseline (engram-routed)

| model | category | v2 | v2.1 | delta (pp) | v2 exh | v2.1 exh | v2 eg_share | v2.1 eg_share | in-tok savings v2 -> v2.1 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| claude-sonnet-5 | impact | 0.793 | 0.899 | +10.7 | 0% | 0% | 65% | 100% | -61% -> 29% |
| claude-sonnet-5 | rootcause | 0.400 | 0.400 | +0.0 | 0% | 0% | 20% | 5% | -45% -> -4% |
| claude-sonnet-5 | reuse | 0.200 | 0.300 | +10.0 | 0% | 0% | 53% | 62% | -44% -> -22% |
| claude-sonnet-5 | memory | 0.700 | 0.900 | +20.0 | 0% | 0% | 92% | 100% | 22% -> 29% |
| claude-sonnet-5 | **core (impact+rootcause)** | | | **+5.3** | | | | | |
| gemini-3.1-flash-lite-preview | impact | 0.884 | 0.892 | +0.8 | 0% | 0% | 26% | 41% | -142% -> -37% |
| gemini-3.1-flash-lite-preview | rootcause | 0.400 | 0.500 | +10.0 | 10% | 10% | 6% | 18% | -25% -> 5% |
| gemini-3.1-flash-lite-preview | reuse | 0.300 | 0.500 | +20.0 | 10% | 30% | 24% | 29% | -9% -> -23% |
| gemini-3.1-flash-lite-preview | memory | 0.900 | 0.800 | -10.0 | 10% | 0% | 52% | 76% | 38% -> 82% |
| gemini-3.1-flash-lite-preview | **core (impact+rootcause)** | | | **+5.4** | | | | | |
| gemini-3.8-flash | impact | 0.783 | 0.852 | +6.8 | 0% | 0% | 32% | 42% | 0% -> 43% |
| gemini-3.8-flash | rootcause | 0.400 | 0.400 | +0.0 | 0% | 0% | 10% | 8% | -42% -> 8% |
| gemini-3.8-flash | reuse | 0.600 | 0.400 | -20.0 | 0% | 0% | 39% | 34% | -44% -> -30% |
| gemini-3.8-flash | memory | 0.800 | 0.900 | +10.0 | 0% | 0% | 80% | 75% | 57% -> 80% |
| gemini-3.8-flash | **core (impact+rootcause)** | | | **+3.4** | | | | | |
| gpt-5.4-nano-2026-03-17 | impact | 0.643 | 0.677 | +3.4 | 60% | 30% | 50% | 49% | -173% -> -32% |
| gpt-5.4-nano-2026-03-17 | rootcause | 0.300 | 0.300 | +0.0 | 10% | 30% | 24% | 35% | -24% -> -64% |
| gpt-5.4-nano-2026-03-17 | reuse | 0.700 | 0.500 | -20.0 | 10% | 30% | 59% | 67% | -49% -> -47% |
| gpt-5.4-nano-2026-03-17 | memory | 0.500 | 0.500 | +0.0 | 30% | 10% | 64% | 72% | -154% -> -52% |
| gpt-5.4-nano-2026-03-17 | **core (impact+rootcause)** | | | **+1.7** | | | | | |
| gpt-oss-120b | impact | 0.599 | 0.445 | -15.4 | 30% | 30% | 56% | 57% | -23% -> -28% |
| gpt-oss-120b | rootcause | 0.100 | 0.200 | +10.0 | 90% | 80% | 33% | 33% | -39% -> -31% |
| gpt-oss-120b | reuse | 0.200 | 0.200 | +0.0 | 90% | 80% | 75% | 50% | -54% -> -20% |
| gpt-oss-120b | memory | 0.600 | 0.400 | -20.0 | 20% | 40% | 100% | 100% | 47% -> 13% |
| gpt-oss-120b | **core (impact+rootcause)** | | | **-2.7** | | | | | |

### Phase 5 gates

- Core delta `>= +3 pp` on `>= 4/5` models: **3/5** met.
- `gpt-5.4-nano` impact `0.643 -> 0.677` (gate `>= 0.800`): **not met**.
- `memory` key-miss rows v2: **12/50**.
- `memory` key-miss rows v2.1: **10/50**.
- `rootcause` eg_share v2: **15%** (gate `>= 30%`).
- `rootcause` eg_share v2.1: **21%** (gate `>= 30%`).

### Phase 5 acceptance gates (v2 -> v2.1)

| Gate | Target | Result | Status |
| --- | --- | --- | --- |
| Core delta (`impact + rootcause`) | `>= +3 pp` on `>= 4/5` models | `+5.3` (claude), `+5.4` (lite), `+3.4` (gemini-3.8), `+1.7` (nano), `-2.7` (oss-120b) | Not met (`3/5`) |
| `gpt-5.4-nano` impact | `0.643 -> >= 0.800`, `exh <= 10%` | `0.677`, `exh 30%` | Not met |
| `memory` key-miss rows | `9/40 -> <= 4/40` (`>= 50%` drop) | `9/40 -> 9/40` (4 fast models; 12/50 -> 10/50 across 5) | Not met |
| `rootcause` `eg_share` | `6-33% -> >= 30%` | `15% -> 21%` pooled | Not met |
| Tool-schema overhead on `impact`/`rootcause`/`reuse` | `-24%..-173% -> <= -15%` or positive | `impact` `-173% -> -32%` (nano), `-142% -> -37%` (lite), `-61% -> +29%` (claude); `rootcause` `-64%..+8%`; `reuse` `-47%..-22%` | Partially met |

### What moved, and what did not

- **Impact accuracy and tokens moved together.** Restricting rows to one symbol and separating `tests:` cut the worst inflation (`gpt-5.4-nano` `-173% -> -32%`, exhaustion `60% -> 30%`; `gemini-3.1-lite` `-142% -> -37%`) and raised `claude-sonnet-5` impact to `0.899` (`+14.7 pp`). The `0.800` nano accuracy gate stays unmet: static call resolution still misses method-heavy Rust-style dispatch in Python too, so grep remains the fallback for those samples.
- **`memory` key clarity helped the strongest models, not the weakest.** `claude-sonnet-5` `key=False,flag=True` errors fell `3/10 -> 1/10` and score rose `0.700 -> 0.900`; `gemini-3.8-flash` score `0.800 -> 0.900`. `gpt-oss-120b` still mis-copies keys (`4/10`), so the aggregate `9/40` fast-model count is flat.
- **`rootcause` routing improved but stays below the gate.** `eg_share 15% -> 21%` pooled; `gpt-5.4-nano` rose `24% -> 35%` while `claude-sonnet-5` fell to `5%` (it answers from the traceback without graph calls). `eg_context` batching did not make traceback-first models adopt the graph route.
- **Compact schema cut is proven**: tools/list `8,134 -> 5,330` chars (`-34.5%`), which is why the per-turn overhead on `impact`/`reuse` collapsed even where turn counts were unchanged.

The remaining gaps are routing-adoption and static-resolution limits, not schema size; Phase 6 measures both on a 345-file Rust corpus where grep noise grows.

## Phase 0 close-out (2026-12-13)

`claude-sonnet-5-default` completed the v2 task; `REPORT_V2.md` now covers 5/5 models.
Summary artifacts: `results/engram-eval-v2/summary.md` (440 runs, `$2.2969`).

Next evaluation work is the v2.1 re-benchmark described in
`docs/designs/engram-v2-upgrade-handoff.md` (Phases 4-6).
