# Benchmark & Evaluation Baselines

Manifest of frozen JSON baselines, oracle fixtures, and field-scan snapshots under `bench/baselines/`. Raw baselines are excluded from crate packaging (`Cargo.toml` refuses `/bench/baselines/**`) and remain tracked here for regression verification and reproducible reporting.

| File | Era | Role | Description & Reproduction |
|---|---|---|---|
| `reuse-field-scan-20261114.json` | Era 2 | **CI gate** | Precision audit of field reuse scan; checked in CI via `python3 -I tests/scripts/reuse_field_run.py bench/baselines/reuse-field-scan-20261114.json --check`. |
| `memory-parity-oracle-v3-pre.json` | Era 2 | Snapshot | Pre-v2 Vietnamese/English FTS5 recall baseline (`5/10 = 0.500`). |
| `memory-parity-oracle-v3.json` | Era 2 | Snapshot | Post-v2 bilingual FTS5 recall (`10/10 = 1.000`); `python3 -I tests/scripts/mem_recall.py --eg target/release/eg --fixture tests/fixtures/memory/oracle-v3-vietnamese.json --threshold 1.0 --json bench/baselines/memory-parity-oracle-v3.json`. |
| `memory-parity-query-latency.json` | Era 2 | Snapshot | 5,000-note process-level `mem query` latency (`p50 = 19.22 ms`, `p95 = 20.48 ms`). |
| `memory-parity-scale.json` | Era 2 | Snapshot | 5,000-note `mem` import/repair scale benchmark. |
| `memory-parity-write-baseline.json` | Era 2 | Snapshot | 5,000-note `mem write` latency baseline (`p95 = 21.4 ms`). |
| `graph-v22-benchmark.json` | Era 9 | Snapshot | Schema v22 scaling (`10k–200k` LOC), determinism, and PPR/ego latency (`python3 -I tests/scripts/bench_graph_v22.py`). |
| `graph-v22-benchmark-a1.json` | Era 9 | Snapshot | Schema v22 benchmark with A1 slimming guardrails. |
| `graph-v22-ppr-history.json` | Era 9 | Snapshot | 500-commit `engram` Hybrid PPR `beta` sensitivity sweep. |
| `graph-v22-precision-audit.json` | Era 9 | Snapshot | 4-repo `eg arch` precision audit with `file:line` verification. |
| `graph-v22-track-c.json` | Era 9 | Snapshot | Track C live agentic evaluation (`REPORT_V5.md`, schema v22). |
| `graph-v23-ablation-e1-e2-e3.json` | Era 10 | Snapshot | E1/E2/E3 empirical detector pruning ablation (`0001-graph-v23-pruning.md`). |
| `graph-v23-benchmark.json` | Era 10 | Snapshot | Schema v23 scaling, PPR, and 2-hop ego latency (`bench_graph_v22.py`). |
| `graph-v23-ppr-history.json` | Era 10 | Snapshot | 687-commit `cattrs` full-history PPR `beta = 0.25` sweep. |
| `graph-v23-precision-audit.json` | Era 10 | Snapshot | Schema v23 4-repo `eg arch` precision audit (`~95%` precision). |
| `graph-v23-track-c.json` | Era 10 | Snapshot | Track C live agentic evaluation on schema v23. |
| `perf-r4-latency.json` | Era 11 | Snapshot | Head-to-head `db6c4a2` vs `baded7a` Cold CLI & Warm MCP latency (`python3 -I bench/perf_r4_latency.py --before-bin <db6c4a2-eg> --after-bin target/release/eg`). |
| `antigravity-steer-ablation.json` | Era 11 | Snapshot | Antigravity lifecycle steering ablation (`A0`–`A4` offline replay + controlled live trials). |

See [docs/benchmarks/evaluation.md](../../docs/benchmarks/evaluation.md) for the full era matrix.
