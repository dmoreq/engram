# Repository Agent Rules (`eg` / `engram`)

Binding repository conventions for `eg` (`engram`): a deterministic local code graph, real-time anti-reinvention engine, and zero-token persistent memory store for Python, TypeScript, JavaScript, Rust, HTML, CSS, and SVG.

Read the governing specifications before changing schemas, resolution semantics, memory lifecycle, output formats, or exit codes:
- Code Graph & Resolution: [`docs/architecture/code-index.md`](docs/architecture/code-index.md)
- Agent Memory & Retrieval: [`docs/architecture/memory-store.md`](docs/architecture/memory-store.md)

## 1. Architecture & Safety Invariants (Non-Negotiable)

- **Local-First & Zero Network**:
  - Zero network access, zero listening sockets, zero background indexing daemons, zero file watchers, zero Git hooks, and zero host/agent configuration edits in Rust runtime code.
- **Zero Python Operational Requirement**:
  - All user-facing CLI subcommands, MCP stdio server, and terminal dashboard (`eg dashboard`) must compile into the single native `eg` Rust binary.
  - Never introduce runtime Python dependencies for operational features. Python is restricted strictly to offline evaluation and invariant checks in `tests/scripts/` and `bench/`.
- **Clean-Break Upgrades (Zero Legacy Adapters / YAGNI)**:
  - When upgrading any database schema, storage format, CLI flag/subcommand, MCP schema, or installer config, replace it in place and remove all old-version compatibility paths, migration shims, deprecated aliases, dead tables/columns, and fallback adapters in the same commit.
  - Never retain YAGNI backward-compatibility layers; resetting local state (`.engram/index.db`, `.engram/memory.db`) on version mismatch (`exit 5`) is the intended contract.
- **Strict `.engram/` and `~/.engram/` Write Confinement**:
  - Runtime filesystem writes and deletes are confined to `<repo>/.engram/` (index, local memory, local journal) and `~/.engram/` / `$ENGRAM_GLOBAL_DIR` (global memory, global journal).
  - Write/delete primitives may live **only** in top-level [`src/db.rs`](src/db.rs), [`src/doctor.rs`](src/doctor.rs), and [`src/journal.rs`](src/journal.rs) (plus `db_new_path` handling in [`src/build.rs`](src/build.rs); SQLite write/create opens are also permitted in [`src/db/memory_store.rs`](src/db/memory_store.rs)).
  - Files under `src/` must **never** mention agent-configuration tokens (`AGENTS.md`, `CLAUDE.md`, `.claude`, `.codex`, `settings.json`, `keychain`, `credentials`, `hook_file`, `pre-commit`). [`tests/scripts/write_path_check.sh`](tests/scripts/write_path_check.sh) scans `src.rglob("*.rs")` and rejects any match or unauthorized write primitive.
- **Rust & Dependency Discipline**:
  - Maintain MSRV `1.90` (`edition = "2021"`). Avoid `std::env::set_var` / `remove_var` in production code to preserve Rust Edition 2024 compatibility.
  - Zero `unsafe` code anywhere in `src/` or `tests/`.
  - Preserve the minimal synchronous dependency footprint (`clap`, `tree-sitter*`, `rusqlite` bundled, `ignore`, `serde_json`, `ratatui`, `crossterm`). Do not add async runtimes (`tokio`), external HTTP crates, or unapproved dependencies.
  - Keep [`tests/scripts/allowlist.txt`](tests/scripts/allowlist.txt) synchronized with `Cargo.lock` (`bash tests/scripts/allowlist_check.sh Cargo.lock`).
  - **Module Size & File Discipline**: Target 200–500 LOC per source and test file. Decompose oversized modules into cohesive submodules rather than accumulating monolithic files.

## 2. Codebase Map

