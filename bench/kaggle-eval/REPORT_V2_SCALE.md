# engram evaluation report (v2 scale: second repo, Rust)

Date: 2026-12-13. Task: `engram-eval-scale` (private Kaggle Benchmarks task, bundle `engram-eval-v2-scale-clap`).

## Question

Does the v2.1 surface (`--symbol`, `--split-tests`, 15-schema FTS, `key=` headers, 6-tool compact harness) still help when the corpus is a 345-file Rust workspace where `ripgrep` noise grows, and do the cattrs findings reproduce on a second repository with pooled confidence intervals?

## Method

| Item | Value |
| --- | --- |
| Corpus | `https://github.com/clap-rs/clap` @ `275db34ea9ac56b0f07bba784ab77a535bb492cc` (MIT OR Apache-2.0, 345 indexed `.rs` files, 4,864 symbols, 4,127 resolved edges) |
| Binary | Static Linux `eg 1.3.8` (`x86_64-unknown-linux-musl`, schema v15, built from `c382f19`), copied to `/tmp/eg-eval-bin` |
| Protocol | Structured JSON ReAct, `MAX_TURNS=10`, `MAX_OUTPUT_TOKENS=4096`, `reasoning="low"`; 6 advertised `eg_*` tools, `EG_TOOLS_DOC + ROUTING_DOC = 700` chars |
| Arms | `baseline-fs` (`grep_search`, `find_files`, `read_file`), `engram-routed` (+6 `eg_*` tools + `engram-first` routing) |
| Samples | 40 tasks: 10 `impact`, 10 `rootcause` (planted mutations with real `cargo test` failures), 10 `reuse` (zero-leakage, 2 null cases), 10 `memory` against 66 notes with 8 superseded chains |
| Isolation | Every run extracts a pristine corpus copy, rebuilds the index for mutated samples, uses an isolated `ENGRAM_GLOBAL_DIR`, and passes `--no-journal` |

### Task authoring and verification

| Category | Method | Evidence |
| --- | --- | --- |
| `impact` | 10 symbols (8 with 2–10 caller files, 2 leaves); callers counted from code references, not comments/strings | `rg -n '\.<name>\('` plus `git grep -l` cross-check with identical file sets; comment/string-stripped scan matched for all 8 call samples; leaf samples verified to have no external references |
| `rootcause` | 10 single-occurrence mutations in `clap_builder/src`, each tied to one deterministic test | Every baseline passed on the pinned corpus and every mutant failed the named test (e.g. `builder::range::test::from_range`: `Included(10)` vs `Included(9)`); the builder recaptures the failure excerpt in the bundle |
| `reuse` | 8 existing helpers + 2 verified-absent helpers; questions leak neither helper names nor file paths | Definitions recorded at `file:line` (e.g. `str_to_bool` at `clap_builder/src/util/str_to_bool.rs:12`); scripted leakage scan over every question |
| `memory` | 66 notes across `clap_lex`, parser, matches, builder, derive, completions, and error formatting; 8 superseded chains | Each note cites 1+ source `file:line` (122 checked); all 10 snippets executed against the pinned crate to confirm the expected verdict |

### Scoring adaptations for a Rust corpus

- `reuse` scoring switches to `text` mode (bundle meta `reuse_scoring: "text"`): the answer must name the canonical `reused_symbol` and its code text must call the expected bare name; Python `ast` parsing is not applied to Rust.
- The baseline memory arm reads a flat `docs/DECISIONS.md` rendered from the same notes (including superseded text, no active marker), so it can reason about staleness exactly like the routed arm.
- `build_v2_bundle.py --config` isolates the corpus, parts, notes, pack paths, and per-sample `CARGO_TARGET_DIR`; `summarize_runs_v2.py` accepts multiple roots and reports pooled cross-repo CIs.

### Local verification before remote runs

- `scripts/test_v2_scale_sandbox.py` → `test_v2_scale_sandbox: ALL PASSED` (security guards, 150-line read cap, graph tools on the Rust workspace, `eg_impact --symbol --split-tests`, `key=` memory rows, mutation applied, baseline arm rejects `eg_*`).
- 16-row local smoke on `gpt-5.4-nano` → 16/16 parsed, 0 tool/sandbox errors, `$0.0953`.

