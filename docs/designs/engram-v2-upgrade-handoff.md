# Handoff: engram v2.1 Product, Compact Surface, and Multi-Turn Scale Upgrade

Date: `2026-12-13` | Base commit: `4e91c23` (`v1.3.8`)

Pre-existing uncommitted work in working tree (do not discard or fold into unrelated commits):
- Python `src/`-layout import resolution fix: `src/extract/resolve.rs`, `src/extract/resolve/imports.rs`, `tests/fixtures/python_src_layout.rs`, `tests/fixtures/main.rs`
- Kaggle evaluation harness & reports: `bench/kaggle-eval/`
- Evaluation plans: `docs/evalulate_plan.md`, `docs/eval-v2-multiturn-plan.md`

Execution contract: Execute Phases 0 through 6 sequentially without stopping between phases unless blocked by Kaggle quota, missing credentials, or an explicit decision gate (`kaggle b t publish`).

---

## 1. Problem & Empirical Baseline

```mermaid
sequenceDiagram
    participant Agent
    participant MCP as eg mcp --compact (10 tools)
    participant Diff as git diff
    participant Impact as eg_impact --diff

    Agent->>MCP: initialize (compact surface)
    MCP-->>Agent: 10 essential tools
    Agent->>Impact: scope changed symbols
    Impact->>Diff: extract modified spans
    Diff-->>Impact: changed qualnames
    Impact-->>Agent: affected files & test targets
```

```mermaid
flowchart LR
    V1[v1.3.8 Baseline] --> P1[Python src-layout fix]
    P1 --> P2[Compact MCP Surface: 10 tools]
    P2 --> P3[Kaggle v2.1 Multi-Turn Eval]
    P3 --> P4[Scale: clap 345 files]
```

From `bench/kaggle-eval/REPORT.md` (v1.1: 400 runs) and `bench/kaggle-eval/REPORT_V2.md` (v2: 320 remote runs across 4 models + 40 `engram-unrouted` ablation runs on `python-attrs/cattrs`, 126 `.py` files):

| Model (v2 multi-turn) | Core delta (`impact+rootcause`, n=20) | 95% CI | `memory` delta / in-tok savings | `impact+rc+reuse` savings | Exhausted (B -> E, /40) |
| --- | --- | --- | --- | --- | --- |
| `gpt-oss-120b` | `+10.2 pp` | `[-5.0, +26.1]` | `+60.0 pp` / `+47%` | `-23%` to `-54%` | `39 -> 23` |
| `gpt-5.4-nano-2026-03-17` | `+4.7 pp` | `[-13.5, +25.3]` | `-10.0 pp` / `-154%` | `-24%` to `-173%` | `4 -> 11` |
| `gemini-3.1-flash-lite-preview` | `+2.3 pp` | `[-15.0, +20.5]` | `+0.0 pp` / `+38%` | `-9%` to `-142%` | `2 -> 3` |
| `gemini-3.8-flash` | `-8.1 pp` | `[-28.1, +11.7]` | `-20.0 pp` / `+57%` | `0%` to `-44%` | `0 -> 0` |
| `claude-sonnet-5-default` | Deferred | — | — | — | — |

Four root causes diagnosed from the 320 runs:
1. **File-level `eg impact` noise**: `resolve_impact_target` (`src/query/impact.rs:92-101`) resolves a symbol via `symbol_defining_file` and discards symbol IDs, querying callers of the entire file. In v1.1, `impact` precision is `0.533`. In v2, `gpt-5.4-nano` wins `f1_files` (`0.734` vs `0.697`) but drops `f1_tests` (`0.552` vs `1.000`) because it exhausts the 10-turn cap filtering callers (`11/40` exhausted).
2. **Missing docstrings in `symbols_fts`**: `populate_symbols_fts` (`src/db/inserts.rs:216-236`) indexes only `qualname`, `name`, `file_path`, and `signature`. Conceptual `reuse` queries (`return_as_is` -> `identity`) miss when identifier tokens differ from prose terms.
3. **Multi-turn schema overhead + `memory` key drift**: `engram-routed` injects 13 tool specs + routing rules every turn, inflating cumulative `inputTokens` by `+24%` to `+173%` on `impact`/`rootcause`/`reuse`. On `memory`, `9/40` `engram-routed` runs return `flag=True, key=False` (including both `gemini-3.8-flash` misses `memory-09`/`memory-10`). On `rootcause`, `eg_share` is only `6–33%`.
4. **Benchmark scale & observability gaps**: `claude-sonnet-5-default` was deferred on quota (`refillAt 2026-12-13T04:56:30Z`, now passed); `.run.json` lacks per-turn tool sequence traces; `cattrs` (`126` `.py` files) lets `grep_search` hit `0.85–0.94` on strong models, leaving `n=20` core 95% CIs wide.