| Subsystem | Files | Responsibility |
|---|---|---|
| CLI & Entrypoint | [`src/cli.rs`](src/cli.rs), [`src/main.rs`](src/main.rs), [`src/error.rs`](src/error.rs) | `clap` subcommands, exit-code mapping, latency/result journaling |
| Shared Service Layer | [`src/service.rs`](src/service.rs) | Unified request dispatch, CLI/MCP byte-parity formatting, token-savings estimation, tool schemas |
| Discovery & Parsing | [`src/walk.rs`](src/walk.rs), [`src/parse.rs`](src/parse.rs), [`src/hash.rs`](src/hash.rs) | Git-visible / ignore-aware file enumeration, 1 MiB cap, Tree-sitter parsing, FNV-1a hashing |
| Extraction & Resolution | [`src/extract.rs`](src/extract.rs), [`src/extract/walk/`](src/extract/walk), [`src/extract/resolve.rs`](src/extract/resolve.rs) | Language-specific AST extraction (`python`, `ts_js`, `rust`, `html`, `css`) and static call, import, inheritance, and cross-language DOM/CSS resolution |
| Storage & Schemas | [`src/build.rs`](src/build.rs), [`src/db.rs`](src/db.rs), [`schema/index.sql`](schema/index.sql), [`schema/indexes.sql`](schema/indexes.sql), [`schema/memory.sql`](schema/memory.sql) | Advisory `flock` (`build.lock`), no-op fast path, atomic `.engram/index.db.new` swap, local/global `memory.db` |
| Query, Reuse & Memory | [`src/query.rs`](src/query.rs), [`src/query/graph_csr.rs`](src/query/graph_csr.rs), [`src/query/ppr.rs`](src/query/ppr.rs), [`src/query/arch.rs`](src/query/arch.rs), [`src/query/callgraph.rs`](src/query/callgraph.rs), [`src/query/impact.rs`](src/query/impact.rs), [`src/query/analysis.rs`](src/query/analysis.rs), [`src/query/reuse.rs`](src/query/reuse.rs), [`src/query/scope.rs`](src/query/scope.rs), [`src/insights.rs`](src/insights.rs), [`src/memory.rs`](src/memory.rs) | Shared flat CSR graph, PPR architectural map, `eg arch` network diagnostics, graph traversal, FTS5 symbol search, anti-reinvention detectors, layered local/global memory retrieval |
| Diagnostics & Telemetry | [`src/doctor.rs`](src/doctor.rs), [`src/journal.rs`](src/journal.rs), [`src/repo.rs`](src/repo.rs) | Integrity/staleness checks, `--invalidate`, dual-write usage/payload JSONL journals, canonical worktree/repo identity |
| Native Dashboard | [`src/dashboard.rs`](src/dashboard.rs), [`src/dashboard/data/pillar.rs`](src/dashboard/data/pillar.rs), [`src/dashboard/data/engine.rs`](src/dashboard/data/engine.rs), [`src/dashboard/data/story.rs`](src/dashboard/data/story.rs), [`src/dashboard/data/story/`](src/dashboard/data/story), [`src/dashboard/tui.rs`](src/dashboard/tui.rs), [`src/dashboard/tui/`](src/dashboard/tui) | Native Ratatui/Crossterm 4-screen Story dashboard (`eg dashboard`: Recap, Replay, Memory, Health, `--recap`, EN/VI i18n, Soft One palette, UTF-8/ASCII glyph fallback) |
| Agent Surfaces & Setup | [`src/mcp.rs`](src/mcp.rs), [`skills/engram-first/SKILL.md`](skills/engram-first/SKILL.md), [`scripts/install.sh`](scripts/install.sh) | Newline-delimited JSON-RPC 2.0 MCP stdio server, 3-pillar agent routing policy, multi-agent installer |

## 3. Storage, SQL & Output Contracts

- **Dual-Database Schema Evolution**:
  - **Code Index (`.engram/index.db`, `SCHEMA_VERSION = 23`)**: Evolve [`schema/index.sql`](schema/index.sql) and [`schema/indexes.sql`](schema/indexes.sql) additively. Never migrate `.engram/index.db` in place. Any schema mismatch (`PRAGMA user_version != SCHEMA_VERSION`) must exit `5`; `eg build` replaces the database atomically after `fsync`. Keep secondary indexes in [`schema/indexes.sql`](schema/indexes.sql) so fresh builds create them after bulk inserts.
  - **Memory Store (`.engram/memory.db` & `~/.engram/memory.db`, `MEMORY_SCHEMA_VERSION = 7`)**: Defined in [`schema/memory.sql`](schema/memory.sql). Preserves primary agent-authored notes across index rebuilds with Unicode FTS5 indexing (`memories_fts`), revision chains, content-hash deduplication, and JSONL backup (`eg mem export`). Enforces strict version gating: `PRAGMA user_version != MEMORY_SCHEMA_VERSION` exits `5` (never migrate in place; reset `.engram/memory.db` or restore from `eg mem export`).
- **CLI & MCP Parity**:
  - Route all shared query, analysis, and memory operations through [`src/service.rs`](src/service.rs) so CLI and MCP outputs remain byte-identical.
- **SQL Safety & Deterministic Ordering**:
  - Bind all user-supplied filters (`--path`, symbol names, limits) with SQLite parameters (`?1`, `?2`). Never construct `WHERE` clauses via string interpolation.
  - Do not force `INDEXED BY` hints when optional filters (such as `--path`) have a more selective index (`symbols_file_path`).
  - Always include deterministic tie-breaker columns (`qualname`, `file_path`, `line_start`) in `ORDER BY`; rowids and `file_id` vary between fresh and incremental builds.
- **Exit Codes**:
  - `0` ok | `1` empty result, missing target, or missing index | `2` invalid CLI usage or ambiguous bare name (`path:line qualname` candidates) | `3` corrupt DB | `4` active build lock | `5` schema skew | `6` internal or I/O error | `7` parse-error-rate abort.

## 4. Dashboard & UI Hygiene