## Results

400 remote runs across 5 models, `$3.0499`. Delta = `engram-routed - baseline-fs`, paired by sample.

## anthropic/claude-sonnet-5@default

| category | n | base | engram | delta (pp) | 95% CI | W/T/L | in-tok base | in-tok eg | savings | turns (B/E) | eg_share | $/pass (B/E) | exh % (B/E) | parse err |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impact | 10 | 0.702 | 0.717 | +1.5 | [-21.5, +20.8] | 4/3/3 | 3438 | 4246 | -23% | 2.0/4.0 | 70% | $0.012/$0.016 | 0%/0% | 0% |
| rootcause | 10 | 0.200 | 0.100 | -10.0 | [-40.0, +20.0] | 1/7/2 | 15990 | 23299 | -46% | 7.0/5.5 | 31% | $0.139/$0.294 | 20%/10% | 0% |
| reuse | 10 | 0.900 | 0.800 | -10.0 | [-40.0, +20.0] | 1/7/2 | 9674 | 5856 | 39% | 4.0/3.0 | 67% | $0.021/$0.016 | 0%/0% | 5% |
| memory | 10 | 0.500 | 0.600 | +10.0 | [-30.0, +50.0] | 3/5/2 | 5895 | 3584 | 39% | 3.0/2.0 | 100% | $0.024/$0.013 | 0%/0% | 0% |

Core groups (impact + rootcause, n=20): mean delta -4.3 pp [-24.8, +15.3].

## google/gemini-3.1-flash-lite-preview

| category | n | base | engram | delta (pp) | 95% CI | W/T/L | in-tok base | in-tok eg | savings | turns (B/E) | eg_share | $/pass (B/E) | exh % (B/E) | parse err |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impact | 10 | 0.660 | 0.723 | +6.3 | [-1.2, +17.3] | 5/3/2 | 1624 | 3365 | -107% | 2.0/3.5 | 62% | $0.001/$0.003 | 0%/0% | 0% |
| rootcause | 10 | 0.100 | 0.200 | +10.0 | [-20.0, +40.0] | 2/7/1 | 22398 | 23160 | -3% | 10.0/9.0 | 22% | $0.101/$0.061 | 50%/40% | 0% |
| reuse | 10 | 0.600 | 0.600 | +0.0 | [-30.0, +30.0] | 1/8/1 | 22000 | 15959 | 27% | 6.5/8.5 | 32% | $0.016/$0.015 | 30%/40% | 0% |
| memory | 10 | 0.100 | 0.300 | +20.0 | [+0.0, +50.0] | 2/8/0 | 29215 | 5836 | 80% | 7.5/3.5 | 75% | $0.135/$0.019 | 20%/0% | 0% |

Core groups (impact + rootcause, n=20): mean delta +8.2 pp [-9.4, +26.0].

## google/gemini-3.8-flash

| category | n | base | engram | delta (pp) | 95% CI | W/T/L | in-tok base | in-tok eg | savings | turns (B/E) | eg_share | $/pass (B/E) | exh % (B/E) | parse err |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impact | 10 | 0.995 | 0.879 | -11.7 | [-32.1, +0.9] | 1/7/2 | 9514 | 6247 | 34% | 4.0/4.0 | 47% | $0.007/$0.006 | 0%/0% | 5% |
| rootcause | 10 | 0.300 | 0.200 | -10.0 | [-30.0, +0.0] | 0/9/1 | 10157 | 18861 | -86% | 4.5/4.0 | 0% | $0.022/$0.045 | 0%/20% | 30% |
| reuse | 10 | 0.400 | 0.600 | +20.0 | [-20.0, +60.0] | 3/6/1 | 4769 | 9747 | -104% | 2.5/5.0 | 37% | $0.009/$0.011 | 0%/0% | 50% |
| memory | 10 | 0.400 | 0.700 | +30.0 | [-10.0, +70.0] | 4/5/1 | 25547 | 7994 | 69% | 9.0/3.5 | 87% | $0.039/$0.008 | 30%/0% | 0% |

