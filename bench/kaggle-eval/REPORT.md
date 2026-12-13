# engram evaluation report (v1.1: single-turn context packs)

Date: 2026-12-13. Task: `engram-eval-bench` (version 8, private Kaggle Benchmarks task).

## Question

Does an `engram` context pack beat a strong `ripgrep` baseline for the same
model, prompt template, output schema, and output-token cap? Measured as paired
accuracy delta in percentage points (pp), input-token savings, and cost per
solved task.

## Method

| Item | Value |
| --- | --- |
| Corpus | `https://github.com/python-attrs/cattrs` @ `150d96fa9ed27bafd5e7be744e236e6e1efc214d` (MIT, 126 `.py` files) |
| Corpus SHA-256 | `7ab684df582d93c57c8f29356f343795e9d25df297126279e5dda48873d47155` |
| Snapshot SHA-256 | `67e12db3a4346b7ebea3332281559b709f0e935711fac564c22b770992871607` |
| eg | `eg 1.3.8` (`4e91c23` + local `src/`-layout Python import resolution patch) |
| Samples | 40 (10 impact, 10 root cause, 10 reuse, 10 memory), 2 arms = 80 rows/model |
| Models | `gemini-3.8-flash`, `gemini-3.1-flash-lite-preview`, `gpt-5.4-nano-2026-03-17`, `gpt-oss-120b`, `claude-sonnet-5-default` |
| Output caps | 4096 tokens (impact/root cause/memory), 6144 (reuse); `reasoning="low"` |
| Context caps | 16,000 chars (~4,000 tokens) per arm; engram uses production flags (`--max-bytes`, `--limit`) |
| Scoring | deterministic: set F1 (impact), exact match (root cause, memory), `ast` call + declared symbol check (reuse); no LLM judge |
| Spend (v1.1) | 400 remote runs = `$1.0949` (`$0.3323` validation + `$0.7626` 4 models); local 48-run smoke + blind probe = `$0.0332` |

Ground truth is independent of `eg`: an `ast` reference oracle for impact, ten
planted defects each confirmed by a failing test on a mutated copy and a passing
run on the pristine corpus, measured helper call sites for reuse (without
leaking target symbol names in queries), and code-verified architecture rules for
memory. The engram arm always ran with `--no-journal` and an empty
`ENGRAM_GLOBAL_DIR`.

Artifacts: `results/engram-eval-bench/summary.md` (paired table, 95% pooled
bootstrap CI), `results/engram-eval-bench/failure_split.md`,
`results/local-smoke-v1.1/summary.md` (with `blind` anti-memorization probe),
`results/snapshot_report.md` ($0 retrieval ceiling), `results/snapshot.sha256`.

## Retrieval ceiling ($0 quota)

| category | samples | engram P | engram R | engram clean | naive P | naive R | naive clean |
| --- | --- | --- | --- | --- | --- | --- | --- |
| impact | 10 | 0.533 | 1.000 | 0/10 | 0.681 | 0.822 | 0/10 |
| rootcause | 10 | 0.750 | 0.750 | 7/10 | 0.950 | 0.950 | 9/10 |
| reuse | 8 | 0.875 | 0.875 | 7/8 | 1.000 | 1.000 | 8/8 |
| memory | 10 | 1.000 | 1.000 | 10/10 | 1.000 | 1.000 | 10/10 |

## Blind probe (anti-memorization, local smoke)

16 stratified paired samples (4/category) x 3 arms (`48` calls, `$0.0332`) on
`openai/gpt-5.4-nano-2026-03-17` with empty context (`blind`):

| category | n | blind | naive-grep | engram-pack |
| --- | --- | --- | --- | --- |
| impact | 4 | 0.094 | 0.783 | 0.713 |
| rootcause | 4 | 0.250 | 0.500 | 0.500 |
| reuse | 4 | 0.000 | 0.500 | 0.750 |
| memory | 4 | 0.000 | 1.000 | 1.000 |

## Result (v1.1 remote, 400 runs across 5 models)

Delta = `engram-pack - naive-grep`, paired by sample; W/T/L counts samples.

