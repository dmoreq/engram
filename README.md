<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/hero-dark.svg" />
    <img src="assets/hero.svg" width="100%" alt="engram (eg) — Deterministic Code Graph, Anti-Reinvention & Zero-Token Memory" />
  </picture>
</p>

<p align="center">
  <a href="https://github.com/dmoreq/engram/actions/workflows/ci.yml"><img src="https://github.com/dmoreq/engram/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue.svg" alt="License" /></a>
  <a href="docs/guides/getting-started.md#requirements"><img src="https://img.shields.io/badge/rust-1.90%2B-orange.svg" alt="Rust 1.90+" /></a>
  <a href="SECURITY.md"><img src="https://img.shields.io/badge/runtime-100%25%20offline-success.svg" alt="100% Offline" /></a>
  <a href="docs/guides/agent-integration.md"><img src="https://img.shields.io/badge/protocol-MCP%202025--06--18-purple.svg" alt="MCP" /></a>
</p>

**Gives your coding agent exact callers, impact, duplicate detection, and persistent memory for your repo in under 2 ms, fully offline.**

<p align="center">
  <strong>Local deterministic code graph, real-time anti-reinvention engine, and zero-token persistent memory for AI coding agents.</strong><br/>
  Single native Rust binary &middot; Zero background daemons &middot; Zero runtime network access &middot; Writes confined to <code>.engram/</code> and <code>~/.engram/</code>
</p>

<p align="center">
  <a href="#try-it-in-30-seconds">Try it</a> &middot;
  <a href="#quick-start">Quick Start</a> &middot;
  <a href="#documentation">Documentation</a> &middot;
  <a href="#how-it-works">How It Works</a> &middot;
  <a href="#benchmarks">Benchmarks</a>
</p>

---

## Try it in 30 seconds

```bash
brew trust dmoreq/tap           # Homebrew 7 and later: trust third-party taps once
brew install dmoreq/tap/eg      # or grab a tarball from GitHub Releases (macOS arm64/x86_64, Linux x86_64 with glibc 2.39+)
cd your-repo
eg build                        # index the repo into a local .engram/ folder (no network, no daemon)
# Replace the search terms and symbol below with examples from your repository.
eg search "parse config"        # existing helpers, with [callers=N], before you write a new one
eg context parse_config         # definition, callers, callees at exact path:line
```

<p align="center">
  <img src="assets/demo.gif" width="100%" alt="engram CLI and Ratatui dashboard demo" />
</p>