Core groups (impact + rootcause, n=20): mean delta -10.8 pp [-25.8, +0.2].

## openai/gpt-5.4-nano-2026-03-17

| category | n | base | engram | delta (pp) | 95% CI | W/T/L | in-tok base | in-tok eg | savings | turns (B/E) | eg_share | $/pass (B/E) | exh % (B/E) | parse err |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impact | 10 | 0.952 | 0.768 | -18.3 | [-38.9, -4.1] | 1/3/6 | 7362 | 15383 | -109% | 5.0/8.0 | 70% | $0.004/$0.006 | 0%/30% | 0% |
| rootcause | 10 | 0.200 | 0.200 | +0.0 | [-30.0, +30.0] | 1/8/1 | 22911 | 28934 | -26% | 11.0/10.5 | 52% | $0.033/$0.033 | 60%/50% | 5% |
| reuse | 10 | 0.700 | 0.300 | -40.0 | [-70.0, -10.0] | 0/6/4 | 27064 | 36238 | -34% | 11.0/11.0 | 74% | $0.012/$0.031 | 70%/80% | 0% |
| memory | 10 | 0.200 | 0.300 | +10.0 | [+0.0, +30.0] | 1/9/0 | 27297 | 5000 | 82% | 10.0/4.5 | 100% | $0.030/$0.007 | 40%/0% | 0% |

Core groups (impact + rootcause, n=20): mean delta -9.2 pp [-26.2, +7.7].

## openai/gpt-oss-120b

| category | n | base | engram | delta (pp) | 95% CI | W/T/L | in-tok base | in-tok eg | savings | turns (B/E) | eg_share | $/pass (B/E) | exh % (B/E) | parse err |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impact | 10 | 0.314 | 0.330 | +1.6 | [-16.3, +18.0] | 2/7/1 | 7311 | 6635 | 9% | 11.0/9.5 | 76% | $0.003/$0.002 | 90%/50% | 5% |
| rootcause | 10 | 0.100 | 0.000 | -10.0 | [-30.0, +0.0] | 0/9/1 | 8803 | 11180 | -27% | 11.0/11.0 | 18% | $0.009/n/a | 80%/60% | 10% |
| reuse | 10 | 0.200 | 0.400 | +20.0 | [+0.0, +50.0] | 2/8/0 | 10482 | 11151 | -6% | 11.0/11.0 | 80% | $0.006/$0.003 | 90%/90% | 0% |
| memory | 10 | 0.000 | 0.300 | +30.0 | [+0.0, +60.0] | 3/7/0 | 6529 | 4867 | 25% | 11.0/4.0 | 88% | n/a/$0.002 | 100%/30% | 5% |

Core groups (impact + rootcause, n=20): mean delta -4.2 pp [-18.2, +7.0].

## Pooled core across repos (impact + rootcause)

| model | n | mean delta (pp) | 95% CI |
| --- | --- | --- | --- |
| anthropic/claude-sonnet-5@default | 40 | +6.6 | [-6.7, +19.9] |
| google/gemini-3.1-flash-lite-preview | 40 | +5.5 | [-5.8, +17.1] |
| google/gemini-3.8-flash | 40 | -11.6 | [-21.6, -3.5] |
| openai/gpt-5.4-nano-2026-03-17 | 40 | -6.7 | [-18.9, +5.5] |
| openai/gpt-oss-120b | 40 | +5.7 | [-6.9, +18.5] |

### Findings

