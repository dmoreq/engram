# <img src="../assets/icon.svg" width="32" height="32" valign="middle" alt="engram icon" /> Documentation Index

Welcome to the `engram` (`eg`) technical documentation.

`eg` is a consultative, offline code knowledge index, real-time anti-reinvention
engine, and zero-token persistent memory store for AI coding agents.

---

## User & Agent Guides

| Guide | Description |
|---|---|
| **[Getting Started](getting-started.md)** | Installation, first 5 minutes with the 3 USPs, language coverage, and index reset. |
| **[Usage Guide](usage.md)** | Task-oriented engineering workflows: refactoring, anti-reinvention, multi-agent handoffs, and developer preferences. |
| **[CLI Reference](cli-reference.md)** | Complete syntax, flags, exit codes, and output contracts for the core commands and memory operations. |
| **[Agent Integration](agent-integration.md)** | MCP setup for Claude Desktop, Cursor, Antigravity, and the `engram-first` agent routing policy. |
| **[Concepts](concepts.md)** | Symbols, call edges, confidence tiers, staleness detection, and static analysis limits. |

---

## Architecture

Current, maintained specifications of the shipping system:

| Document | Description |
|---|---|
| **[Code Index](architecture/code-index.md)** | Storage layout, build lifecycle, incremental fast path, query engines, and exit codes. |
| **[Memory Store](architecture/memory-store.md)** | Note schema, revision chains, FTS5 retrieval scoring, reference currency, and confinement. |
| **[Judge Integration](architecture/judge-integration.md)** | `eg-judge` NDJSON `serve` pipe, `D5` embedding prefilter, deterministic veto, and `ServeProcess` lifecycle. |

---

## Evaluation

| Document | Description |
|---|---|
| **[Evaluation](evaluation.md)** | Ten measurement eras: recall, token savings, latency, anti-reinvention, graph localization, and methodology limits. |
| **[Kaggle Benchmarks](https://github.com/dmoreq/engram/tree/main/bench/kaggle-eval)** | Harness, task definitions, and reports for the v1.1 / v2 / v3 public Kaggle runs. |
| **[Feature Value Evaluation](feature-value-evaluation.md)** | Post-release evaluation rubric, harvesting commands, and sunset criteria for agent-facing features. |
| **[Pointer Benchmark](../bench/README.md)** | Reproducible regression benchmark suite for static code navigation pointers. |
| **[Feature Value Audit (2026-12-14)](reports/feature-value-audit.md)** | Empirical audit of `engram` v1.4.0 feature value. |
| **[Kaggle Campaign Execution (2026-12-14)](reports/kaggle-campaign-report.md)** | Execution record for Track A and Track B campaigns. |
| **[Graph-Guided Agents Benchmark (2026-12-18)](reports/2026-12-18_graph-guided-agents-benchmark.md)** | Era 9 (`SCHEMA_VERSION = 22`) scaling, oracle accuracy, and agentic localization benchmark. |
| **[Graph v23 Optimization Ablation (2026-12-18)](reports/2026-12-18_graph-v23-optimization-ablation.md)** | Era 10 (`v21` vs `v22` vs `v23`) 4-axis ablation across `eg arch`, PPR, and 2-hop ego-graphs. |
| **[Graph v23 Empirical Pruning ADR (2026-12-18)](reports/2026-12-18_graph-v23-pruning-adr.md)** | ADR for `687`-commit `cattrs` co-change PPR tuning (`beta = 0.25`) and pruning low-precision `arch` detectors. |
| **[Track C Live Agentic Report V5](../bench/kaggle-eval/REPORT_V5.md)** | Live LLM evaluation across `gemini-3.1-flash-lite-preview` and `claude-sonnet-5@default`. |

---

## Policies & Releases

- **[Agent Skill (`skills/engram-first/SKILL.md`)](../skills/engram-first/SKILL.md)**: Agent-facing prompt and routing instructions.
- **[Changelog](../CHANGELOG.md)**: Release history, schema migrations, and breaking changes.
- **[Security Policy](../SECURITY.md)**: Vulnerability disclosure, sandbox confinement, and privacy model.
- **[Contributing](../CONTRIBUTING.md)**: Development setup, MSRV 1.90 requirements, and verification gates.
- **[Code of Conduct](../CODE_OF_CONDUCT.md)**: Community standards and participation guidelines.