---

## 2. Non-Negotiable Invariants & Constraints

Per `AGENTS.md`:
- **Local-First & Zero Network**: Zero network access, zero sockets, zero daemons, zero file watchers, zero Git hooks, zero runtime Python dependencies in `eg`.
- **Rust Hygiene**: MSRV `1.90` (`edition = "2021"`), zero `unsafe` in `src/` or `tests/`, target `200–500` LOC per `.rs` file.
- **Clean-Break Schema Evolution**: Bumping `schema/index.sql` (`SCHEMA_VERSION` `14 -> 15`) must exit `5` on skew (`PRAGMA user_version != SCHEMA_VERSION`) with zero in-place migration or legacy adapters.
- **Write Confinement**: Filesystem writes/deletes live only in `src/db.rs`, `src/doctor.rs`, `src/journal.rs`, `src/build.rs`, and `src/db/memory_store.rs`. `src/` must never mention agent-config tokens (`tests/scripts/write_path_check.sh`).
- **Cross-Surface Sync Gate**: Any CLI/MCP/output change updates `src/cli.rs`, `src/service/tools.rs`, `src/service/args.rs`, `src/service/run.rs`, `skills/engram-first/SKILL.md`, `docs/cli-reference.md`, `docs/usage.md`, `docs/agent-integration.md`, and `tests/` in the same commit.
- **Public-Release & Benchmark Hygiene**: Zero private paths or usernames (`tests/scripts/hygiene_check.sh`). Never run `kaggle b t publish` without owner confirmation. Isolate `ENGRAM_GLOBAL_DIR` and pass `--no-journal` in all tests and benchmarks.

---

## 3. Phases (0 through 6)

### Phase 0 — Freeze v2 Baseline (`claude-sonnet-5-default`)

- **Objective**: Complete the 5th model on the existing `engram-eval-v2` (v2) task before editing `eg` or the harness.
- **Commands**:
  ```sh
  cd bench/kaggle-eval && \
  .venv/bin/kaggle b t run engram-eval-v2 -m claude-sonnet-5-default --wait && \
  .venv/bin/kaggle b t download engram-eval-v2 -o results/engram-eval-v2 -f && \
  .venv/bin/python scripts/summarize_runs_v2.py --root results/engram-eval-v2 --out results/engram-eval-v2/summary.md
  ```
- **Deliverables**: Updated `bench/kaggle-eval/results/engram-eval-v2/summary.md` and `bench/kaggle-eval/REPORT_V2.md` with 5/5 models.
- **Hygiene Check**: Inspect `git status`; commit or stage the pre-existing Python `src/`-layout fix (`src/extract/resolve.rs`, `src/extract/resolve/imports.rs`, `tests/fixtures/python_src_layout.rs`, `tests/fixtures/main.rs`) separately before starting Phase 1.
- **Acceptance**: 5/5 models recorded in `REPORT_V2.md`; `hygiene_check.sh` passes.

### Phase 1 — Symbol-Scoped `eg impact` & `--split-tests` (No Schema Bump)

- **Objective**: Eliminate file-level sibling noise in `eg impact` and partition production callers vs test callers in one command.
- **Target Files & Symbols**:
  - `src/cli.rs` (`Cmd::Impact`)
  - `src/service/tools.rs` (`TOOL_SPECS` `"impact"`)
  - `src/service/args.rs` (`from_graph_tool`)
  - `src/service/run.rs` (`run_query`)
  - `src/query/impact.rs` (`ImpactOpts`, `ImpactCtx`, `resolve_impact_target`, `impact`, `impact_cochange`)
  - `src/query/impact/direct.rs` (`impact_grouped_total`, `impact_grouped_rows`, `impact_site_total`, `impact_site_rows`)
  - `src/query/impact/deep.rs` (`seed_impact`)
- **Contract**:
  1. Add `--symbol <name>` (CLI, `conflicts_with = "diff"`) and `symbol` (MCP string) to `impact`.
  2. When `--symbol <name>` is passed with `<file>`, resolve via `target_ids` narrowed to `file_path == rel` (exit `1` if missing, exit `2` if ambiguous within `rel`). When `<file>` itself resolves as a symbol via `symbol_defining_file`, retain its resolved `target_ids: Vec<i64>` instead of discarding them.
  3. Scope SQL `WHERE` in `direct.rs` and `deep.rs` to `e.dst_id IN (...)` when `target_ids` is non-empty, preserving `ds.file_path = ?1` for plain file queries.
  4. Add `--split-tests` (CLI bool) and `split_tests` (MCP bool, default `false` to preserve default CLI/MCP output). When enabled, partition output rows into `production:` and `tests:` sections using `symbols.is_test` (`schema/index.sql:42`) with deterministic `ORDER BY s.file_path`.
