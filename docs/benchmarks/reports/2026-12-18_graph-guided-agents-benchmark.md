# Graph-Guided LLM Agents (`SCHEMA_VERSION = 22`) — Scientific Benchmark Report

**Date:** `2026-12-18` | **Baseline Binary (`v21`):** `91c474d` | **Evaluated Revision (`v22`):** `fbb6b66` (Arm `A0`) + controlled `slim.rs` guard (Arm `A1`) | **Host:** `macOS-27.3-arm64` (`arm64`), `Python 3.14.5`, Rust `1.90+`

## TL;DR (Executive Summary)

- **Scale & Determinism (RQ3):** Across `7` corpora up to `synth-200k` (`201,600` symbols, `192,000` edges), `eg arch` completes in **`254.3 ms` `p50` / `281.0 ms` `p95`** with **`125.0 MB` Peak RSS**, `context --hops 2` is **`35.9%` faster** than `v21` (`15.80 ms` vs `24.63 ms` at `201.6k`), `10/10` runs are SHA-256 byte-identical, and CLI/MCP `arch` bodies match `3,896 / 3,896` bytes.
- **Architectural Precision & `A0` vs `A1` Ablation (RQ2):** On the SHA-256 frozen `24`-case multi-language oracle, `eg arch` achieves **`92.3%` precision `[66.7, 98.6]`**, **`80.0%` recall `[54.8, 93.0]`**, and **`11.1%` FPR**. A 4-repo field audit (`engram`, `cattrs`, `clap`, `zod`) identified systemic `feature-envy` false positives on parent facades and stable utility hubs; a single controlled guard (Arm `A1`) lifted `slim` strict precision **`18.8% -> 36.8%`** (lenient **`50.0% -> 63.2%`**) and aggregate strict precision **`46.9% -> 54.3%`**.
- **Localization & Shallow-Clone Null (RQ1):** `eg impact` preserves exact `v21` parity (`69.3%` recall, `76.9%` F1, `0.0 pp` diff). Hybrid PPR `beta` sweeps on `cattrs`/`clap` show **`0.0 pp` delta** (`file_r10 = 35.0%`) because pinned corpus clones are `--depth 1` (`0` co-change edges); on full-history `engram` (`500` commits), `beta >= 0.15` shifts rankings on `1/5` queries (`9.8/10` overlap) at `27.3–29.7 ms` median latency.
- **Live Agentic Track C (RQ4, `120` episodes, `$0.95` spend):** `engram-arch` reaches **`70.0%` (`28/40`)** pooled accuracy vs `65.0%` (`26/40`) for both `baseline-fs` (`+5.0 pp [-12.5, +22.5]`, McNemar `p = 0.7744`) and `engram-nav`, hitting **`100%` (`8/8`)** on real hub detection and **`62.5%` (`5/8`)** on real cycles. On `claude-sonnet-5@default`, `engram-arch` cuts prompt tokens by **`15.2%`** (`4,738.6` vs `5,588.4`) and tool calls by **`12.1%`** (`2.55` vs `2.90`).

---

## 1. Experimental Setup & Pinned Corpora

All offline and agentic measurements use pinned repository commits and SHA-256 frozen manifests. Ground truth was authored independently using Python `ast`, regex import/use counters, line counts, and isolated seeded mutations—never from `eg` output.

| Corpus | Language | Pinned Commit / Size | Files (`prod`) | Symbols | Edges (`calls / imports / inherits / type_refs`) | Harvest Command |
|---|---|---|---:|---:|---|---|
| `cattrs` | Python | `150d96fa9ed2` (`depth=1`) | `126` (`54`) | `1,492` | `4,600` (`3068 / 961 / 57 / 514`) | `eg --no-journal stats` |
| `zod` | TypeScript | `4690a905c236` (`depth=1`) | `561` (`355`) | `4,340` | `10,150` (`7168 / 1081 / 684 / 1217`) | `eg --no-journal stats` |
| `engram` | Rust + TS/Py | `fbb6b6663671` (`500` commits) | `441` (`307`) | `4,558` | `13,725` (`9678 / 2301 / 21 / 1725`) | `eg --no-journal stats` |
| `clap` | Rust | `275db34ea9ac` (`depth=1`) | `345` (`194`) | `4,864` | `17,159` (`14274 / 1123 / 45 / 1717`) | `eg --no-journal stats` |
| `rxjs` | TypeScript | `60d632c3878d` (`depth=1`) | `1,084` | `5,340` | `7,778` (`5532 / 1669 / 47 / 530`) | `eg --no-journal stats` |
| `synth-85k` | Python | `make_synth_corpus.py --files 2025` | `2,025` | `85,050` | `81,000` (`81000 / 0 / 0 / 0`) | `eg --no-journal --root . stats` |
| `synth-200k` | Python | `make_synth_corpus.py --files 4800` | `4,800` | `201,600` | `192,000` (`192000 / 0 / 0 / 0`) | `eg --no-journal --root . stats` |

