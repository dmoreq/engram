# Graph Optimization Ablation (`SCHEMA_VERSION = 23`) — `v21` vs `v22` vs `v23`

**Date:** `2026-12-18` | **Revisions:** `v21` (`91c474d`) -> `v22-A0` (`fbb6b66`) -> `v22-A1` (`slim.rs` guard) -> `v23` (Phase 1 + Phase 2 merged) | **Host:** `macOS-27.3-arm64`, `Python 3.14.5`, Rust `1.90+`

## TL;DR (Pass-Gate Scoreboard)

`SCHEMA_VERSION = 23` passes **all 7 pre-committed Pass Gates** across RQ1–RQ4 while holding `synth-200k` `eg arch` latency at `309.7 ms` `p95` (`125.8 MB` RSS) and `10/10` SHA-256 determinism.

| Metric | `v21` (`91c474d`) | `v22-A1` | `v23` | `v23` Gate | Status |
|---|---:|---:|---:|---:|---|
| RQ1: PPR `file_recall@5` (`n=20`) | `35.0%` | `25.0%` | **`40.0%`** | `>= 40.0%` | **PASS** |
| RQ1: PPR `sym_recall@10` (`n=20`) | `5.0%` | `5.0%` | **`15.0%`** | `>= 15.0%` | **PASS** |
| RQ1: `context --hops 2` `file_hit` (`n=20`) | `50.0%` | `45.0%` | **`50.0%`** | `>= 50.0%` parity | **PASS** |
| RQ2: `seeded_oracle_v1` Prec / Rec / FPR | — | `92.3%` / `80.0%` / `11.1%` | **`100%` / `100%` / `0.0%`** | `100% / 100% / 0%` | **PASS** |
| RQ2: 4-repo `cycles` Precision | — | `60.0%` | **`100.0%`** (`4/4`) | `>= 90.0%` | **PASS** |
| RQ2: 4-repo `slim` Strict / Lenient Prec | — | `36.8%` / `63.2%` | **`75.0%` / `93.8%`** | `>= 65% / >= 85%` | **PASS** |
| RQ3: `synth-200k` `eg arch` `p95` / RSS | — | `292.8 ms` / `126.5 MB` | **`309.7 ms` / `125.8 MB`** | `<= 320 ms` / `<= 140 MB` | **PASS** |
| RQ4: Track C `engram-arch` `god_module_real` | — | `37.5%` (`3/8`) | **`75.0%` (`6/8`)** | `>= 75.0%` (`6/8`) | **PASS** |

---

## 1. Architectural Changes (`v22 -> v23`)

1. **Visibility & Asset Isolation ([visibility.rs](../../../src/extract/fingerprint/visibility.rs), [paths.rs](../../../src/extract/paths.rs)):** Added `AST_FLAG_PUBLIC_VIS = 1 << 4` (`pub` excluding `pub(crate)`, `export`, non-underscore Python top-level) and `is_arch_code_file` (excluding `.svg`, `.html`, `.htm`, `.css`, `examples/`, `benches/`, `docs/`, `fixtures/`, `scripts/`).
2. **PPR & 2-Hop Localization ([ppr/graph.rs](../../../src/query/ppr/graph.rs), [ego.rs](../../../src/query/callgraph/ego.rs)):** Replaced flat FTS weights with BM25 rank decay (`1.5 / (1 + 0.35 * rank)`), added `Class/Struct <-> Method` containment/sibling edges, switched co-change mixing to a convex transition matrix `(1 - beta) * P_struct + beta * P_cochange`, and replaced raw `COUNT(*)` 2-hop SQL ranking with Adamic-Adar degree-damped scoring + `0.15` test penalty over `CsrGraph`.
3. **`eg arch` Precision & God-Modules ([slim.rs](../../../src/query/arch/slim.rs), [drspaces.rs](../../../src/query/arch/drspaces.rs), [arch.rs](../../../src/query/arch.rs)):** Gated `[single-impl]` to `impls == 1 && !is_public_vis`, exempted public library exports from `[test-only]`, added Entity-Affinity + satellite exemptions to `feature-envy`, added static `churn + 1` hotspot fallback when `.git` churn is `0`, and surfaced `largest files` (`>= 300` LOC) in `eg arch --focus slim` and `all`.

---

## 2. RQ1: Localization & Full-History Co-Change Sensitivity

Evaluated on `20` `rootcause` + `20` `impact` tasks ([graph-v23-benchmark.json](../../../bench/baselines/graph-v23-benchmark.json)) and `500`-commit `engram` history ([graph-v23-ppr-history.json](../../../bench/baselines/graph-v23-ppr-history.json)).

| Metric | `v21` (`91c474d`) | `v22-A1` (`beta=0.25`) | `v23` (`beta=0.25`) | Harvest Command |
|---|---:|---:|---:|---|
| PPR `file_recall@5` | `35.0%` | `25.0%` | **`40.0%`** | `EG_PPR_COCHANGE_BETA=0.25 eg symbols . --ranked --seed "<q>" --limit 20` |
| PPR `file_recall@10` | `35.0%` | `35.0%` | **`40.0%`** | `python3 -I tests/scripts/bench_graph_v22.py ...` |
| PPR `sym_recall@10` | `5.0%` | `5.0%` | **`15.0%`** | `python3 -I tests/scripts/bench_graph_v22.py ...` |
| PPR `file_mrr` | `0.1575` | `0.1517` | **`0.1825`** | `python3 -I tests/scripts/bench_graph_v22.py ...` |
| `context --hops 2` File Hit | `50.0%` | `45.0%` | **`50.0%`** | `eg context <test_sym> --hops 2` |
| `impact` Recall / F1 | `69.3%` / `76.9%` | `69.3%` / `76.9%` | `69.3%` / `76.9%` | `eg impact <target>` |