- **Acceptance**: New tests in `tests/cli/` and `tests/mcp/` verify: (a) sibling-symbol callers in the same file are excluded under `--symbol`; (b) unknown symbol exits `1`; (c) ambiguous symbol within file exits `2`; (d) `--split-tests` separates `production:` and `tests:`; (e) default `eg impact <file>` output is unchanged.

### Phase 2 — Memory Key Clarity & Docstring-Enriched `symbols_fts` (`SCHEMA_VERSION = 15`)

- **Objective**: Stop `memory` key-copy mismatches and improve conceptual `eg search` recall.
- **2A — `eg mem query` key prefix (clean-break)**:
  - Edit `render_row_header` in `src/memory/rank.rs:89-94` from `"{} r{} {} {} {}"` to `"key={} r{} {} {} {}"` so agents copy the exact bare key verbatim.
  - Update affected CLI/MCP memory assertions in `tests/cli/` and `tests/mcp/` in the same commit.
- **2B — Docstring-enriched `symbols_fts` (`SCHEMA_VERSION` `14 -> 15`)**:
  - Add `doc_summary TEXT NOT NULL DEFAULT ''` to `symbols` in `schema/index.sql` and bump `SCHEMA_VERSION` (`14 -> 15`; locate via `eg search SCHEMA_VERSION`).
  - Extract a bounded first-sentence doc summary (whitespace collapsed, hard cap `160` chars, no newlines) in `src/extract/walk/` for Python (first string literal statement in function/class body), Rust (leading `///`/`//!` doc comments), and TS/JS (leading `/** ... */` JSDoc).
  - Persist `doc_summary` in `src/db/inserts.rs` and append it to FTS text in `populate_symbols_fts` / `write_fts_text` (`src/db/inserts.rs:216-236`).
- **Acceptance**:
  - Schema skew test (`user_version = 14` exits `5`).
  - Positive/negative fixture tests in `tests/fixtures/` proving `eg search "return as is"` matches `identity` via `doc_summary` while preserving exact-identity and `[callers=N]` ranking.
  - `eg build` latency and `.engram/index.db` size delta stay `< 10%` on `engram` and `cattrs`.

### Phase 3 — Compact MCP Surface (`eg mcp --compact`) & `engram-first` Skill Refinement

- **Objective**: Cut multi-turn tool-schema token overhead and fix `rootcause` routing + turn exhaustion.
- **Target Files**: `src/service/tools.rs`, `skills/engram-first/SKILL.md`, `docs/cli-reference.md`, `docs/usage.md`, `docs/agent-integration.md`, `tests/mcp/`.
- **Implementation**:
  1. Tighten parameter descriptions in `TOOL_SPECS` to cut `eg mcp --compact` schema payload by `>= 25%` without dropping constraint semantics.
  2. Update `skills/engram-first/SKILL.md`:
     - Route traceback `path:line` pointers directly to batched `eg context <path:line...> --body --max-lines 60`.
     - Route symbol blast-radius to `eg impact <file> --symbol <name> --split-tests`.
     - Add a **Stop-and-Answer budget rule**: run `1–2` targeted graph queries, verify exact lines if needed, then answer; never chain redundant `eg_impact` + `eg_callers` + `grep_search`.
     - Add a **Memory Key verbatim rule**: copy the exact `key=` value from `eg mem query`.
  3. Update `docs/cli-reference.md`, `docs/usage.md`, and `docs/agent-integration.md` per the Cross-Surface Sync Gate.
- **Acceptance**: All documented `eg ...` flags match `eg <subcommand> --help`; `cargo test --locked --test mcp` passes.

### Phase 4 — Rebuild Static Linux Binary & Upgrade Harness to v2.1

- **Objective**: Package updated `eg` (`v15` schema + `--symbol` + `--split-tests` + `key=` header) and slim down the multi-turn benchmark prompt.
- **Implementation**:
  1. Build static Linux `x86_64-unknown-linux-musl` binary via Docker `rust:1-alpine` -> `bench/kaggle-eval/results/eg-linux-x86_64`, and verify in `debian:bookworm-slim` (`eg --version`, `eg impact --help`).
  2. Update `bench/kaggle-eval/tasks/engram_eval_v2.py`:
     - Trim `EG_TOOLS_DOC` to the 6 core tools (`eg_search`, `eg_context`, `eg_callers`, `eg_impact` with `symbol` + `split_tests`, `eg_symbols`, `eg_mem_query`); drop `eg_callees`, `eg_imports`, `eg_reuse`, `eg_mem_get` from the default multi-turn arm so `EG_TOOLS_DOC + ROUTING_DOC <= 750` chars.
     - Append `seq=<t1,t2,...>` (ordered list of tool names called in each episode) to the assertion `expectation` string so downloaded `.run.json` files preserve full tool-call trajectories.
     - Rebuild `results/v2.kaggle-dataset/` via `scripts/build_v2_bundle.py` (producing v15 `.engram/index.db` inside `corpus.pack`).
  3. Update `bench/kaggle-eval/scripts/summarize_runs_v2.py` to split `exh %` by arm (`B/E`) and summarize `seq=` tool frequencies.