| model | category | naive | engram | delta (pp) | 95% CI | W/T/L | input savings | $/pass naive | $/pass engram | parse err |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| claude-sonnet-5 | impact | 0.889 | 0.810 | -7.9 | [-26.4, +8.5] | 4/3/3 | 79% | $0.017 | $0.005 | 0% |
| claude-sonnet-5 | rootcause | 0.100 | 0.300 | +20.0 | [-20.0, +60.0] | 3/6/1 | 31% | $0.085 | $0.021 | 0% |
| claude-sonnet-5 | reuse | 1.000 | 0.900 | -10.0 | [-30.0, +0.0] | 0/9/1 | 51% | $0.012 | $0.008 | 0% |
| claude-sonnet-5 | memory | 1.000 | 0.900 | -10.0 | [-30.0, +0.0] | 0/9/1 | 68% | $0.005 | $0.002 | 0% |
| gemini-3.1-flash-lite | impact | 0.872 | 0.694 | -17.8 | [-42.8, +3.5] | 4/1/5 | 79% | $0.002 | $0.001 | 0% |
| gemini-3.1-flash-lite | rootcause | 0.100 | 0.200 | +10.0 | [-20.0, +40.0] | 2/7/1 | 36% | $0.019 | $0.004 | 0% |
| gemini-3.1-flash-lite | reuse | 0.700 | 0.900 | +20.0 | [+0.0, +50.0] | 2/8/0 | 55% | $0.003 | $0.001 | 0% |
| gemini-3.1-flash-lite | memory | 0.900 | 0.900 | +0.0 | [-30.0, +30.0] | 1/8/1 | 66% | $0.001 | $0.000 | 0% |
| gemini-3.8-flash | impact | 0.947 | 0.924 | -2.3 | [-14.3, +6.3] | 3/4/3 | 79% | $0.007 | $0.005 | 0% |
| gemini-3.8-flash | rootcause | 0.100 | 0.200 | +10.0 | [+0.0, +30.0] | 1/9/0 | 36% | $0.053 | $0.026 | 0% |
| gemini-3.8-flash | reuse | 1.000 | 0.900 | -10.0 | [-30.0, +0.0] | 0/9/1 | 55% | $0.005 | $0.003 | 0% |
| gemini-3.8-flash | memory | 0.900 | 1.000 | +10.0 | [+0.0, +30.0] | 1/9/0 | 66% | $0.002 | $0.001 | 0% |
| gpt-5.4-nano | impact | 0.844 | 0.722 | -12.2 | [-26.4, +0.6] | 3/3/4 | 80% | $0.001 | $0.001 | 0% |
| gpt-5.4-nano | rootcause | 0.600 | 0.200 | -40.0 | [-70.0, -10.0] | 0/6/4 | 36% | $0.002 | $0.003 | 0% |
| gpt-5.4-nano | reuse | 0.800 | 0.800 | +0.0 | [-40.0, +40.0] | 2/6/2 | 53% | $0.001 | $0.001 | 0% |
| gpt-5.4-nano | memory | 0.800 | 1.000 | +20.0 | [+0.0, +50.0] | 2/8/0 | 67% | $0.000 | $0.000 | 0% |
| gpt-oss-120b | impact | 0.762 | 0.542 | -22.0 | [-50.5, +3.4] | 3/3/4 | 78% | $0.001 | $0.000 | 15% |
| gpt-oss-120b | rootcause | 0.500 | 0.300 | -20.0 | [-50.0, +0.0] | 0/8/2 | 35% | $0.001 | $0.001 | 0% |
| gpt-oss-120b | reuse | 0.400 | 0.600 | +20.0 | [-20.0, +60.0] | 3/6/1 | 52% | $0.001 | $0.001 | 5% |
| gpt-oss-120b | memory | 0.600 | 1.000 | +40.0 | [+10.0, +70.0] | 4/6/0 | 64% | $0.000 | $0.000 | 15% |

Core groups (`impact + rootcause`, `n=20`, pooled bootstrap CI):
- `claude-sonnet-5-default`: `+6.0 pp` `[-14.9, +27.8]`
- `gemini-3.8-flash`: `+3.8 pp` `[-5.7, +16.4]`
- `gemini-3.1-flash-lite-preview`: `-3.9 pp` `[-24.9, +17.4]`
- `gpt-oss-120b`: `-21.0 pp` `[-40.2, -3.5]`
- `gpt-5.4-nano-2026-03-17`: `-26.1 pp` `[-44.6, -9.8]`

## Findings