---

## 2. RQ1: Localization & Hybrid PPR (`v21` vs `v22`)

Evaluated across `20` `rootcause` tasks (`10` `cattrs`, `10` `clap`) and `20` `impact` tasks using [`tests/scripts/bench_graph_v22.py`](../../../tests/scripts/bench_graph_v22.py) (`eval_rq1`).

| Metric (`n = 20` tasks) | `v21` (`91c474d`) | `v22` (`beta=0.0`) | `v22` (`beta=0.25`) | `v22` (`beta=0.60`) | Paired Bootstrap 95% CI (`v22 - v21`) | Harvest Command |
|---|---:|---:|---:|---:|---|---|
| PPR `file_recall@5` | `35.0%` | `25.0%` | `25.0%` | `25.0%` | — | `eg symbols . --ranked --seed "<q>" --limit 20` |
| PPR `file_recall@10` | `35.0%` | `35.0%` | `35.0%` | `35.0%` | `0.0 pp [0.0, 0.0]` (`0/20/0`) | `EG_PPR_COCHANGE_BETA=0.25 eg symbols ...` |
| PPR `file_mrr` | `0.1575` | `0.1517` | `0.1517` | `0.1517` | `0.0 [0.0, 0.0]` (`0/20/0`) | `bench_graph_v22.py` |
| `context --hops 2` File Hit | `50.0%` | — | `45.0%` | — | `-5.0 pp [-15.0, 0.0]` (`0/19/1`) | `eg context <test_sym> --hops 2` |
| `context --hops 2` Sym Hit | `30.0%` | — | **`35.0%`** | — | `+5.0 pp` | `eg context <test_sym> --hops 2` |
| `impact` Recall / F1 | `69.3%` / `76.9%` | — | `69.3%` / `76.9%` | — | `0.0 pp [0.0, 0.0]` (`0/20/0`) | `eg impact <target>` |

- **Null Co-Change Explanation:** `cattrs` and `clap` corpus checkouts have `git rev-list --count HEAD = 1` (`depth=1`), yielding zero `co_changes` rows. On full-history `engram` (`500` commits, [`bench/baselines/graph-v22-ppr-history.json`](../../../bench/baselines/graph-v22-ppr-history.json)), `beta ∈ {0.15, 0.25, 0.40, 0.60}` produces a `9.8/10` top-10 overlap vs `beta = 0.0` (shifting rankings on `1/5` queries) at `27.3–29.7 ms` median latency.

---

## 3. RQ2: Architectural Precision, Seeded Oracle & `A0` vs `A1` Ablation

### 3.1 Seeded Multi-Language Oracle (`24` cases: `16` positives + `8` decoys)

Manifest: [`tests/fixtures/arch/seeded_oracle_v1.json`](../../../tests/fixtures/arch/seeded_oracle_v1.json) (`manifest_sha256=29f0be66bdce0c70498c87cf8f7759c8eac4b336a679c545938f698498e2f1a2`). Both `A0` and `A1` achieve **`TP=12, FP=1, TN=8, FN=3`**, yielding **Precision `92.3%` `[66.7, 98.6]`**, **Recall `80.0%` `[54.8, 93.0]`**, **F1 `85.7%`**, and **FPR `11.1%` `[2.0, 43.5]`** (Wilson 95% CI).

- **3 Expected `FN`s:** All 3 `drspaces_*_hotspot_pos` fixtures lack `.git` history in temp sandboxes, so `churn = 0` yields `score = max_cc * churn * deg = 0`.
- **1 Real `FP`:** `slim_ts_single_impl_decoy_exported` (`export interface PublicPort` in TypeScript) is still flagged `[single-impl]` because `AST_FLAG_ROOT_PUBLIC_EXPORT` is not set on TS `export interface` declarations.