- **Acceptance**: `scripts/test_v2_sandbox.py` -> `ALL PASSED`; 16-sample local smoke on `gpt-5.4-nano` completes with `0%` tool/sandbox errors (`<= $0.10`).

### Phase 5 — Re-Benchmark v2.1 on `cattrs` (Before/After Proof)

- **Objective**: Measure empirical before/after gains on the same 40 `cattrs` tasks.
- **Execution**: Upload updated `quydoanm/engram-eval-v2-bundle`, push `engram-eval-v2`, run the 4 fast models (`~ $1.50`) plus `claude-sonnet-5-default` if quota permits, download runs, and run `summarize_runs_v2.py`.
- **Target Acceptance Gates (vs v2 baseline)**:
  - Core delta (`impact + rootcause`) positive (`>= +3 pp`) on `>= 4/5` models; `gpt-5.4-nano` `impact` recovers `0.643 -> >= 0.800` with `exh <= 10%`.
  - `memory` `key=False, flag=True` errors drop `>= 50%` (`9/40 -> <= 4/40`); `gemini-3.8-flash` `>= 0.900`.
  - `rootcause` `eg_share` rises from `6–33%` to `>= 30%`.
  - Cumulative input-token overhead on `impact`/`rootcause`/`reuse` drops from `-24%..-173%` to `<= -15%` (or positive savings) while `memory` keeps `>= 35%` savings.
- **Deliverable**: Side-by-side `v2 vs v2.1` delta table in `bench/kaggle-eval/REPORT_V2.md`.

### Phase 6 — Step 2 Multi-Repo Scale Benchmark (`300–800` Files, Non-Python)

- **Objective**: Eliminate single-repo ceiling effects and test `engram` where `ripgrep` noise grows.
- **Implementation**:
  1. Select 1 MIT/Apache-2.0 repository (`300–800` indexed source files, Rust or TypeScript, deterministic test suite, pinned commit SHA; not `engram` itself, zero private/employer repos).
  2. Author `40` ground-truth tasks (`10 impact`, `10 rootcause` with verified planted mutations & real test failure excerpts, `10 reuse` zero-leakage, `10 memory` against `>= 50` notes including superseded revisions).
  3. Parameterize `engram_eval_v2.py` and `build_v2_bundle.py` by corpus config, run `test_v2_sandbox.py`, execute 4–5 models on Kaggle, and compute pooled 2-repo (`n=80` total, `n=40` core per model) bootstrap 95% CIs.
- **Deliverable**: `bench/kaggle-eval/REPORT_V2_SCALE.md`.

---

## 4. Final Pre-Merge Verification Gate

Run after Phase 3 (before finalizing Rust/docs commits) and after any Rust changes:

```sh
ENGRAM_GLOBAL_DIR=/tmp/eg-test-global cargo fmt --all -- --check
ENGRAM_GLOBAL_DIR=/tmp/eg-test-global cargo clippy --all-targets -- -D warnings
ENGRAM_GLOBAL_DIR=/tmp/eg-test-global cargo test --locked
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
git diff --check
```

---

## 5. Known Pitfalls

| Pitfall | Mitigation |
| --- | --- |
| Kaggle auto-extracts `.tar.gz` dataset files on upload | Keep `.pack` extension (`corpus.pack`) for compressed corpus tarballs |
| `gpt-5.4-nano-2026-03-17` rejects native `tools=[...]` with `reasoning="low"` | Keep structured `json-react` protocol across all models |
| `llm.prompt()` rejects `system=` and empty `""` serializes as `null` (HTTP 400) | Embed instructions in user prompt; preserve `empty_abort` guard |
| `hygiene_check.sh` rejects workstation paths, usernames, emojis, `.rs > 500` LOC | Keep tracked files repo-relative and split oversized modules |
| `write_path_check.sh` rejects unauthorized write primitives and agent-config tokens in `src/` | Confine writes to `db.rs`/`doctor.rs`/`journal.rs`/`build.rs`/`memory_store.rs` |
| Journal/global memory contamination during tests | Always pass `--no-journal` and set isolated `ENGRAM_GLOBAL_DIR` |
| Surface drift across CLI, MCP, skill, and docs | Update all surfaces in the same commit and validate flags against `--help` |
| Publishing benchmark tasks prematurely | Never run `kaggle b t publish` without explicit owner confirmation |