1. **`memory` reproduces and is the only consistent win on the Rust corpus.** `+10` to `+30 pp` on 4/5 models (`claude +10`, `lite +20`, `gemini-3.8 +30`, `nano +10`, `oss +30`), with `69%–82%` input-token savings on three models and exhaustion collapsing (`gpt-oss-120b 100% -> 30%`, `nano 40% -> 0%`). Searching 66 notes with `eg_mem_query` beats reading a 265-line flat `DECISIONS.md`; the `key=` header and active-revision ranking carry over from cattrs.
2. **`impact` does not transfer.** `-18.3 pp` (`nano`), `-11.7` (`gemini-3.8`), `+1.5` (`claude`), `+6.3` (`lite`), `+1.6` (`oss`). Rust member calls are mostly method calls (`self.no_binary_name(...)`, `.long_flag(...)`), which the static resolver does not bind: `eg callers <qualname>` returns 0 rows for them. `eg impact` under-reports, so agents still grep and read files. `--symbol`/`--split-tests` remove file-level noise but cannot invent an edge.
3. **`rootcause` stays hard.** `-10 pp` on three models, `0` on `nano`, `+10` on `lite`; `eg_share` is `18%–52%`. The planted defects sit in builder internals where the failing test plus source reading is often faster than graph traversal. The `eg_context` traceback-batch route was adopted at `0%` — models answered from `read_file`/`grep_search` instead.
4. **`reuse` is noisy under text scoring.** `-40 pp` (`nano`), `-10` (`claude`), `0` (`lite`), `+20` (`gemini-3.8`, `oss`). Short Rust answers often omit the call text the scorer requires, and the corpus tests harness-mediated helpers rather than a Python AST call graph.
5. **Pooled 2-repo core does not confirm the cattrs v2.1 gain.** `claude +6.6 pp [-6.7, +19.9]`, `lite +5.5`, `oss +5.7`, `nano -6.7`, `gemini-3.8 -11.6 [-21.6, -3.5]` (`n=40` core per model, `n=80` total). Three point estimates are positive, but only the negative one is statistically distinguishable from zero.
6. **Tool-schema overhead no longer dominates, but routing adoption does.** The routed arm spent `29%` of calls on `eg_search`, `15%` on `eg_mem_query`, `5%` on `eg_impact`, and `0%` on `eg_context`; `grep_search` remained `21%` of routed calls. Compactness (8,134 -> 5,330 chars) removed the v2 token penalty, but it cannot force agents onto the graph.

### Robustness

- 1 unknown tool name (`open_file`) in 1,475 dispatched calls (`0.07%`, baseline arm); routed arm `0/719`.
- Parse errors: `23/400` rows (`5.8%`), concentrated in `gemini-3.8-flash` `rootcause`/`reuse` (`30%`/`50%`); no sandbox crash, extraction error, or index rebuild failure occurred.
- Mutation workspaces rebuilt deterministically (`eg build` after each single-occurrence edit).

## Definition of Done (scale)

| Criterion | Status |
| --- | --- |
| Second corpus is 300–800 indexed source files, pinned, permissive license, not `engram` | Met: 345 `.rs` files, `275db34e`, MIT OR Apache-2.0 |
| 40 ground-truth tasks (10 per category) with verified `rootcause` mutations | Met: 10 mutations baseline-pass/mutant-fail; 66 notes with 8 superseded chains |
| `0%` sandbox/tool crashes with the real static binary | Met: routed arm `0/719` bad tool calls; baseline `1/756` (`open_file`); no sandbox crashes |
| Pooled 2-repo bootstrap 95% CIs (`n=80` total, `n=40` core per model) | Met: claude `+6.6 [-6.7, +19.9]`, lite `+5.5`, oss `+5.7`, nano `-6.7`, gemini-3.8 `-11.6 [-21.6, -3.5]` |

---

## v1.3.9 rerun

A `v1.3.9` (`2ba7b4c`) rerun of the same `clap` task re-measured four models (`google/gemini-3.1-flash-lite-preview`, `google/gemini-3.8-flash`, `openai/gpt-5.4-nano-2026-03-17`, `openai/gpt-oss-120b`). `anthropic/claude-sonnet-5@default` was **not** backfilled, so this run is a **4-model** scope, not a 5-model one; do not read the v1.3.9 rows as a drop-in replacement for the v1.3.8 table above.

Per-model summaries: `results/engram-eval-scale-v139/summary.md`. The qualitative findings reproduce: Rust `impact` stays weak because method-call edges remain unresolved, `rootcause` stays near zero with `eg_share` in the same `18%–52%` band, and per-category deltas still cross zero. The v1.3.9 build changes latency and the memory surface, not the static-resolution ceiling this corpus exposes.
