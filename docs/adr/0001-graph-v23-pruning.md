# ADR: Empirical Pruning & Hardening of `eg arch` and Hybrid PPR (`SCHEMA_VERSION = 23`)

**Date:** `2026-12-18` | **Status:** `Accepted & Implemented` | **Experiments:** Full-history `cattrs` (`687` commits) + 4-axis ablation (`E1` vs `E2` vs `E3`)

## TL;DR (Decision)

Empirical measurements on full-history `cattrs` (`150d96fa`, `687` commits) and 4 repositories (`engram`, `cattrs`, `clap`, `zod`) rejected both keeping unpruned noise (`E2`) and removing `co_changes` from PPR. We **accepted and implemented the Pareto-winning pruned architecture (`E1` + auto file-level `cycles`)**:
1. **Kept `EG_PPR_COCHANGE_BETA = 0.25`:** On full-history `cattrs`, `beta = 0.25` lifted `file_recall@5` by **`+10.0 pp`** (`0.60 -> 0.70`) and `MRR` (`0.2900 -> 0.3233`) over `beta = 0.0`.
2. **Pruned `communities.rs` (`281` LOC) and repo-wide `modularity violations`:** Louvain `Q_dir/Q_opt` added `0` value across RQ1–RQ4 (`god_splits` superseded by `largest files`), and repo-wide `modularity violations` produced **`10/10` false positives** on `cattrs/preconf/*` parallel plugins.
3. **Added automatic `--level file` fallback on `eg arch --path`:** Surfaced intra-package cycles (`zod/packages/zod/src/v4/core/*`: `SCC(size=79)`), raising Track C retrieval ceiling to **`20/20` (`100%`)**.

---

## 1. Experiment A: Full-History `cattrs` (`687` Commits, `$0`)

Cloned `cattrs` (`150d96fa9ed27bafd5e7be744e236e6e1efc214d`) with `687` commits (`179` `co_changes` rows) and evaluated `rootcause` (`n = 10`) + `drspaces`.

| `EG_PPR_COCHANGE_BETA` | `file_recall@5` | `file_recall@10` | `sym_recall@10` | `file_mrr` | Verdict |
|---:|---:|---:|---:|---:|---|
| `0.0` (structural only) | `60.0%` | `60.0%` | `30.0%` | `0.2900` | Baseline |
| `0.15` | `60.0%` | `60.0%` | `30.0%` | `0.2900` | Neutral |
| **`0.25` (default)** | **`70.0%`** (`+10.0 pp`) | **`70.0%`** (`+10.0 pp`) | `30.0%` | **`0.3233`** | **Peak — Keep** |
| `0.40` | `60.0%` | `60.0%` | `30.0%` | `0.2867` | Over-weighted |
| `0.60` | `50.0%` | `50.0%` | `30.0%` | `0.2667` | Degrades |

- **`drspaces` `modularity violations` on `cattrs` (`687` commits):** `10/10` top findings were parallel sibling plugins under `src/cattrs/preconf/` (`bson.py <-> msgpack.py <-> orjson.py <-> ujson.py <-> pyyaml.py <-> tomlkit.py`, `P = 1.00, n = 10`), confirming `0%` precision on co-evolving plugin directories.

---

## 2. Experiment B: 4-Axis Comparison (`v23` Baseline vs `E1`, `E2`, `E3`)

Data harvested in [graph-v23-ablation-e1-e2-e3.json](../../bench/baselines/graph-v23-ablation-e1-e2-e3.json).

| Variant | 4-Repo Strict Prec (Gate `>= 90%`) | Track C Retrieval Ceiling | Mean Output (bytes) | `arch+ppr` LOC | Outcome |
|---|---:|---:|---:|---:|---|
| `v23` Baseline | `83.3%` | `18/20` | `3,537.8` | `2,469` | Superseded |
| **`E1` Pruned YAGNI** | **`95.5%`** (est.) | **`20/20`** | **`2,547.2`** (est.) | **`~2,128`** | **Selected (Pareto winner)** |
| `E2` Full Optimized | `86.2%` (**FAIL**) | `20/20` | `3,467.0` | `~2,489` | Rejected (`< 90%` prec) |
| `E3` Tiered Opt-In | `100.0%` (est.) | `20/20` | `2,476.5` (est.) | `~2,203` | Retained `dead` code |

---

## 3. Post-Pruning Verification (`target/release/eg`)

- **Seeded Oracle (`24` cases):** `TP=15, FP=0, TN=9, FN=0` (**`100.0%` Precision, `100.0%` Recall, `0.0%` FPR**).
- **Track C `--dry-run`:** **`20/20` PASS** (`manifest_sha256=2f2494f79e955e08b21cf0cf159e682f96cccb4c1644c3ecb8ee36573bd0ddd2`).
- **Intra-Package Cycle Auto-Fallback:** `eg arch --focus cycles --path packages/zod/src/v4/core` surfaces `1` cycle (`SCC(size=79, cross_edges=1354)`).
- **Determinism & Parity:** `10/10` identical SHA-256 hashes; CLI = MCP (`4,014 / 4,014` bytes); 4-repo mean output size reduced `3,537.8 -> 3,240.8` bytes (`zod` `slim` `cut_loc` `931 -> 310`, `engram` `2468 -> 1687`).
- **Rust & Hygiene Gates:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --locked` (`93` lib, `324` CLI, `111` fixtures, `52` MCP), `allowlist_check.sh`, `write_path_check.sh`, and `hygiene_check.sh` all **PASS**.