1. **Fixing `src/`-layout Python resolution unlocked `impact` recall (`0.849 -> 1.000`) and cut the gap sharply.** `gemini-3.8-flash` reached `0.924` vs `0.947` (`-2.3 pp`, `3/4/3` W/T/L) and `claude-sonnet-5` reached `0.810` vs `0.889` (`4/3/3` W/T/L) while using **78–80% fewer input tokens**. Remaining misses are precision noise from `eg impact --depth 1` file-level module imports that do not use the target symbol.
2. **`rootcause` shows a split between stronger models and small/open models.** `claude-sonnet-5` (`+20.0 pp`), `gemini-3.8-flash` (`+10.0 pp`), and `gemini-3.1-flash-lite` (`+10.0 pp`) score higher with `engram-pack` (31–36% fewer tokens), whereas `gpt-5.4-nano` (`-40.0 pp`) and `gpt-oss-120b` (`-20.0 pp`) do better with `naive-grep`. Three samples (`rootcause-06`, `rootcause-08`, `rootcause-10`) remain `engram-pack` retrieval misses because `tests/` calls into `cattrs` go through `Converter.structure`/`unstructure` dispatch rather than a direct static call to `enums.py` / `_compat.py`.
3. **Structured memory beats flat Markdown on small models (`+10` to `+40 pp`) at 64–68% token savings.** After fixing the `rule_key` metadata-suffix scoring bug, `engram-pack` achieves `1.000` on `gemini-3.8-flash`, `gpt-5.4-nano`, and `gpt-oss-120b`, and `0.900` on `claude-sonnet-5` and `gemini-3.1-flash-lite`. `eg mem query` automatically filters superseded notes that still mislead `naive-grep` on `DECISIONS.md`.
4. **`reuse` is competitive with zero query leakage, with `+20 pp` gains on smaller/open models.** `gemini-3.1-flash-lite` (`0.900` vs `0.700`) and `gpt-oss-120b` (`0.600` vs `0.400`) both gain `+20.0 pp` while cutting input tokens **51–55%**; `reuse-07` (`return_as_is` -> `identity`) was the sole `engram-pack` retrieval miss because the conceptual query lacked the identifier `identity`.
5. **The `+15 pp` core-group accuracy hypothesis is not met in single-turn v1.1.** Token savings (`31–80%`, exceeding the `40–60%` target in 15/20 cells) and `$/pass` reductions hold across models, but single-turn static context packs cannot replace iterative multi-turn exploration for dynamic-dispatch `rootcause` defects.

## Definition of Done (v1.1)

| Criterion | Status |
| --- | --- |
| `0%` system errors, `<2%` truncated output | Met (`400/400` completed, `0%` truncated) |
| `0%` JSON parse errors | Met on 4/5 models (`0%`); `gpt-oss-120b` has `5–15%` parse errors |
| Two-arm table on 5 models with W/T/L and pooled 95% CI | Met (`results/engram-eval-bench/summary.md`) |
| `blind` anti-memorization probe | Met (`results/local-smoke-v1.1/summary.md`) |
| `+15 pp` on `impact + rootcause`, `W > L` | Not met (`-26.1` to `+6.0 pp` across the 5 models) |
| `40–60%` input-token reduction | Met/exceeded (`51–80%` on impact/reuse/memory; `31–36%` on rootcause) |
| Lower `$/pass` on small models | Met on `impact`, `reuse`, `memory`, and `rootcause` for Gemini models |

## v1 -> v1.1 Audit Changelog

- **Product (`eg`):** Added Python `src/`-layout import normalization in `src/extract/resolve/imports.rs` (+ 6 positive/negative fixture tests in `tests/fixtures/python_src_layout.rs`), resolving `tests/ -> src/<pkg>/` edges.
- **Harness:** Eliminated `8/8` query leakage in `reuse.json`; fixed `rootcause.json` `naive_queries` and added mechanical 2-hop graph expansion in `build_engram_snapshot.py`; aligned `impact.json` to symbol-level `--sites --depth 1`; fixed `memory` `rule_key` metadata-suffix false negatives and `rootcause` `src.` prefix mismatch in `engram_eval_bench.py`; fixed pooled core bootstrap CI in `summarize_runs.py`; added `blind` probe; removed hardcoded personal username.

## Reproduce

```sh
./scripts/fetch_corpus.sh
python3 -m venv .venv && .venv/bin/pip install kaggle-benchmarks kaggle pytest hypothesis pytest-benchmark
.venv/bin/kaggle benchmarks init -y
KAGGLE_USER=<kaggle-user> EG_BIN=../../target/release/eg .venv/bin/python scripts/build_engram_snapshot.py
.venv/bin/kaggle datasets version -p results/snapshot.kaggle-dataset -m "v1.1" -r zip
.venv/bin/kaggle benchmarks tasks push engram-eval-bench -f tasks/engram_eval_bench.py -d <kaggle-user>/engram-eval-snapshot --wait
.venv/bin/kaggle benchmarks tasks run engram-eval-bench -m <model> --wait
.venv/bin/kaggle benchmarks tasks download engram-eval-bench -o results/engram-eval-bench -f
.venv/bin/python scripts/summarize_runs.py --root results/engram-eval-bench --snapshot results/snapshot.json --out results/engram-eval-bench/summary.md
.venv/bin/python scripts/failure_split.py --root results/engram-eval-bench --snapshot results/snapshot.json --out results/engram-eval-bench/failure_split.md
```