- **Pure-Rust Story Terminal UI**: The 4-screen Story dashboard (`1 Recap`, `2 Replay`, `3 Memory`, `4 Health`) under [`src/dashboard/tui/`](src/dashboard/tui) renders directly via `ratatui` and `crossterm` with zero network sockets, zero LLM calls, and strictly read-only access except when the user explicitly presses `b` to run `eg build` into `.engram/`.
- **Visual & Terminal Discipline**: Uses the Soft One palette (`onedark` / `onelight` RGB on truecolor, ANSI-16 fallback, `--no-color` glyph cues). UTF-8 Story sparkline/bar glyphs (`\u{2581}`–`\u{258F}`) live strictly in [`src/dashboard/tui/glyphs.rs`](src/dashboard/tui/glyphs.rs) with automatic ASCII fallback on non-UTF-8 locales. Zero emojis anywhere in the repository.

## 5. Cross-Surface Synchronization Gate

When adding, removing, or modifying any subcommand, flag, MCP tool, output format, or crate name, update **every** affected surface in the same commit:

1. **CLI & Service Dispatch**: [`src/cli.rs`](src/cli.rs), [`src/main.rs`](src/main.rs), and [`src/service.rs`](src/service.rs) (write clean `--help` descriptions; never leak internal spec labels like `Amendment N`, `P4`, `P8`, or `CUJ*`).
2. **MCP**: [`src/mcp.rs`](src/mcp.rs), [`src/service/tools.rs`](src/service/tools.rs) (`TOOL_SPECS`), [`src/service/args.rs`](src/service/args.rs) (`from_tool_args`), and [`tests/mcp/`](tests/mcp/main.rs).
3. **Agent Skill**: [`skills/engram-first/SKILL.md`](skills/engram-first/SKILL.md) and [`scripts/install.sh`](scripts/install.sh) — enforce the 3-pillar agent workflow:
   - *Pillar 1 (Graph Navigation)*: `build`, `callers`, `callees`, `context`, `impact`, `imports`, `symbols`.
   - *Pillar 2 (Anti-Reinvention)*: Pre-write `search` (prioritizing `[callers=N]`) and post-edit `reuse`.
   - *Pillar 3 (Project Memory)*: Pre-task `mem query` and post-fix `mem write`.
   - Keep human-audit commands (`stats`, `unresolved`, `usage`, `doctor`) out of mandatory agent routing.
4. **Public Docs**: [`README.md`](README.md), [`docs/guides/getting-started.md`](docs/guides/getting-started.md), [`docs/guides/usage.md`](docs/guides/usage.md), [`docs/reference/cli-reference.md`](docs/reference/cli-reference.md), [`docs/guides/agent-integration.md`](docs/guides/agent-integration.md), and [`CHANGELOG.md`](CHANGELOG.md).
5. **Packaging**: [`Cargo.toml`](Cargo.toml) (`include` list), [`tests/scripts/allowlist.txt`](tests/scripts/allowlist.txt), [`scripts/install.sh`](scripts/install.sh), and [`.github/workflows/`](.github/workflows).

## 6. Documentation & Public-Release Hygiene

- **Human-Centric Technical Prose**: Explain features in terms of concrete developer and agent workflows (what changes with `eg` vs `grep`/file reads, static boundaries, and fallback steps). Strip internal milestone codes (`P1`–`P8`, `R6d`, `R10`–`R14`, `CUJ*`, `Amendment N`) from user-facing docs, changelogs, and CLI help.
- **Zero Private Leakage**: Never place workstation paths, tilde home paths, internal repository/symbol names, or employer domains in tracked source, tests, or public docs.

## 7. Verification Commands

- **Resolution Changes**: Add both positive and negative assertions (proving what resolves and what must remain unresolved/ambiguous) in [`tests/fixtures/`](tests/fixtures/main.rs).
- **Targeted Iteration** (run only affected tests while editing):
  ```sh
  cargo test --locked --lib <test_name>
  cargo test --locked --test fixtures <test_name>
  cargo test --locked --test cli <test_name>
  cargo test --locked --test mcp <test_name>
  ```
- **Final Pre-Merge Gate (Runtime Code Changes)**:
  ```sh
  cargo fmt --all -- --check
  cargo clippy --all-targets -- -D warnings
  cargo test --locked
  bash tests/scripts/allowlist_check.sh Cargo.lock
  bash tests/scripts/write_path_check.sh
  bash tests/scripts/hygiene_check.sh
  ```
- **Pre-Commit Hook Installation & Targeted Runs**:
  ```sh
  pre-commit install --hook-type pre-commit --hook-type pre-push
  pre-commit run --files <changed_files>
  ```
- **Documentation-Only Gate** (skip Rust test rebuilds):
  - Validate every documented `eg ...` command/flag against [`src/cli.rs`](src/cli.rs) / `eg <subcommand> --help`.
  - Check relative Markdown links and run `git diff --check`.