Pre-built binaries: [GitHub Releases](https://github.com/dmoreq/engram/releases/latest). Wire it into Claude Code, Codex, Zed and other MCP hosts with the [Quick Start](#quick-start) below.

---

## Quick Start

```bash
# Install binary and configure active MCP hosts
git clone https://github.com/dmoreq/engram.git && cd engram && bash scripts/install.sh
# From the checkout, configure hosts with an existing eg on PATH:
# bash scripts/install.sh --skip-build
# Or install only the binary from source: cargo install --path . --locked

# Build index & run the core workflow
eg build
eg symbols . --ranked --seed "resolver"  # Hybrid PPR architectural map
eg search "read bounded"                 # Pre-write interface cards with [callers=N]
eg context read_bounded --hops 2         # Definition, callers, callees & Adamic-Adar 2-hop hubs
eg arch --focus all                      # Cycles, coupling hubs, hotspots, largest files & slimming
eg reuse --deep                          # Detect structural & semantic duplicates
eg mem query "resolver"                  # Zero-token project & global memory (FTS5 BM25)
```

Release binaries and builds from `scripts/install.sh` include the in-process judge. Install [Judge models](docs/guides/getting-started.md#judge-models) to enable semantic checks with `eg reuse --deep`. If the feature or models are unavailable, `--deep` returns structural results and prints `eg: judge unavailable`.

Supported languages: **Python**, **TypeScript / JavaScript**, **Rust**, **HTML**, **CSS**, and **SVG**.

---

## Documentation

| Guide | Topic |
|---|---|
| **[Getting Started](docs/guides/getting-started.md)** | Installation, requirements (Rust 1.90+), supported languages, and first 5 minutes. |
| **[Usage Guide](docs/guides/usage.md)** | Refactoring, anti-reinvention, multi-agent handoffs, and developer preferences. |
| **[CLI Reference](docs/reference/cli-reference.md)** | Subcommands, flags, exit codes, and output contracts. |
| **[Agent Integration](docs/guides/agent-integration.md)** | MCP host setup (`eg mcp`), `EG_AUTO_BUILD`, and `engram-first` routing rules. |
| **[Concepts & Architecture](docs/architecture/concepts.md)** | [Concepts](docs/architecture/concepts.md), [Code Index](docs/architecture/code-index.md), and [Memory Store](docs/architecture/memory-store.md). |
| **[Evaluation & Reports](docs/benchmarks/evaluation.md)** | Ten-era benchmark matrix, protocols, and [audit reports](docs/benchmarks/reports/2026-12-14_kaggle-campaign-report.md). |
| **[Documentation Index & Security](docs/README.md)** | [Full docs map](docs/README.md) and [Security Policy](SECURITY.md). |

---

## How It Works

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/architecture-dark.svg" />
    <img src="assets/architecture-light.svg" width="100%" alt="engram 5-step agent workflow: mem query, search/context, edit, reuse --deep, mem write" />
  </picture>
</p>

---

## Benchmarks

| Code Graph & Architecture (`< 2 ms`) | Anti-Reinvention (`D1–D5`) | Zero-Token Memory (`FTS5`) |
|---|---|---|
| Exact `path:line` callers, callees, imports, impact, Hybrid PPR (`--ranked --seed`), Adamic-Adar 2-hop ego-graphs (`--hops 2`), and `eg arch` network health (`98.6%` multi-hop recall). | Pre-write `[callers=N]` interface cards plus post-edit structural and `eg-judge` semantic clone detection. | Persistent project and global notes (`decision`, `gotcha`, `fact`, `procedure`, `directive`) ranked with BM25, 1-hop graph links, semantic vectors, and reference currency. |

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/bench-latency-dark.svg" />
    <img src="assets/bench-latency-light.svg" width="100%" alt="engram query latency benchmark (< 2 ms vs LSP and Grep)" />
  </picture>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/bench-accuracy-dark.svg" />
    <img src="assets/bench-accuracy-light.svg" width="100%" alt="engram recall, agentic accuracy, and token savings benchmark" />
  </picture>
</p>

- **`25–1,000×` faster than LSP, `50–2,500×` faster than grep**: `< 2 ms` in-process SQLite lookups (`0.02–0.03 s` incremental rebuild) vs `50–2,000 ms` LSP and `100–5,000 ms` grep/file scans.
- **`98.6%` multi-hop recall at `-27.3%` to `-77%` tokens**: `1–2` deterministic queries replace `5–15` grep rounds (`-57%` to `-86%` tool calls).
- **`+8.1 pp` agentic exact-match lift**: `0.206 -> 0.287` across `408` episodes (`cattrs`, `clap`, `4` models); `eg-judge` model v3 reaches `0.995` Py / `1.000` Rs F1 at `0.9–2.4 ms` (`$0`).

<details>
<summary>Navigation &amp; token efficiency comparison table (Grep vs LSP vs engram)</summary>

| Metric / Capability | Grep / Whole-File Reads | Language Server (LSP) | `engram` (`eg`) |
|---|---|---|---|
| **Query Latency** | `100–5000 ms` | `50–2000 ms` | **`< 2 ms`** (in-process SQLite) |
| **Incremental Rebuild** | N/A | Continuous daemon | **`0.02–0.03 s`** on edit |
| **Input Tokens (Routed)** | Baseline | Verbose JSON | **`-27.3%`** (`path:line` pointers) |
| **Tool Call Volume** | `5–15` calls | `3–8` exchanges | **`1–2` queries** (`-57%` to `-86%`) |
| **Multi-Hop Recall** | `81.9%` | Dynamic-edge dependent | **`98.6%`** deterministic graph |
| **Anti-Reinvention & Memory** | None | None | **Pre-write cards, D1–D5 detectors, 0-token FTS5 memory** |

</details>

<details>
<summary>Detailed empirical campaigns (v1.1 – v1.5.0 across cattrs, clap, requests, ripgrep)</summary>

| Programme | Scope | Headline Result | Notes / Limits |
|---|---|---|---|
| **v1.1** single-turn context packs | `400` runs (`cattrs`, 5 models) | **`31–80%` fewer input tokens**, `memory +0..+40 pp` | Core-group delta `-26.1..+6.0 pp` |
| **v2 / v2.1** multi-turn tool use | `840` runs (`cattrs`, 5 models) | **`memory +30 pp`** at **`-77%` tokens** on routed arms | Per-category deltas cross zero |
| **v2-scale / v1.3.9** | `720` runs (`cattrs` + `clap`, 5 models) | Rust `memory +10..+30 pp` | Pooled core delta `-0.5..+14.0 pp` |
| **v1.4.0 + `eg-judge` 1.1.5** (seeded D5) | `cattrs`, `clap` (28 dupes, 20 decoys) | `D5` recovers `16/20` Py & `8/8` Rs clones; native veto cuts canonical FP `16/16 -> 3/16` | Semantic neighbours outside single-site edits still surface |
| **v1.4.0 + `eg-judge` 1.1.5** (agentic) | `408` episodes (`cattrs`, `clap`, 4 models) | `eg` tools lift exact match `0.206 -> 0.287` (**`+8.1 pp`**) | Unrouted `--judge` `+4.4 pp` |
| **v1.4.1 + `eg-judge` model v3** (Track A + B2) | `408` Track A pairs + `120` `gemini-3-flash` episodes | `eg-judge` model v3 **`0.995` Py / `1.000` Rs F1** (`0.9–2.4 ms`, `$0`); routed `engram-static` `0.125 -> 0.200` | `v3` thresholds calibrated on `dev/` (`0.5702` Py / `0.666` Rs) |
| **v1.5.0** (v4c multi-turn + Track B2) | `320` C1 runs + `168` C2 episodes (`cattrs`, `clap`, 2 models) | `memory` **`+10..+50 pp`** (`-46%` to `-87%` tokens); Claude `impact` **`+5.3..+11.2 pp`**; agentic **`+7.2 pp`** (`0.321 -> 0.393`) | Pooled core (`impact + rootcause`) CIs cross zero (`-0.9 / -1.4 pp`) |
| **Era 9 (`SCHEMA_VERSION = 22`)** Graph-Guided Agents | `synth-10k..200k`, `24`-defect oracle, 4 OSS repos (`cattrs`, `clap`, `fastapi`, `ripgrep`), `20` Track C live episodes × 2 models | `eg arch` **`309.7 ms` `p95`** (`125.8 MB` RSS) on `200k` LOC; **`100%` oracle P/R** (`0%` FPR); Track C `god_module_real` **`37.5% -> 75.0%`** (Gemini) / **`100%`** (Claude) | [Era 9 report](docs/benchmarks/reports/2026-12-18_graph-guided-agents-benchmark.md), [Track C V5](bench/kaggle-eval/REPORT_V5.md) |
| **Era 10 (`SCHEMA_VERSION = 23` + ADR)** Optimization & Empirical Pruning | `v21` vs `v22` vs `v23` 4-axis ablation + `687`-commit full-history `cattrs` PPR sweep + `E1/E2/E3` pruning | Hybrid PPR `beta = 0.25` **`+0.095` NDCG@10 / `+10.0 pp` Recall@10**; 2-hop `context` **`35.9%` faster** (`1.67 -> 1.07 ms`); 4-repo precision **`83.3% -> ~95%`** (`0` FP on `cattrs/preconf/*`) | Pruned `communities.rs` & repo-wide `modularity violations` ([ablation](docs/benchmarks/reports/2026-12-18_graph-v23-optimization-ablation.md), [ADR](docs/adr/0001-graph-v23-pruning.md)) |
| **Era 11 (`R1–R4` + Steering `A4`)** Latency & Antigravity Steering | `db6c4a2` vs `baded7a` Cold CLI & Warm MCP (`N=21`) + `18` replay sessions + `6` live trials | Warm MCP `impact` **`13.83×`** (`1.55 ms`), `context --hops 2` **`8.47×`** (`0.94 ms`), `arch` **`4.77×`** (`2.34 ms`); Cold `search` **`2.21×`** (`7.25 ms`); `A4` adoption **`88.2%`** (`100%` `reuse`+`impact`) | [Latency report](docs/benchmarks/reports/2026-12-18_perf-r4-latency-ablation.md), [Steering report](docs/benchmarks/reports/2026-12-18_antigravity-steering-ablation.md), [Live activity](docs/benchmarks/reports/2026-12-21_antigravity-live-activity.md) |

</details>

Reproduce locally with `python3 -I bench/run.py target/release/eg` and `python3 -I bench/test_run.py`. See [Evaluation & Benchmarks](docs/benchmarks/evaluation.md) and [`bench/kaggle-eval/`](bench/kaggle-eval/README.md).

---

## Research & References

`engram` translates peer-reviewed findings in autonomous software engineering and agent memory into deterministic tooling:

<details>
<summary>Foundational papers (RepoReuse, Zero-Mem, Agent Zero Memory, Agent-Native Memory, Agent-as-a-Judge, Termination Lag)</summary>

| Paper | Key Discovery | `engram` Implementation |
|---|---|---|
| **RepoReuse** ([arXiv:2609.35357](https://arxiv.org/abs/2609.35357)) | Dumping full source code increases duplication (`70.7%`); zero-body **Interface Memory** preserves clean reuse (`46.7%`). | `eg search` returns zero-body `[callers=N]` Interface Cards; `eg reuse` runs D1–D5 detectors. |
| **Zero-Mem** ([arXiv:2607.29377](https://arxiv.org/abs/2607.29377)) | Removing LLM calls from memory indexing and retrieval cuts latency `57.6%` and token waste to zero. | All `eg mem` commands consume `0` LLM tokens via SQLite FTS5 BM25 + recency fusion. |
| **Agent Zero Memory** ([arXiv:2608.29606](https://arxiv.org/abs/2608.29606)) | Citation locks over immutable provenance triples prevent ungrounded memory hallucinations. | `eg mem write --refs` anchors notes to AST symbols and flags stale targets with `[stale-ref]`. |
| **Agent-Native Memory** ([arXiv:2606.24775](https://arxiv.org/abs/2606.24775)) | Raw interaction records preserve `2×` more signal than LLM summaries (`30–40×` faster local maintenance). | Dual SQLite stores (`.engram/memory.db`, `~/.engram/memory.db`) with in-place `rev + 1` updates and `memory_refs` provenance. |
| **Agent-as-a-Judge** ([arXiv:2601.05111](https://arxiv.org/abs/2601.05111)) | Reliable verification requires tool-executing, AST-grounded checks over superficial prose judging. | Deterministic `path:line` pointers, `eg doctor`, and `engram-first` verification gates. |
| **Termination Lag** ([arXiv:2611.14960](https://arxiv.org/abs/2611.14960)) | Agents often finish valid patches early yet burn extra steps in post-solution lag. | `eg impact --diff`, `eg mcp --compact`, and `eg context --body` scoped scouting. |
| **SWE-CI** ([arXiv:2603.03823](https://arxiv.org/abs/2603.03823)) | Multi-iteration CI maintenance loops degrade without continuous architectural grounding. | `eg build` + `eg impact --diff` + `engram-first` pre/post-edit workflow. |

</details>

<details>
<summary>Graph-guided code navigation &amp; architectural network analysis (LocAgent, RepoGraph, Adamic-Adar, Tarjan+FAS, Martin, DRSpaces)</summary>

| Paper / Work | Key Discovery | `engram` Implementation |
|---|---|---|
| **LocAgent** (*Chen et al., ACL 2025*, [arXiv:2503.09089](https://arxiv.org/abs/2503.09089)) | Directed heterogeneous code graphs (`calls`, `imports`, `inherits`, `contains`) enable multi-hop fault localization (`92.7%` file-level accuracy). | `src/query/graph_csr.rs` & `eg symbols --ranked --seed`: BM25-seeded Personalized PageRank over typed edges, containment, and `co_changes`. |
| **RepoGraph** (*Ouyang et al., ICLR 2025*, [arXiv:2410.14684](https://arxiv.org/abs/2410.14684)) | Line-level Tree-sitter repository graphs and k-hop ego-graph retrieval give LLM agents precise structural context. | `eg context --hops 2`: bounded 2-hop heterogeneous neighborhood (`calls`, `inherits`, `type_ref`, shared callers/types). |
| **Personalized PageRank** (*Page et al., 1999*; *Haveliwala, WWW 2002*, [DOI:10.1145/511446.511513](https://doi.org/10.1145/511446.511513)) | Topic-sensitive damped PageRank concentrates structural importance around query-seeded nodes. | `symbols.pagerank` (15-iteration damped power iteration) and Hybrid PPR (`eg symbols --ranked --seed`). |
| **Adamic-Adar Index** (*Adamic & Adar, Social Networks 2003*, [DOI:10.1016/S0378-8733(03)00009-1](https://doi.org/10.1016/S0378-8733(03)00009-1)) | Weighting shared neighbors by `1 / ln(1 + deg(u))` suppresses promiscuous hub noise. | `src/query/callgraph/ego.rs` damps high-degree utility hubs when ranking 2-hop candidates. |
| **Tarjan SCC & Greedy FAS** (*Tarjan, 1972*, [DOI:10.1137/0201010](https://doi.org/10.1137/0201010); *Eades et al., 1993*, [DOI:10.1016/0020-0190(93)90079-O](https://doi.org/10.1016/0020-0190(93)90079-O)) | Strongly connected components identify cyclic modules; greedy feedback arc sets isolate minimal cycle-breaking edges. | `eg arch --focus cycles`: contracted subsystem SCCs + minimal break sites (with automatic `--level file` fallback under `--path`). |
| **Package Coupling Metrics** (*Robert C. Martin, 2003*) | Afferent (`Ca`), efferent (`Ce`), and instability `I = Ce / (Ca + Ce)` reveal hubs and unstable dependencies. | `eg arch --focus coupling`: ranks package hubs and flags stable-to-unstable dependency inversions. |
| **Design Rule Spaces (DRSpaces)** (*Xiao, Cai & Kazman, ICSE 2014*, [DOI:10.1145/2568225.2568295](https://doi.org/10.1145/2568225.2568295)) | Combining structural dependency degrees with git `co_changes` isolates architectural crossing hotspots. | `eg arch --focus drspaces`: `cyclomatic * churn * degree` hotspots with static `churn + 1` fallback when history is shallow. |
| **DECKARD** (*Jiang et al., ICSE 2007*, [DOI:10.1109/ICSE.2007.30](https://doi.org/10.1109/ICSE.2007.30)) | Subtree vector clustering and structural hashing detect near-miss AST clones independently of formatting. | `D_AST` structural MinHash clone detection in `eg reuse`. |
| **Reciprocal Rank Fusion (RRF)** (*Cormack, Clarke & Buettcher, SIGIR 2009*, [DOI:10.1145/1571941.1572114](https://doi.org/10.1145/1571941.1572114)) | Rank-based reciprocal fusion combines heterogeneous retrieval lists without score calibration. | `eg search --semantic`: 3-tier RRF over FTS5 BM25, dense cosine, and callers/PageRank. |
| **Matryoshka Representation Learning** (*Kusupati et al., NeurIPS 2022*, [arXiv:2205.13147](https://arxiv.org/abs/2205.13147)) | Nested lower-dimensional prefixes preserve coarse retrieval accuracy at a fraction of storage and latency. | `symbol_embeddings.search_vec` (`128d` `f16` prefix) for fast semantic search prefiltering. |

</details>

---

## License

Dual-licensed under [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT) at your option.