### 3.2 4-Repo Field Precision Audit (`A0` vs Controlled `A1` Ablation)

Audited top findings across `engram`, `cattrs`, `clap`, and `zod` with source `file:line` verification in [`bench/baselines/graph-v22-precision-audit.json`](../../../bench/baselines/graph-v22-precision-audit.json).

- **Arm `A0` Systemic Flaw:** `feature-envy` flagged child modules calling a parent facade (`src/dashboard/tui/views/arch.rs -> views.rs`) and `8/10` TypeScript locale files (`zod/locales/*.ts -> core/util.ts`, `Ca=83, I=0.05`).
- **Arm `A1` Single-Variable Fix ([`src/query/arch/slim.rs`](../../../src/query/arch/slim.rs)):** Suppressed `FeatureEnvy` when the target file is either a parent facade (`mod.rs`/`index.ts`/`__init__.py` or `<dir>.rs` prefix) or a stable high-fan-in utility hub (`Ca >= 8 && I <= 0.25`).

| Detector | `A0` Strict Prec [Wilson 95%] | `A0` Lenient Prec | `A1` Strict Prec [Wilson 95%] | `A1` Lenient Prec | `A0 -> A1` Cut LOC (`engram / clap / zod`) |
|---|---:|---:|---:|---:|---|
| `coupling` | `100.0%` `[67.6, 100.0]` (`8/8`) | `100.0%` | `100.0%` `[67.6, 100.0]` (`8/8`) | `100.0%` | Unchanged |
| `cycles` | `60.0%` `[23.1, 88.2]` (`3/5`) | `60.0%` | `60.0%` `[23.1, 88.2]` (`3/5`) | `60.0%` | `zod` FPs are `.svg`/`.html` ID collisions |
| `drspaces` | `33.3%` `[6.2, 79.2]` (`1/3`) | `66.7%` | `33.3%` `[6.2, 79.2]` (`1/3`) | `66.7%` | `assets/*.svg` co-change FP |
| `slim` | `18.8%` `[6.6, 43.0]` (`3/16`) | `50.0%` | **`36.8%`** `[19.2, 59.0]` (`7/19`) | **`63.2%`** | `3281->2644` / `2451->1374` / `10648->4317` |
| **Aggregate** | `46.9%` `[30.9, 63.6]` (`15/32`) | `65.6%` | **`54.3%`** `[38.2, 69.5]` (`19/35`) | **`71.4%`** | Verified via `bench_graph_v22.py` |

---

## 4. RQ3: Scaling, Regression (`v21 -> v22`), Determinism & Parity

Measured with `1` cold start + `3` warmup + `N = 21` warm runs (`bench_graph_v22.py` on [`bench/baselines/graph-v22-benchmark-a1.json`](../../../bench/baselines/graph-v22-benchmark-a1.json)); Peak RSS measured per command via `/usr/bin/time -l`.

| Corpus | `v21` Cold Build (ms) | `v22` Cold Build (ms) | `v21` `context -h2` `p95` (ms) | `v22` `context -h2` `p95` (ms) | `v22` `arch` `p50` (ms) | `v22` `arch` `p95` (ms) | `v22` `arch` Peak RSS (MB) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `cattrs` (`1.5k`) | `132.8` | `116.9` | `42.9` | `40.8` | `18.2` | `19.7` | `7.9` |
| `zod` (`4.3k`) | `291.1` | `275.4` | `17.7` | `16.7` | `25.3` | `26.4` | `11.6` |
| `engram` (`4.6k`) | `522.8` | `696.4` | `18.1` | `19.5` | `28.4` | `30.9` | `12.7` |
| `clap` (`4.9k`) | `391.3` | `410.9` | `17.3` | `16.8` | `28.1` | `30.1` | `12.8` |
| `rxjs` (`5.3k`) | `395.8` | `415.1` | `15.0` | `14.8` | `25.8` | `27.3` | `13.6` |
| `synth-85k` (`85.1k`) | `1,158.9` | `1,254.6` | `19.2` | `15.2` | `114.2` | `117.8` | `66.8` |
| `synth-200k` (`201.6k`) | `3,154.6` | `3,137.9` | `24.6` | **`15.8`** | `254.3` | `281.0` | `125.0` |

![Latency Scaling Across Corpora](../assets/2026-12-18_graph-guided-agents-benchmark/latency-scaling.svg)