On `engram` (`500` commits), convex co-change mixing turns `beta` into a smooth, monotonic control knob (`beta = 0.0 -> 0.15 -> 0.25 -> 0.40 -> 0.60`: top-10 overlap `10.0 -> 9.6 -> 9.0 -> 8.8 -> 7.4` with `0 -> 2 -> 3 -> 3 -> 4/5` queries shifting ranks at `28.2–29.8 ms` median latency), fixing `v22`'s `9.8/10` saturation plateau.

---

## 3. RQ2: Architectural Precision (`v22-A0` vs `v22-A1` vs `v23`)

Source-verified audit across `engram`, `cattrs`, `clap`, and `zod` ([graph-v23-precision-audit.json](../../../bench/baselines/graph-v23-precision-audit.json)).

| Detector | `v22-A0` Strict | `v22-A1` Strict | `v23` Strict [Wilson 95%] | `v23` Lenient | Key Mechanism |
|---|---:|---:|---:|---:|---|
| `coupling` | `100.0%` | `100.0%` | **`100.0%`** `[67.6, 100.0]` (`8/8`) | `100.0%` | Clean production hubs |
| `cycles` | `60.0%` | `60.0%` | **`100.0%`** `[51.0, 100.0]` (`4/4`) | `100.0%` | `zod` `.svg`/`.html` FPs eliminated |
| `drspaces` | `33.3%` | `33.3%` | **`50.0%`** `[9.5, 90.5]` (`1/2`) | `100.0%` | `assets/*.svg` FP eliminated |
| `slim` | `18.8%` | `36.8%` | **`75.0%`** `[50.5, 89.8]` (`12/16`) | **`93.8%`** | `AST_FLAG_PUBLIC_VIS` + `impls==1` + `is_arch_code` |
| **Aggregate** | `46.9%` | `54.3%` | **`83.3%`** `[66.4, 92.7]` (`25/30`) | **`96.7%`** | `cattrs` `cut_loc` `178->23`; `zod` `10648->931` |

---

## 4. RQ3 & RQ4: Scaling (`synth-200k`) & Track C Live LLM (`$0.35` Spend)

- **RQ3 Scaling (`synth-200k`, `201,600` symbols):** `eg arch` `p50 = 272.1 ms`, `p95 = 309.7 ms`, Peak RSS `125.8 MB`; `context --hops 2` `p95 = 15.8 ms` (`35.9%` faster than `v21`'s `24.6 ms`); `10/10` determinism; `4,000 == 4,000` bytes CLI/MCP parity. Note: during concurrent background Track C execution, `bench_graph_v22.py` recorded `546.6 ms` `p95` for `symbols --ranked` on `synth-200k` (also inflating `v21` RQ1 `p95` `30.2 -> 76.7 ms`); an isolated quiet rerun (`n = 11`, warmup `3`) measured **`241.8 ms` `p50` / `256.2 ms` `p95`**, faster than `v22-A1` (`309.2 ms`).
- **RQ4 Track C (`engram-arch` on `v23`, `40` episodes, `$0.35` spend, [graph-v23-track-c.json](../../../bench/baselines/graph-v23-track-c.json)):**
  - `anthropic/claude-sonnet-5@default`: **`80.0%` (`16/20`)** (up from `75.0%` in `v22`), **`100%` (`4/4`)** on `god_module_real` (`2.60` tools vs `2.90` `baseline-fs`), **`100%` (`4/4`)** decoy rejection.
  - `google/gemini-3.1-flash-lite-preview`: **`65.0%` (`13/20`)**, **`100%` (`4/4`)** decoy rejection (up from `75%`), `3.05` mean tools (down from `3.40`).
  - **Pooled (`n = 40`):** `72.5%` (`29/40`) vs `v22` `engram-arch` `70.0%` (`+2.5 pp [-10.0, +15.0]`) and `v22` `baseline-fs` `65.0%` (`+7.5 pp [-7.5, +22.5]`, `W/T/L = 7/29/4`, exact McNemar `p = 0.5488`).
- **Remaining Failure Modes:** `cycle_real` slipped `5/8 -> 3/8` on `v23` (`tc_01` parse timeout on Claude, `tc_04` on Gemini) because `eg arch` defaults to `--level package` and collapses intra-package TypeScript cycles (`zod/packages/zod/src/v4/core/*`) unless `--level file` is requested. `tc_13_cattrs_seeded_feature_envy` still missed because `ext_sync.py` imports from two files (`fns.py` + `_compat.py`), diluting `top_c / total_ext`.

## Appendix: Reproduction Commands

```sh
cargo test --locked && cargo build --release
python3 -I tests/scripts/bench_graph_v22.py --eg-v22 target/release/eg --eg-v21 .tmp/eg-v21/target/release/eg --out bench/baselines/graph-v23-benchmark.json --runs 21 --warmup 3 --arm-label v23
bench/kaggle-eval/.venv/bin/python bench/kaggle-eval/scripts/track_c_arch_agentic.py --live --eg target/release/eg --arms engram-arch --results-prefix track_c_v23 --budget-cap 0.55 --min-remaining 0.12 --out bench/baselines/graph-v23-track-c.json
```
