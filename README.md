<p align="center">
  <img src="assets/hero.svg" width="100%" alt="engram (eg) — Deterministic Code Graph, Anti-Reinvention & Zero-Token Memory" />
</p>

[![CI](https://github.com/dmoreq/engram/actions/workflows/ci.yml/badge.svg)](https://github.com/dmoreq/engram/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue.svg)](#license)
[![Rust 1.90+](https://img.shields.io/badge/rust-1.90%2B-orange.svg)](docs/getting-started.md#requirements)
[![Offline](https://img.shields.io/badge/runtime-100%25%20offline-success.svg)](#security-and-confinement)
[![MCP](https://img.shields.io/badge/protocol-MCP%202025--06--18-purple.svg)](docs/agent-integration.md)

Local deterministic code graph, real-time anti-reinvention engine, and zero-token persistent memory for AI coding agents.

Single native binary. Zero background daemons. Zero runtime network access. Zero writes outside `.engram/`.

---

## The 3 Core USPs

```text
+-----------------------------------------------------------------------------------+
|                                    engram (eg)                                    |
| Single native binary | 0 daemons | 0 network requests | Strict .engram/           |
+-----------------------------------------------------------------------------------+
        |                                    |                                    |
        v                                    v                                    v
+-----------------------+  +-----------------------------------+  +-----------------------+
|        USP 1          |  |               USP 2               |  |         USP 3         |
|  Deterministic Graph  |  |      Anti-Reinvention Engine      |  |  Zero-Token Layered   |
|      Navigation       |  |   (arXiv:2609.35357 RepoReuse)    |  |        Memory         |
|                       |  |                                   |  | (arXiv:2607.29377)    |
| • < 2ms query latency |  | • Pre-write: eg search interface  |  |                       |
| • 0.02s rebuild       |  |   cards with [callers=N]          |  | • 0 LLM tokens tax    |
| • -27.3% input tokens (routed) |  | • Post-edit: instant build hints  |  | • Local: repo context |
| • 98.6% recall        |  | • Structural detector (Cdup >= 80%)|  | • Global: dev profile |
+-----------------------+  +-----------------------------------+  +-----------------------+
```

### 1. Sub-2ms Deterministic Code Navigation (Zero Daemon, Zero Token Waste)
Large Language Models waste context windows dumping whole source files to find call sites. `eg` parses Python, TypeScript, JavaScript, Rust, HTML, CSS, and SVG into a local SQLite AST graph:
- **Sub-2ms query latency** across multi-thousand file codebases.
- **0.02s–0.03s incremental rebuilds** via content-addressed AST hashing.
- **Empirical impact**: **98.6% recall** (vs 81.9% grep-only), **-27.3% input tokens**, and **-57% to -86% tool calls**.
- **Deterministic pointers**: `path:line qualname` outputs allow agents to inspect exact slices instead of burning tokens on file scans.

### 2. Real-Time Anti-Reinvention Engine (Prevents Duplicate Code & Exploration Collapse)
Unguided AI coding agents duplicate existing logic at alarming rates (up to 50.8% duplicate code by Turn 5 under multi-turn benchmarks, as documented in RepoReuse, [arXiv:2609.35357](https://arxiv.org/abs/2609.35357)). Furthermore, RepoReuse proved the **Historical Memory Paradox**: dumping full source code into the agent's context window increases duplicate logic ($C_{dup}$ jumps to 70.7%–94.7%) because models copy-paste instead of importing. Conversely, providing structured **Interface Memory** (signatures, types, and caller counts) maintains clean reuse and minimizes duplication ($C_{dup} = 46.7\%$). `eg` provides two-moment protection:
- **Pre-write Discovery**: `eg search` returns zero-body Concise Interface Cards ranked by `BM25 + log(1 + callers)` to surface canonical functions before agents author new code, closing the exploration gap without context bloat.
- **Post-edit Defense**: Incremental `eg build` emits instant stderr hints (< 1ms), while `eg reuse` executes four structural detectors (D1–D4: $C_{dup}$ callee footprint $\ge 80\%$, interface token overlap $\ge 60\%$, raw client bypass, 1-caller wrappers) and optional `--judge` arbitration plus D5 semantic clone recall (`eg build --embed`).

### 3. Zero-Token Code-Anchored Project & Global Memory (Unified Single Binary)
External memory MCP servers introduce an expensive "Memory Tax" through prompt-injected summaries and LLM-based extractions. Furthermore, benchmark auditing by Zhou et al. ([arXiv:2606.24775](https://arxiv.org/abs/2606.24775)) proves that write-time LLM summarization causes irrecoverable information loss, while local deterministic maintenance sits on the Pareto efficiency frontier ($30\text{--}40\times$ faster than global LLM graph rebuilding). Based on Zero-Mem ([arXiv:2607.29377](https://arxiv.org/abs/2607.29377)) and Agent Zero Memory ([arXiv:2608.29606](https://arxiv.org/abs/2608.29606)), `eg` implements zero-token persistent memory:
- **0 LLM tokens consumed**: Pure SQLite FTS5 BM25 + deterministic recency/ref score fusion in sub-millisecond execution.
- **Provenance-Aware Triples & Citation Locks**: Notes anchor directly to AST symbols via `--refs`. Enforces Agent Zero Memory's citation-lock principle by checking references against the active code graph, badging invalid anchors with `[stale-ref]`, `[broken-ref]`, or `[modified-ref]`.
- **Layered storage**: Local `.engram/memory.db` for repository decisions, gotchas, and task handoffs; global `~/.engram/memory.db` (`--global`) for developer preferences and cross-project conventions.
- **Unicode-aware retrieval**: Unicode FTS5 indexing (`remove_diacritics 2`) makes unaccented queries (`bo nho`) match accented notes (`Bộ nhớ`).
- **Time, scope, and explanations**: `--since`/`--until` bound `created_at`; `--local` isolates the project store; `--explain` adds causal labels.
- **Unified binary**: Replaces separate memory servers (`ai-memory`) with a single toolchain.

---

## Workflow Comparison Matrix

| Metric / Capability | Grep / Whole-File Reads | Language Server Protocol (LSP) | `engram` (`eg`) |
|---|---|---|---|
| **Query Latency** | 100ms–5000ms | 50ms–2000ms (daemon startup) | **< 2ms** (in-process SQLite) |
| **Incremental Rebuild** | N/A (re-scans every time) | Continuous background indexing | **0.02s** on edit |
| **Token Consumption** | High (dumps whole files) | High (verbose JSON structures) | **-27.3% input tokens** (compact `path:line`) |
| **Tool Call Volume** | 5–15 calls per lookup | 3–8 protocol exchanges | **1–2 targeted queries** (-57% to -86%) |
| **Multi-Hop Recall** | 81.9% (text search misses) | Variable across dynamic edges | **98.6% deterministic graph** |
| **Anti-Reinvention** | None (silent duplicates) | None | **Pre-write cards + post-edit hints** |
| **Cross-Session Memory** | None (wiped on reset) | None | **Zero-token local + global memory** |
| **Runtime Overhead** | High CPU during search | Persistent background daemon | **Zero daemons, zero background threads** |

---

## 60-Second Quickstart

### Installation
Build from source and configure all active AI agents automatically:

```bash
git clone https://github.com/dmoreq/engram.git
cd engram
./install.sh
```

Or install binary only via Cargo:
```bash
cargo install --path . --locked
```

Confirm the installation:
```bash
eg --version
```

Agent hosts configured by the installer start `eg mcp` with `EG_AUTO_BUILD=1`,
so the first tool call in a repository without `.engram/index.db` builds the
index. `EG_AUTO_BUILD_MAX_FILES` (default `50000`) bounds that build; larger
trees keep the exit-1 answer. See [Agent Integration](docs/agent-integration.md).

### Quick Walkthrough

```bash
# 1. Build the local index
eg build

# 2. USP 2: Discover canonical interfaces before writing code
eg search "read bounded"
# Output: src/walk.rs:250 fn read_bounded(path: &Path) -> Result<Vec<u8>> [22L] [callers=8]

# 3. USP 1: Inspect surroundings and callers in sub-2ms
eg context read_bounded
eg callers read_bounded --depth 2

# 4. USP 2: Verify zero duplicate functions after edits
eg reuse
# Optional: append detector and reason codes to each candidate
eg reuse --explain

# 5. USP 3: Persist cross-project developer preferences (0 tokens)
eg mem write dev-profile --kind decision --global \
  --body "Preferred stack: Rust. Coding style: Minimalist. Reject unrequested dependencies."

# 6. USP 3: Persist a code-anchored repository decision
eg mem write resolver-strategy --kind decision \
  --body "Resolver maintains explicit confidence tiers. Ambiguous calls remain dst_id NULL." \
  --refs src/extract/resolve.rs
```

---

## Core Command Reference

The 9 core command surfaces cover complete code navigation, anti-reinvention, and memory workflows:

| Subcommand | Primary Purpose | Key Output / Behavior |
|---|---|---|
| `eg build` | Compile or incrementally update AST index | Rebuilds in ~0.02s; atomic swap |
| `eg callers <symbol>` | Find incoming callers (direct or transitive) | `path:line qualname [depth=N]` |
| `eg callees <symbol>` | Trace outgoing function calls | Resolved call targets by depth |
| `eg context <symbol> [--body] [--max-lines <N>]` | 1-call definition, callers, and callees | Consolidated symbol surroundings and optional bounded body |
| `eg impact <file> \| --diff [--staged] [--co-change]` | Identify callers of a file or git diff | File counts, diff signature/test/caller breakdown, and git co-change pairs |
| `eg imports <file>` | Outbound resolved imports for a file | Module import targets |
| `eg search <terms>` | BM25 + caller-weighted symbol discovery | Interface cards with `[NL]` and `[callers=N]` |
| `eg symbols <path>` | File/directory outline with signatures | `path:line kind qualname [NL]` (`signature` with `--outline`) |
| `eg reuse [paths...]` | Detect duplicate functions and wrappers | D1–D4 structural detectors + optional `--judge`/D5 semantic recall |

### Platform & Maintenance Commands

- `eg mem write|query|get|touch|delete|export|import|gc`: Zero-token project and global memory management (`--max-bytes`, JSONL export, and reject-on-conflict import).
- `eg doctor [--invalidate]`: Verify index integrity, staleness, or reset derived data.
- `eg stats [--path <dir>]`: Build-time summary of files, symbols, edges, and index bytes.
- `eg unresolved [--names] [--internal]`: Inspect where static resolution could not resolve call sites; `--internal` keeps only names present in the index.
- `eg usage [--global] [--quality]`: View latency distribution, raw and cache-weighted (`0.05x-0.10x`) token savings, and query success telemetry (local or machine-wide).
- `eg dashboard [--local] [--refresh-ms 5000] [--no-color]`: Interactive terminal dashboard (Telemetry, Anti-Reinvention, Memory).
- `eg-dashboard`: Convenience launcher for the terminal dashboard.
- `eg mcp [--compact]`: Start the Model Context Protocol stdio server (14 core tools by default, or 10 essential tools with `--compact`).

See the complete [CLI Reference](docs/cli-reference.md) for flag details and exit codes.

---

## Agent Integration (MCP)

`eg` integrates seamlessly with AI coding agents via the Model Context Protocol (MCP).

### 1-Click Host Configurations

#### Claude Desktop (`claude_desktop_config.json`)
```json
{
  "mcpServers": {
    "engram": {
      "command": "eg",
      "args": ["--root", "/absolute/path/to/repository", "mcp"]
    }
  }
}
```

#### Cursor (`.cursor/mcp.json`)
```json
{
  "mcpServers": {
    "engram": {
      "command": "eg",
      "args": ["--root", "${workspaceFolder}", "mcp"]
    }
  }
}
```

#### Antigravity / Gemini CLI (`antigravity.json`)
```json
{
  "mcpServers": {
    "engram": {
      "command": "eg",
      "args": ["--root", ".", "mcp"]
    }
  }
}
```

### Real-Time Performance & Telemetry Footer
Every MCP response includes a compact execution summary:
```text
eg: 1.2ms | 2 items | ~3.8k tokens saved vs file reads
```
Verify aggregate session savings at any time:
```bash
eg usage --quality
```

For complete agent routing instructions and the `engram-first` skill, see [Agent Integration](docs/agent-integration.md).

---

## Security and Confinement

- **Zero Runtime Network Access**: `eg` makes no network connections during operation.
- **Strict Filesystem Confinement**: All runtime writes and deletes are confined strictly to `.engram/` inside the target repository root, plus `~/.engram/` for global memory. `eg` never edits source files, git configuration, hooks, or agent settings.
- **Zero Background Daemons**: No background processes, file watchers, or persistent sockets. Every command runs synchronously and exits immediately.
- **Deterministic and Audited**: Zero `unsafe` Rust code in `src/` or `tests/`. Dependencies are pinned and strictly allowlisted.

See [Security Policy](SECURITY.md) for full audit parameters.

---

## Benchmarks & Empirical Evidence

All published comparisons use pinned public corpora and deterministic scoring. Numbers below are measured once per protocol and never pooled across protocols.

| Programme | Corpus | Models | Headline | Caveat |
|---|---|---|---|---|
| v1.1 single-turn context packs (400 runs) | `cattrs` | 5 | `31–80%` fewer input tokens, `$/pass` down, `memory` `+0..+40 pp` | `+15 pp` core-group target unmet (`-26.1..+6.0 pp`) |
| v2/v2.1 multi-turn tool use (840 runs) | `cattrs` | 5 | `memory +30 pp` at `77%` fewer input tokens on one model; routing, not tool presence, drives the token result | per-category deltas cross zero |
| v2-scale + v1.3.9 (720 runs) | `cattrs` + `clap` | 5 | Rust `memory +10..+30 pp`, `impact` within CI, Rust reuse scoring adapted | pooled core delta `-0.5..+14.0 pp`, CIs include zero |
| v1.4.0 + `eg-judge` 1.1.5 (seeded) | `cattrs`, `clap` | 3-family panel | D5 recall `16/20` Python and `8/8` Rust; the native veto removes canonical-pair false positives (`16/16` → `3/16`) without losing recall | semantic neighbours that are not single-site edits still pass (`16/16` Python decoy FP on the D5 path) |
| v1.4.0 + `eg-judge` 1.1.5 (agentic, `MAX_TURNS=8`) | `cattrs`, `clap` | 4 | `eg` tools lift exact match from `0.206` to `0.287` (`+8.1 pp [2.9, 14.0]`) | the `--judge` arm adds nothing at this scale (`+4.4 pp [-2.2, 11.0]`) |

`eg-judge` runs on-device at `$0` per call and roughly `5–7 ms` per pair on Apple M3 Metal; a hosted frontier LLM answers the same pair in `0.5–1.1 s` at a non-zero price. The on-device judge matches hosted models on recall but not on near-miss precision, which is why `eg` keeps a deterministic veto in front of it.

Reproduce locally with `python3 -I bench/run.py target/release/eg` and `python3 -I bench/test_run.py`; the Kaggle harness and every report live under [`bench/kaggle-eval/`](bench/kaggle-eval/README.md).

## Documentation

- [Getting Started](docs/getting-started.md): Installation and first 5 minutes.
- [Usage Guide](docs/usage.md): Developer workflows, anti-reinvention scenarios, and handoffs.
- [CLI Reference](docs/cli-reference.md): Full flag specifications, exit codes, and output contracts.
- [Agent Integration](docs/agent-integration.md): MCP setup and routing rules.
- [Concepts](docs/concepts.md): Graph data model, confidence tiers, and resolution boundaries.
- [Evaluation & Benchmarks](docs/evaluation.md): Seven measurement eras, protocols, and limits.
- [Feature Value Evaluation](docs/feature-value-evaluation.md): Post-release adoption rubric and sunset criteria.
- [Documentation Index](docs/README.md): Complete repository documentation map.

---

## Theoretical Foundations & Academic References

`engram` translates peer-reviewed discoveries in autonomous software engineering and agent systems into production-grade tooling:

| Paper & Citation | Key Discovery | How `engram` Realizes the Insight |
|---|---|---|
| **RepoReuse** ([arXiv:2609.35357](https://arxiv.org/abs/2609.35357))<br>*D. Ma et al., 2026* | Exploration gap ($\text{recall}_{\text{repo}}$ drops from 83.6% to 35.4%) and execution gap cause duplicate code in 50.8% of multi-turn tasks. Dumping source code into prompts increases duplication ($C_{dup} = 70.7\%$), while **Interface Memory** preserves clean reuse ($C_{dup} = 46.7\%$). | `eg search` provides zero-body Interface Cards ranked by caller popularity. `eg reuse` applies structural detectors ($C_{dup} \ge 80\%$) backed by an in-memory inverted posting index. |
| **Zero-Mem** ([arXiv:2607.29377](https://arxiv.org/abs/2607.29377))<br>*Y. Xiao et al., 2026* | Eliminating LLM calls from all memory operations (indexing, retrieval, conflict resolution) cuts latency by 57.6% and token waste to zero while outperforming prompt-based memory on benchmarks. | All `eg mem` operations consume **0 LLM tokens**. Hybrid retrieval combines SQLite FTS5 BM25, recency decay, and reference overlap. |
| **Agent Zero Memory** ([arXiv:2608.29606](https://arxiv.org/abs/2608.29606))<br>*M. Wu & P. Zhu, 2026* | Memory hallucinations stem from lossy summarization and ungrounded statements. Enforces immutable provenance triples $\pi(x)$ and **Citation-Locked Answers**. | `eg mem write --refs <symbols\|paths>` binds notes directly to AST entities. `eg mem query` cross-references the live code index to emit `[stale-ref]`, `[broken-ref]`, or `[modified-ref]` alerts. |
| **Agent-Native Memory Systems** ([arXiv:2606.24775](https://arxiv.org/abs/2606.24775))<br>*W. Zhou et al., 2026* | Benchmarking 12 memory systems shows raw interaction preservation preserves 2× more information than LLM summaries, and local deterministic maintenance sits on the Pareto frontier ($30\text{--}40\times$ faster than global LLM re-indexing). | Dual SQLite store (`.engram/memory.db`, `~/.engram/memory.db`) with content-hash deduplication, revision chains (`--supersedes`), and offline JSONL import/export. |
| **Agent-as-a-Judge** ([arXiv:2601.05111](https://arxiv.org/abs/2601.05111))<br>*R. You et al., 2026* | Passive LLM judges judge by superficial linguistic plausibility. Reliable verification requires tool-executing, AST-grounded agents. | Deterministic `path:line` pointers, `eg doctor` integrity checks, and the `engram-first` 3-pillar verification gate. |
| **Termination Lag** ([arXiv:2611.14960](https://arxiv.org/abs/2611.14960))<br>*M. Cim, B. Topcu, M. T. Kandemir, 2026* | Coding agents frequently produce a valid patch early yet burn extra steps, tokens, and compute in post-solution lag, risking regressions. | `eg impact --diff [--staged]` for targeted test scoping, `eg mcp --compact` + `Verify-Once-and-Stop` routing, and `eg context --body` + `[NL]` scouting. |

---

## License

Dual-licensed under either:
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.