- **Determinism (`10/10`):** `eg arch` produced `1` unique SHA-256 hash across `10` consecutive runs on both `engram` and `cattrs`.
- **CLI vs MCP Parity:** Stripping the standard MCP telemetry/directive footer, CLI `eg arch` and MCP `tools/call arch` matched byte-for-byte (`3,896 == 3,896` bytes on `engram`).

---

## 5. RQ4: Live Agentic Track C (`120` Episodes, `$0.95` Spend)

Full breakdown lives in [`bench/kaggle-eval/REPORT_V5.md`](../../../bench/kaggle-eval/REPORT_V5.md) and [`bench/baselines/graph-v22-track-c.json`](../../../bench/baselines/graph-v22-track-c.json).

![Track C Pareto Frontier](../assets/2026-12-18_graph-guided-agents-benchmark/track-c-pareto.svg)

| Model | Arm (`n=20`) | Accuracy [Wilson 95%] | Decoy Reject | Mean Tools | Mean Prompt Tok | Delta vs `baseline-fs` [Bootstrap 95%] | Exact McNemar `p` |
|---|---|---:|---:|---:|---:|---|---:|
| `gemini-3.1-flash-lite` | `baseline-fs` | `50.0%` `[29.9, 70.1]` | `75.0%` | `3.55` | `7,169.9` | — | — |
| `gemini-3.1-flash-lite` | `engram-nav` | `60.0%` `[38.7, 78.1]` | `100.0%` | `3.55` | `7,892.6` | `+10.0 pp [-10.0, +30.0]` (`3/16/1`) | `0.6250` |
| `gemini-3.1-flash-lite` | `engram-arch` | **`65.0%`** `[43.3, 81.9]` | `75.0%` | **`3.40`** | `7,539.6` | `+15.0 pp [-10.0, +40.0]` (`5/13/2`) | `0.4531` |
| `claude-sonnet-5@default` | `baseline-fs` | **`80.0%`** `[58.4, 91.9]` | `100.0%` | `2.90` | `5,588.4` | — | — |
| `claude-sonnet-5@default` | `engram-nav` | `70.0%` `[48.1, 85.5]` | `100.0%` | `3.10` | `6,781.3` | `-10.0 pp [-25.0, +0.0]` (`0/18/2`) | `0.5000` |
| `claude-sonnet-5@default` | `engram-arch` | `75.0%` `[53.1, 88.8]` | **`100.0%`** | **`2.55`** | **`4,738.6`** | `-5.0 pp [-25.0, +15.0]` (`2/15/3`) | `1.0000` |

---

## 6. Threats to Validity & Next Engineering Backlog (`v23`)

1. **Internal Validity:** Track C sandboxes strip `.git` to avoid commit-history leakage, disabling `drspaces` co-change violations; Arm `A1`'s `Ca >= 8, I <= 0.25` guard suppressed `tc_13_cattrs_seeded_feature_envy` (`_compat.py`).
2. **External Validity:** `n = 20` tasks per model (`n = 40` pooled) yields wide confidence intervals (`[-12.5, +22.5]`). Results on `cattrs`, `clap`, `zod`, and `engram` may not generalize to dynamic reflection-heavy codebases (e.g., Java Spring, Django).
3. **Construct Validity (`v23` Backlog):** Three concrete `eg arch` gaps surfaced during this study: (a) `export interface` / `pub trait` `single-impl` FPs in TS/Rust, (b) `.svg`/`.html` asset IDs leaking into `cycles`/`drspaces`, and (c) lack of a file-level `file_loc` god-module leaderboard in `eg arch --focus slim`.

## Appendix: Exact Reproduction Commands

```sh
# RQ1-RQ3 offline benchmark (A1 vs v21)
python3 -I tests/scripts/bench_graph_v22.py \
  --eg-v22 target/release/eg --eg-v21 .tmp/eg-v21/target/release/eg \
  --out bench/baselines/graph-v22-benchmark-a1.json --runs 21 --warmup 3 --arm-label A1

# RQ4 Track C dry-run + live Kaggle proxy evaluation
python3 -I bench/kaggle-eval/scripts/track_c_arch_agentic.py --dry-run
bench/kaggle-eval/.venv/bin/python bench/kaggle-eval/scripts/track_c_arch_agentic.py --live \
  --eg target/release/eg --budget-cap 2.85 --min-remaining 0.12 \
  --out bench/baselines/graph-v22-track-c.json
```
