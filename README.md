<p align="center">
  <img src="assets/hero.svg" width="100%" alt="engram (eg) — Deterministic Code Graph, Anti-Reinvention & Zero-Token Memory" />
</p>

[![CI](https://github.com/dmoreq/engram/actions/workflows/ci.yml/badge.svg)](https://github.com/dmoreq/engram/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue.svg)](#license)
[![Rust 1.90+](https://img.shields.io/badge/rust-1.90%2B-orange.svg)](docs/getting-started.md#requirements)
[![Offline](https://img.shields.io/badge/runtime-100%25%20offline-success.svg)](SECURITY.md)
[![MCP](https://img.shields.io/badge/protocol-MCP%202025--06--18-purple.svg)](docs/agent-integration.md)

Local deterministic code graph, real-time anti-reinvention engine, and zero-token persistent memory for AI coding agents.
Single native Rust binary. Zero background daemons. Zero runtime network access. Zero writes outside `.engram/`.

---

## Benchmark Results

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/bench-efficiency-dark.svg" />
    <img src="assets/bench-efficiency-light.svg" width="100%" alt="engram benchmark results: query latency, multi-hop recall, agentic match, and token savings" />
  </picture>
</p>

### Navigation & Token Efficiency

| Metric / Capability | Grep / Whole-File Reads | Language Server (LSP) | `engram` (`eg`) |
|---|---|---|---|
| **Query Latency** | `100–5000 ms` | `50–2000 ms` | **`< 2 ms`** (in-process SQLite) |
| **Incremental Rebuild** | N/A | Continuous daemon | **`0.02–0.03 s`** on edit |
| **Input Tokens (Routed)** | Baseline | Verbose JSON | **`-27.3%`** (`path:line` pointers) |
| **Tool Call Volume** | `5–15` calls | `3–8` exchanges | **`1–2` queries** (`-57%` to `-86%`) |
| **Multi-Hop Recall** | `81.9%` | Dynamic-edge dependent | **`98.6%`** deterministic graph |
| **Anti-Reinvention & Memory** | None | None | **Pre-write cards, D1–D5 detectors, 0-token FTS5 memory** |

<details>
<summary>Detailed empirical campaigns (v1.1 – v1.4.1 across cattrs, clap, requests, ripgrep)</summary>

| Programme | Scope | Headline Result | Notes / Limits |
|---|---|---|---|
| **v1.1** single-turn context packs | `400` runs (`cattrs`, 5 models) | **`31–80%` fewer input tokens**, `memory +0..+40 pp` | Core-group delta `-26.1..+6.0 pp` |
| **v2 / v2.1** multi-turn tool use | `840` runs (`cattrs`, 5 models) | **`memory +30 pp`** at **`-77%` tokens** on routed arms | Per-category deltas cross zero |
| **v2-scale / v1.3.9** | `720` runs (`cattrs` + `clap`, 5 models) | Rust `memory +10..+30 pp` | Pooled core delta `-0.5..+14.0 pp` |
| **v1.4.0 + `eg-judge` v1.1.5** (seeded D5) | `cattrs`, `clap` (28 dupes, 20 decoys) | `D5` recovers `16/20` Py & `8/8` Rs clones; native veto cuts canonical FP `16/16 -> 3/16` | Semantic neighbours outside single-site edits still surface |
| **v1.4.0 + `eg-judge` v1.1.5** (agentic) | `408` episodes (`cattrs`, `clap`, 4 models) | `eg` tools lift exact match `0.206 -> 0.287` (**`+8.1 pp`**) | Unrouted `--judge` `+4.4 pp` |
| **v1.4.1 + `eg-judge` v3** (Track A + B2) | `408` Track A pairs + `120` `gemini-3-flash` episodes | `eg-judge` v3 **`0.995` Py / `1.000` Rs F1** (`0.9–2.4 ms`, `$0`); routed `engram-static` `0.125 -> 0.200` | `v3` thresholds calibrated on `dev/` (`0.5702` Py / `0.666` Rs) |

</details>

Reproduce locally with `python3 -I bench/run.py target/release/eg` and `python3 -I bench/test_run.py`. See [Evaluation & Benchmarks](docs/evaluation.md) and [`bench/kaggle-eval/`](bench/kaggle-eval/README.md).

---

## How It Works

```mermaid
flowchart LR
    T[Agent Task] --> M["1. eg mem query<br/>(0-token FTS5)"]
    M --> G["2. eg search / context<br/>(&lt; 2 ms SQLite graph)"]
    G --> E[3. Edit Code]
    E --> R["4. eg reuse --judge<br/>(D1-D5 + Metal INT8)"]
    R --> W["5. eg mem write<br/>(persist gotchas)"]
```

---

## Live Demo

<p align="center">
  <img src="assets/demo.gif" width="100%" alt="engram CLI and Ratatui dashboard demo" />
</p>

---

## Quick Start

```bash
# Install binary and configure active MCP hosts
git clone https://github.com/dmoreq/engram.git && cd engram && ./install.sh
# Or binary only: cargo install --path . --locked

# Build index & run core workflow
eg build
eg search "read bounded"          # Pre-write interface cards with [callers=N]
eg context read_bounded           # 1-call definition, callers, and callees (< 2ms)
eg reuse --judge                  # Detect structural & semantic duplicates
eg mem query "resolver"           # Zero-token project & global memory (FTS5 BM25)
```

---

## Documentation

- **[Getting Started](docs/getting-started.md)** — Installation, requirements (Rust 1.90+), supported languages (Python, TS/JS, Rust, HTML, CSS, SVG), and first 5 minutes.
- **[Usage Guide](docs/usage.md)** — Refactoring, anti-reinvention, multi-agent handoffs, and memory workflows.
- **[CLI Reference](docs/cli-reference.md)** — Complete subcommands, flags, exit codes, and output contracts.
- **[Agent Integration](docs/agent-integration.md)** — MCP host setup (`eg mcp`), `EG_AUTO_BUILD`, and `engram-first` routing rules.
- **[Concepts](docs/concepts.md)** — Graph data model, confidence tiers, and static resolution boundaries.
- **[Architecture](docs/architecture/code-index.md)** — [Code Index](docs/architecture/code-index.md) and [Memory Store](docs/architecture/memory-store.md) specifications.
- **[Evaluation & Benchmarks](docs/evaluation.md)** — Full seven-era benchmark matrix, protocols, and [reports](docs/reports/2026-12-14_kaggle-campaign-execution.md).
- **[Documentation Index](docs/README.md)** — Complete documentation map.
- **[Security Policy](SECURITY.md)** — Offline guarantees, `.engram/` confinement, and audit gates.

---

## License

Dual-licensed under [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT) at your option.
