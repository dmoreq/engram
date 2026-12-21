# <img src="../assets/icon.svg" width="32" height="32" valign="middle" alt="engram icon" /> Documentation Index

Welcome to the `engram` (`eg`) technical documentation, organized into four sections: **Guides**, **Reference**, **Architecture & ADRs**, and **Benchmarks & Evaluation**.

---

## Guides

Task-oriented tutorials and host setup instructions:

| Guide | Description |
|---|---|
| **[Getting Started](guides/getting-started.md)** | Installation, first 5 minutes with the 3 USPs, language coverage, and index reset. |
| **[Usage Guide](guides/usage.md)** | Engineering workflows: refactoring, anti-reinvention, multi-agent handoffs, and developer preferences. |
| **[Agent Integration](guides/agent-integration.md)** | MCP setup across coding agents, Antigravity UI Sidecar & steering hooks, and the `engram-first` routing policy. |

---

## Reference

Exact command syntax, flags, exit codes, and environment configuration:

| Reference | Description |
|---|---|
| **[CLI Reference](reference/cli-reference.md)** | Complete syntax, flags, environment variables, MCP contracts, and exit codes. |
| **[Agent Skill (`skills/engram-first/SKILL.md`)](../skills/engram-first/SKILL.md)** | Agent-facing prompt and 3-pillar routing instructions. |

---

## Architecture & ADRs

System internals, storage schemas, and Architecture Decision Records:

| Document | Description |
|---|---|
| **[Concepts](architecture/concepts.md)** | Symbols, call edges, confidence tiers, staleness detection, and static analysis limits. |
| **[Code Index](architecture/code-index.md)** | Storage layout, build lifecycle, in-process caches, pure-Rust git fast-paths, query engines, and exit codes. |
| **[Memory Store](architecture/memory-store.md)** | Note schema, revision chains, FTS5 retrieval scoring, reference currency, and confinement. |
| **[Judge Integration](architecture/judge-integration.md)** | In-process `engram-judge` (`--features judge`), `D5` embedding prefilter, deterministic veto, and `JudgeSession` lifecycle. |
| **[ADR 0001: Graph v23 Pruning](adr/0001-graph-v23-pruning.md)** | Empirical pruning of low-precision `arch` detectors and `cattrs` co-change PPR tuning (`beta = 0.25`). |

---

## Benchmarks & Evaluation

Empirical measurement eras, reproducible suites, and frozen JSON baselines:

| Document | Description |
|---|---|
| **[Evaluation](benchmarks/evaluation.md)** | Measurement eras: recall, token savings, latency, anti-reinvention, graph localization, and methodology limits. |
| **[Feature Value Evaluation](benchmarks/feature-value-evaluation.md)** | Post-release evaluation rubric, harvesting commands, and sunset criteria for agent-facing features. |
| **[Pointer Benchmark](../bench/README.md)** | Reproducible regression benchmark suite for static code navigation pointers. |
| **[Eval Harness Suites 1–3](../bench/eval-harness/README.md)** | Reproducible clone, field-scan, and agentic workflow harnesses (`suite1`–`suite3`). |
| **[Kaggle Benchmarks](../bench/kaggle-eval/README.md)** | Harness, task definitions, and reports for the public Kaggle evaluation runs. |
| **[Baselines Manifest](../bench/baselines/README.md)** | Inventory of frozen JSON baselines (`CI gates` vs `Snapshots`) and reproduction commands. |
| **[Feature Value Audit (2026-12-14)](benchmarks/reports/2026-12-14_feature-value-audit.md)** | Empirical audit of `engram` v1.4.0 feature value. |
| **[Kaggle Campaign Execution (2026-12-14)](benchmarks/reports/2026-12-14_kaggle-campaign-report.md)** | Execution record for Track A and Track B campaigns. |
| **[Graph-Guided Agents Benchmark (2026-12-18)](benchmarks/reports/2026-12-18_graph-guided-agents-benchmark.md)** | Era 9 (`SCHEMA_VERSION = 22`) scaling, oracle accuracy, and agentic localization benchmark. |
| **[Graph v23 Optimization Ablation (2026-12-18)](benchmarks/reports/2026-12-18_graph-v23-optimization-ablation.md)** | Era 10 (`v21` vs `v22` vs `v23`) 4-axis ablation across `eg arch`, PPR, and 2-hop ego-graphs. |
| **[Era 11 R1–R4 Latency Ablation (2026-12-18)](benchmarks/reports/2026-12-18_perf-r4-latency-ablation.md)** | Head-to-head `db6c4a2` vs `baded7a` Cold CLI and Warm MCP latency (`13.83x` `impact`, `8.47x` `context`). |
| **[Era 11 Antigravity Steering Ablation (2026-12-18)](benchmarks/reports/2026-12-18_antigravity-steering-ablation.md)** | `A0`–`A4` lifecycle steering ablation (`n=18` replay + `n=6` live trials, `88.2%` adoption). |
| **[Antigravity Live Activity (2026-12-21)](benchmarks/reports/2026-12-21_antigravity-live-activity.md)** | Post-`A4` production telemetry (`115` sessions, `3,049` calls): `85.0%` code adoption, `97.1%` `reuse`/`impact`, `23.6 ms` `p50`. |

---

## Governance & Releases

- **[Changelog](../CHANGELOG.md)** (`v1.4+`) & **[Changelog Archive (`v0.1`–`v1.3`)](releases/CHANGELOG-1.0-1.3.md)**
- **[Security Policy](../SECURITY.md)**: Vulnerability disclosure, sandbox confinement, and privacy model.
- **[Contributing](../CONTRIBUTING.md)**: Development setup, MSRV 1.90 requirements, and verification gates.
- **[Code of Conduct](../CODE_OF_CONDUCT.md)**: Community standards and participation guidelines.
