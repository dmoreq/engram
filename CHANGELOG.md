# Changelog

All notable changes to engram are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versioning is
[Calm SemVer](https://calver.org) 1.x — breaking CLI, MCP, or memory-store
contracts bump the minor, while features and index-schema changes ship in a
patch because a version mismatch resets `.engram/index.db` by contract.

## Reading this history

- Start with [getting started](docs/getting-started.md) for installation and rebuild steps, not historical rollout instructions.
- Entries describe their dated implementation snapshot. Later entries can supersede earlier schemas, limits, and output formats.
- Historical measurements and review verdicts below are internally reported, not new verification of this checkout.
  Original internal evidence is unavailable in the public distribution; this history does not make it publicly reproducible.
- Read [evaluation](docs/evaluation.md) for the public evidence summary and its limitations, not replacement original evidence.
- Internal evaluation corpus names are neutralized as `corpus-a` and `corpus-b`.

## [Unreleased]

### Added
- **Graph-Guided Localization & `eg arch` (`SCHEMA_VERSION = 22 -> 23`)**: Added shared CSR graph (`src/query/graph_csr.rs`), Hybrid PPR on `eg symbols --ranked --seed` (BM25 teleport + `Class/Struct <-> Method` containment + convex git `co_changes` at `beta = 0.25`), Adamic-Adar 2-hop ego-graphs + `related types / traits:` on `eg context --hops 2`, and `eg arch` (CLI + MCP) for contracted Tarjan SCC + minimal Feedback Arc Set break sites (auto `--level file` under `--path`), Robert Martin coupling, `crossing hotspots` (`cyclomatic * churn * degree` with static `churn + 1` fallback), `largest files`, `AST_FLAG_PUBLIC_VIS`, `is_arch_code_file` production scoping, and structural slimming (`pass-through`, `single-impl`, `feature-envy`, `test-only`) with `--diff` guardrails. Exposed `context.hops` and `symbols.diff`/`symbols.seed` in `eg mcp --compact`.
- **AST Signals & Git Churn**: Added `symbols.cyclomatic`, `AST_FLAG_CALLBACK_REF` callback-reference veto, `#[cfg(test)]` scope propagation, `files.is_test`, and `files.churn` across a 500-commit `git log` window.
- **Dashboard `5 Arch` Tab**: Added a fifth tab (`5 Arch`) to `eg dashboard` displaying subsystem cycles, coupling hubs, crossing hotspots, `largest files`, and slimming `cut_loc` potential.

### Fixed
- **`eg stats` Edge Breakdown**: Included `type_refs` in global and scoped `eg stats` output.
- **YAGNI Orphan Veto**: Added `unresolved_calls` and `AST_FLAG_CALLBACK_REF` filtering before flagging diff-scoped orphan helpers.

## [1.5.0] - 2026-12-17

### Added
- **In-Process `engram-judge` Integration**: Replaced `ServeProcess` (`eg-judge serve` IPC) with in-process `engram-judge-core` (always linked for `f16`, `syntax`, `veto`, `languages`) and optional `engram-judge` (`--features judge`, default in `scripts/install.sh`). Added `eg build --embed`, `score_precomputed` in D5, `reap_loaded()` idle weight reaping, and `MAX_CLI_LAZY_EMBED = 64` cap on `eg reuse --deep`.
- **Hybrid `eg mem query` (`memory.db` v7)**: Added `memory_embeddings` table (`MEMORY_SCHEMA_VERSION = 7`), automatic embedding on `eg mem write` and `eg mem import`, and `sem_cos` (`SEM_ADMIT_FLOOR = 0.42`, `W_SEM = 0.35`) fusion in `memory::rank::fuse`.
- **Hybrid `eg search` (`index.db` v21)**: Added `search_vec` (`128d` `f16` Matryoshka card vector) to `symbol_embeddings` (`SCHEMA_VERSION = 21`), `--semantic` CLI flag and MCP `semantic` parameter, and 3-tier RRF ranking (exact identity > RRF(FTS5 BM25 + dense cosine + callers/PageRank)) with automatic semantic fallback on 0 lexical hits.
- **Telemetry & Sidecar v2 (`USAGE_LOG_VERSION = 2`, `engram.session/2`)**: Added `ts_ms`, `seq`, `net_tokens_saved`, `src_bytes`, `mem_keys`/`mem_channel`, `autobuild_us`, and judge-telemetry fields (`device`, `fallback_reason`, `load_ms`, `loads`, `evictions`, `raw_cosine`, `syntax_factor`, `veto_reason`, `truncated_count`) to journal entries and `eg session --json`; added bounded `usage.rollup.jsonl` (1h/1d) compaction under `usage.lock`, `--window session|1h|24h|7d|30d` and `--engine-only` on `eg session`, `engine: { index, judge, memory }` state, and `embed-status.json` for background embedding.
- **4-Tab Sidebars (Antigravity & Claude Code)**: Added `Engine` tab (`Index`, `Judge`, `Memory`), `30d` window, `Live Progress` pending strip, `+N sub` subagent telemetry toggle, `TailCache` file-stamp gating, keyed DOM patching, and CSRF/single-flight `POST /api/build` (`Rebuild Index`).
- **Claude Code Engine tab, Live Progress & Responsive Pane**: The terminal and desktop panes render the Engine tab (index, judge, memory, per-language embed coverage) and a Live Progress strip from shared `engineRows` / `progressStrip`; `Rebuild Index` runs `eg build` single-flight; Svg panels carry a `viewBox` only, scale with the pane (`bodyColumns` breakpoints at 45 and 85 columns), and drop the capsule band (`AbovePrompt` hook, `Hide`, `panel-band.ts`).
- **OpenCode Sidebar Plugin**: Added read-only `integrations/opencode/engram-sidebar` plugin (contract 2.0) that opens the engram panel beside the active session on activation.

### Changed
- **Self-Contained `engram-judge` Dependency**: Pinned `engram-judge-core` and optional `engram-judge` in `Cargo.toml` to `https://github.com/dmoreq/engram-judge.git` tag `v1.2.0` instead of local sibling paths.

### Fixed
- **Symbol-Scoped `eg impact --symbol` Precision**: Excluded the defining file from symbol-scoped impact output and skipped `module` nodes on `depth >= 2` BFS frontiers so multi-hop symbol impact avoids file-level import fan-out.
- **Antigravity S1 execution-window matching**: Match `usage.log` entries across `[t - ms/1000, t]` so long-running `eg build` and `eg reuse` calls (`>= 21s`) retain 100% session parity.
- **MCP background embed (`bg_embed`)**: Claim a pending embed pass and raise `pass_active` in one `pending_root` critical section so foreground `build` does not race with `bg_embed`, and treat partial-batch persistence mismatches as `JudgeFailed` instead of caching incomplete passes.

## [1.5.0-rc] - 2026-12-17

### Added
- **Precomputed Static PageRank & Cargo Workspace Resolution (`SCHEMA_VERSION = 19`)**: Added `symbols.pagerank` (15-iteration damped power iteration), Cargo workspace sibling-crate import mapping (`src/extract/resolve/rust_workspace.rs`), chained return-type propagation (`depth <= 4`) across Rust/TS/JS/Python, single-implementor trait dispatch, import-scoped/workspace-unique Rust receiver resolution, and query-time `did you mean:` + unresolved `.method` recovery hints on `eg callers`.
- **Personalized PageRank Architectural Map & Multi-Seed Ego-Graph**: Added `eg symbols <dir> --ranked [--diff] [--seed "<terms>"] [--max-tokens 1200]` (`src/query/ppr.rs`), `eg context --hops 1|2` with inter-seed `bridges:` and qualified same-file overload expansion, and PageRank-blended `eg search` ranking.
- **Bidirectional Graph <-> Memory <-> Reuse Synergy**: Extended anchored memory surfacing (`src/query/mem_surface.rs`) to 1-hop high-PageRank `calls` neighbors and `eg callers`; added 1-hop `index.db` associative retrieval (`src/service/mem_assoc.rs`) to `eg mem query`; added `pagerank_q` canonical tie-breaking, D5 co-branch/composition/domain-role vetoes (`src/query/reuse/detectors/d5/sibling_veto.rs`), f-string/docstring normalization in `veto`, and anchored `decisions (N):` surfacing in `eg reuse`.

### Fixed
- **MCP background embed (`bg_embed`)**: Do not cache failed passes (`LazyEmbedStatus::JudgeFailed`) in `completed_cache` when `eg-judge` fails or crashes so subsequent tool calls recover, and wait in `BgEmbedWorker::pause_guard` for any active `run_embed_pass` (`BuildLock`) to finish before foreground `build` runs.

### Documentation
- Removed pointer `LICENSE` file so GitHub detects dual `LICENSE-MIT` / `LICENSE-APACHE`, removed `LICENSE` from `Cargo.toml` `include` and `.github/workflows/release.yml`, and updated `NOTICE` to `engram` with current dependencies (`ratatui`, `crossterm`, HTML/CSS grammars).
- Removed external `documentation = "https://docs.rs/engram"` from `Cargo.toml` and clarified `publish = false` comment.
- Updated `.github/workflows/release.yml` to mark pre-release tags containing `-` with `--prerelease`.
- Clarified global memory write scope (`~/.engram/` / `$ENGRAM_GLOBAL_DIR`) in `SECURITY.md` and `README.md`, split LSP vs grep speedup bounds in `README.md`, clarified `eg-judge` versioning and `eg reuse --deep` fallback behavior.
- Adopted verbatim Contributor Covenant 2.1 in `CODE_OF_CONDUCT.md` and moved the finding-severity rule to `CONTRIBUTING.md`.

## [1.5.0-alpha] - 2026-12-17

Minor release: breaking CLI, MCP, and memory-store contracts. `eg build --embed`,
`eg reuse --judge`, and hybrid `eg search` are removed; semantic recall moves to
`eg reuse --deep`. The code index (`SCHEMA_VERSION = 18`) and `memory.db`
(`MEMORY_SCHEMA_VERSION = 6`) do not migrate in place: a mismatch exits `5`, so run
`eg build` once and restore notes from an `eg mem export` backup.

### Changed
- **Memory Store v6 (`MEMORY_SCHEMA_VERSION = 6`)**: Replaced append-only revision rows and TTL scopes with a 1-row-per-key `memories` schema (`rev + 1` in-place updates, `updated_at`), normalized `memory_refs` with FNV-1a 64 `anchor_hash` Citation-Lock (`file#Symbol`, `file:start-end`, `file`), saturating cross-store ranking (`|bm25| / (|bm25| + 4)`, 14-day recency, `+0.12` local prior, `-0.15` local `[broken-ref]` penalty), and adaptive `--max-bytes` overflow into `+ ` compact cards.
- **Compact MCP Surface (`eg mcp --compact`)**: Replaced `mem_touch` with `mem_get` in the 10-tool compact schema and exposed `compact` and `max_bytes` on `mem_query`; `skills/engram-first/SKILL.md`, `scripts/install.sh`, and docs now route `mem_touch` via CLI `eg mem touch <key>` on `--compact` MCP hosts.
- **`mem_write.confirm` on `--compact`**: the compact schema now advertises `confirm`, so hosts that use it can write the `reuse-allow/` notes that `skills/engram-first/SKILL.md` and `scripts/install.sh` already instruct agents to confirm.
- **Unified `eg reuse` funnel**: diff-scoped `YAGNI-ORPHAN` and `YAGNI-SINGLE-IMPL` now run whether `paths` are omitted or scoped to edited files, and feed the same freshness, allowlist, and `--min-confidence` gates as the other detectors. `reuse-allow/<symbol>` (no `->`) suppresses a single-symbol YAGNI finding. With `EG_AUTO_BUILD=1`, a new unindexed source file (via `eg reuse` or `eg reuse <file>`) triggers one incremental build and a retry.
- **MCP background embed (`bg_embed`)**: the in-process worker pauses for `build` as well as `reuse --deep`, retries `LockBusy` and `StaleSnapshot` passes a bounded number of times, skips passes whose `BUILT_AT` and registry stamp are unchanged, ignores memory and session tools, and recovers from a poisoned judge mutex. `open_for_query` waits up to 500 ms on a busy index, and `upsert_symbol_embeddings` hardens its connection and evicts the MCP connection cache.
- **`resolved_candidates` telemetry**: `eg usage`, the dashboard Reuse tab, and `eg doctor` now read what `eg build` records. A `YAGNI-*` finding counts as resolved when an external caller or `inherits` edge appears, the dashboard skips allowlisted pairs, and `eg doctor` counts embeddings against the active model stamp (`stale=N` when outdated).
- `EG_AUTO_BUILD=1` now also atomically rebuilds a schema-skewed `.engram/index.db` (`exit 5`) via `force = true` and retries once; `.engram/memory.db` schema skew stays strict `exit 5`.
- `eg mcp --compact` now advertises `co_change` on the `impact` tool; `skills/engram-first/SKILL.md` and `scripts/install.sh` align `opencode`, `antigravity`, and `claude-code` steering, `[stale-ref]` refresh, and empty/stale fallback rules.
- **Layer 1 AST Short-Circuit + Layer 2 `--deep` Cascade (`SCHEMA_VERSION = 18`)**: Added structural AST MinHash (`ast_minhash`) and winnowed 6-statement body hashes (`stmt_hashes`) for pure-Rust `D_AST` clone detection with `ast_veto`, diff-scoped `YAGNI-ORPHAN` / `YAGNI-SINGLE-IMPL` checks, and `--all` repo-wide toggle (`min_confidence` defaults to `medium`). Replaced `eg build --embed` and `eg reuse --judge` with `eg reuse --deep` (lazy persistent `symbol_embeddings` fill + `D5` Type-4 recall + gray-zone arbitration while bypassing judge rejection on `D4`, `D_AST`, `YAGNI-*`, and `High` `D1`), and removed `search_hybrid` in favor of pure FTS5 `AND -> OR`.
- Sidebar redesign: on the desktop every card is an Svg on a fixed 400 px grid with the design's exact light and dark colour tables (a `prefers-color-scheme` media query inside each Svg): a paper-style header (logo mark, italic serif wordmark, a `Live \u00B7 OK` status pill, a refresh button; no project or branch), three tabs (Overview, Evidence, Tools with its row count) that keep their selection across polls, mono eyebrows, a bento grid, and one accent, one warning and one error colour. Tabs, window buttons, tool rows, `retry` and `Hide` are Buttons that hold an Svg, which needs Claude Code 2.1.347 or newer. The violet and teal pillar hues are gone: Graph, Reuse and Memory are the accent at 100%, 60% and 30%. The Evidence tab leads with two headline tiles (tokens per call, latency p50); Activity moved to the Tools tab. The footer no longer names the project. Long windows label activity with the date. Error and empty states are restyled (`> waiting for first call_`, a `retry` link). Inter, Geist Mono and Instrument Serif are used where installed, with system fallbacks. The terminal keeps Box and Text cards.
### Added
- **Pillar 0 Contrastive Directives & 3-Channel Push**: Added `directive` to the closed `--kind` set (`decision|gotcha|fact|procedure|directive`) for `DO:` / `AVOID:` preference rules, delivered via `mem query` pinned directives, MCP session-first delivery, and `context` / `impact` / `impact --diff` AST-anchored memory surfacing (up to 2 valid `gotcha` / `decision` notes).
- **`eg mem query --compact`**: Single-line card rendering for memory search results.
- `eg session --json` reports `recent[]`, the newest calls in scope, for live feeds.
- Sidebar: an Evidence card of host-measured figures (tokens per call by path, second-look rate, latency against shell search, reminder conversion, missed lookups), and a `read` ledger kind.
- Sidebar: a Live card (newest engram calls with latency, items, and saved tokens, interleaved with the host's discovery and edits), a capsule band above the prompt (adoption, saved, last call, index state), and an immediate refresh after each engram or discovery call.
- `EG_AUTO_BUILD=1` now also refreshes a stale index: an answer that reports changed files, or a lookup that misses a new source file (`path '<file>' not indexed`) or a new symbol, runs one incremental build and retries once. `eg build` and `eg doctor` never trigger it.
- `eg session --json` reports `items` per tool (items returned by successful calls).
- Sidebar: honest adoption (shell and native discovery against engram calls), a Loop card (memory first, search before edit, reuse after edit), pillar tiles, a system-prompt routing section, and a rate-limited reminder after discovery commands.
- `eg session [--json] [--since] [--agent] [--session]`: session-scoped, read-only telemetry export (`engram.session/1`) that reuses the dashboard analytics, for host sidebars.
- `eg session --compare`, plus `timeline`, `funnel`, `anomalies`, and per-tool latency fields in the `engram.session/1` document (additive).
- `eg mcp` re-infers an inferred repository root on every call that names a path, so one server shared by several projects no longer pins the first project's root. Roots from `--root`, the launch directory, `rootUri`, or `roots/list` stay final.
- `eg session --json` reports `elsewhere` (the same agent's calls journaled under other repositories) and `outdated_servers` (calls written by an older `eg`).
- Claude desktop's MCP client name `local-agent-mode-<server>` now canonicalizes to the `claude-code` agent slug, and `eg session --agent` compares canonical slugs so older journal lines match.
- `integrations/`: shared sidebar view model and a Claude Code session pane, installable through the repository's `.claude-plugin/marketplace.json`.

### Removed
- `eg build --embed`, `eg reuse --judge`, and hybrid `eg search` (replaced by pure FTS5 search and `eg reuse --deep`).
- Removed unused memory v5 flags and subcommands: `--scope`, `--ttl`, `--supersedes`, `mem write --touch`, `--include-superseded`, `--since`, `--until`, `--explain`, `mem export --limit`/`--scan`, `mem gc`, and `kind=task`.

## [1.4.1] - 2026-12-16

Patch release: hybrid symbol search, multi-site behavioral veto, widened D5
prefilter, CI/toolchain stability, and benchmark-first documentation consolidation.

### Added
- Hybrid symbol search (`src/query/analysis/search_hybrid.rs`) blending FTS5 BM25 with embedding similarity when `--embed` vectors are present.
- Multi-site behavioral veto (`src/query/reuse/judge/veto.rs`) catching `1..=3` operator/literal/negation edits on matching normalized token frames.

### Changed
- Widened D5 prefilter (`src/query/reuse/detectors/d5.rs`: `TOP_K_VERIFY = 6`, `PREFILTER_MARGIN = 0.02`) to guard `f16` / cache variance.
- Rewrote `README.md` to lead with benchmark results and link concisely to `docs/`; updated `bench/kaggle-eval/scripts/track_b2_agentic.py` for mandatory turn-1 `eg_reuse --explain` routing.
- **Pinned Rust toolchain**: `rust-toolchain.toml` fixes development, CI, and release builds to `1.100.1` with `rustfmt` and `clippy`. MSRV stays `1.90` (`RUSTUP_TOOLCHAIN=1.90.0` in CI).
- **Non-blocking advisory and lint monitoring**: `cargo audit` and latest `stable` Clippy moved out of blocking `ci.yml` into `.github/workflows/weekly-check.yml`.

### Fixed
- **`eg-judge` session shutdown deadlock**: Dropping a `ServeProcess` closes the stdout channel before joining the reader thread.
- **Clippy `1.100.1` warnings**: `render_outcome_funnel` uses `NonZeroUsize` and `f16` decoders use `slice::as_chunks`.

## [1.4.0] - 2026-12-14

Minor release: `eg-judge` v1.1.3+ multi-language registry & persistent `serve`
integration, opt-in `eg build --embed` (`SCHEMA_VERSION = 16`), D5 Type-4 semantic
clone detection, clean-break removal of `$EG_JUDGE_MODEL`/`--recipe`/`probability`
verdict aliases, and end-to-end judge/client hardening.

### Fixed
- **Scoped `eg reuse <file>` asymmetry**: A named target now reports the duplicate it has even when the canonical side sorts later by `(callers, file, line, qualname)`. Repo-wide scans still report each pair exactly once. Regression tests: `tests/cli/judge_d5.rs::d5_scoped_scan_reports_clone_that_sorts_after_the_target` and `d5_scoped_scan_ignores_unrelated_file`; contract tests in `tests/cli/reuse.rs` and `tests/cli/reuse_phase1.rs` updated.
- **Native deterministic near-miss veto**: `src/query/reuse/judge/veto.rs` (`<= 220` LOC, zero crates) rejects a judge verdict when the two bodies differ by exactly one operator, literal, negation, or uniform `and`/`or` swap. It runs inside `judge_pair_cached`, so it covers both D1–D4 arbitration and D5 verification with no IPC round-trip and no cache pollution. Canonical-pair false positives: `5/16 -> 0/16` (Python D1–D4), `16/16 -> 3/16` (Python D5), `4/4 -> 0/4` (Rust); recall unchanged.
- **D5 `f16` prefilter boundary**: The prefilter admits candidates within `0.005` of the calibrated threshold (`PREFILTER_MARGIN`) before the authoritative `eg-judge` call, so `f16` quantisation cannot hide a clone that sits exactly on the threshold.

### Added
- **Multi-language `eg-judge` integration**: Discovers `$EG_ENGRAM_MODELS` (`~/.engram/judge/models/index.json`), validates `spec.dir` containment inside canonicalized root, routes Python and Rust via a single persistent `eg-judge serve` session (`JudgeSession`), and explicitly skips `TsJs`/`Other` languages.
- **Opt-in `eg build --embed` & `SCHEMA_VERSION = 16`**: Added `symbol_embeddings` (`f16`, `768 B/symbol`) with automatic carry-forward for unchanged symbols on default `eg build` and pre-transaction planning.
- **D5 semantic clone detector**: `f16` cosine prefilter over `symbol_embeddings` verified via `eg-judge serve`, integrated with `reuse-allow/`, `--show-suppressed`, freshness checks, and `judge_sim=<score>` under `--explain`.
- **Seeded and agentic anti-reinvention benchmarks**: `bench/kaggle-eval/scripts/track_b1_seeded.py`, `track_b1_fieldscan.py`, and `track_b2_agentic.py` with results in [`bench/kaggle-eval/REPORT_V3_JUDGE.md`](bench/kaggle-eval/REPORT_V3_JUDGE.md).
- **Seven-era evidence consolidation**: [`docs/evaluation.md`](docs/evaluation.md) now indexes Eras 1–7 with separate protocols, and the README carries a reproducible multi-model summary.
- **Hardened `eg doctor` & `JudgeSession`**: `eg doctor` probes `eg-judge --version` with a 2 s cap (`>= 1.1.3` check) and reports `embedded=N/M`; `JudgeSession` uses bounded reader/writer `sync_channel(1)`, desync detection, idle reaping, and `/bin/kill` group cleanup.

### Changed
- `eg reuse --judge` drops legacy `probability` verdict fallback and `$EG_JUDGE_MODEL`/`--recipe` overrides, accepting signed cosine `[-1.0, 1.0]`.
- `scripts/install.sh` exports `EG_JUDGE_BIN` and `EG_ENGRAM_MODELS` into shell rc files and MCP server `"env"` maps.

## [1.3.9] - 2026-12-13

Patch release: symbol-scoped `eg impact`, docstring-enriched symbol search
(`SCHEMA_VERSION = 15`), compact MCP schema trimming, verbatim `key=` memory
headers, Python `src/`-layout import resolution, and the multi-turn Kaggle
evaluation harness. The schema bump stays a patch because a version mismatch
resets `.engram/index.db` by contract.

### Added
- **Symbol-scoped impact & test/production splitting**: `eg impact <file> --symbol <name>` (and MCP `symbol`) restricts reverse impact queries to a single resolved symbol, exiting `1` when missing and `2` when ambiguous inside the file. Positional `eg impact <symbol>` preserves the resolved symbol header and scopes edges to that symbol instead of scanning the entire defining file. `--split-tests` (MCP `split_tests`) partitions results into `production:` and `tests:` sections using `symbols.is_test` while keeping default output one row per caller file.
- **Docstring-enriched symbol search (`SCHEMA_VERSION = 15`)**: Added `symbols.doc_summary` (bounded 160-character first-sentence summary extracted from Python docstrings, Rust `///`/`//!` doc comments across attributes, and TS/JS JSDoc) and indexed it in `symbols_fts` so conceptual searches reach prose-documented symbols. Existing v14 indexes exit `5` and rebuild cleanly via `eg build`.
- **Multi-turn evaluation harness**: Added local Kaggle Benchmarks harness (`bench/kaggle-eval/`) and empirical multi-turn evaluation reports across `cattrs` (Python) and `clap` (Rust).

### Changed
- **Explicit `key=` prefix in memory headers**: `eg mem query` and `eg mem get` now render `key=<key> r<rev> ...` so agents copy note keys verbatim.
- **Compact MCP schema & refined `engram-first` routing**: Trimmed `eg mcp --compact` `tools/list` schema payload by ~35% (`8,134` to `5,330` chars) by tightening parameter descriptions and hiding niche optional knobs from compact schemas while keeping argument parsing unchanged; updated `skills/engram-first/SKILL.md` and docs with symbol-scoped impact, traceback batch context, stop-and-answer budget, and verbatim `key=` rules.

### Fixed
- **Python `src/`-layout absolute import resolution**: Normalized `from pkg.mod import name` imports against packages living under `src/` (without `src/__init__.py`) while preserving stdlib and root-package shadowing semantics.
- **Default `eg impact` row deduplication**: Fixed a grouping edge case where a file containing both production and inline `#[cfg(test)]` callers could emit two rows when `--split-tests` was off.

## [1.3.8] - 2026-12-10

Patch release: the web game stack (HTML, SVG, CSS) joins the code graph, with
cross-language DOM/CSS edges and `SCHEMA_VERSION = 14`. The schema bump stays a
patch because a version mismatch resets `.engram/index.db` by contract, and no
CLI or MCP contract changes shape. The same release adds the opt-in lazy index
build below, so a new repository is indexed on its first query.

### Added
- **Opt-in lazy index build**: `EG_AUTO_BUILD=1` (or `true`) makes a query that finds no `.engram/index.db` run one synchronous `eg build` with the default `0.05` parse-error gate, then retry the query once. `EG_AUTO_BUILD_MAX_FILES` (default `50000`) caps the tree size, and a larger tree keeps the exit `1` answer. Schema skew (`5`), corruption (`3`), and a busy build lock (`4`) never rebuild, and every build failure is swallowed so the caller still sees the original exit `1`. `scripts/install.sh` sets the gate on every MCP registration it writes. No daemon, no watcher, no network.
- **Web game stack indexing (`SCHEMA_VERSION = 14`)**: `eg` now parses HTML, SVG, and CSS with `tree-sitter-html` and `tree-sitter-css`, indexing `element` (`#id`, `.class`), `selector`, and `style_var` (`--token`, `@keyframes`) symbols alongside code.
- **Cross-language web edges**: `<script src>`, `<link rel="stylesheet">`, SVG `<img>/<object>/<use>`, CSS `@import`, and JS CSS/SVG imports emit `imports` edges; JS DOM/CSS lookups (`getElementById`, `querySelector`, `classList.*`, `getPropertyValue`/`setProperty`), HTML `id`/`class` anchors, and CSS `var()`/`animation` resolve to `calls` edges. Inline `<script>`/`<style>` blocks are parsed at their real line offsets.
- **Vanilla JavaScript typing**: ES2022 class fields (`engine = new Engine()`, arrow fields as methods), factory bindings (`const sim = createSim()`), JSDoc `@param`/`@returns`/`@type`, expanded ECMAScript/browser/Node globals, and Node stdlib imports (`fs`, `node:path`).

### Changed
- Attribute calls on language builtins (`Math.floor`, `document.getElementById`, `console.log`, `JSON.stringify`) now count as dropped instead of unresolved.
- Relative JSON imports are data assets: they never create unresolved import gaps, and `.json`/Markdown stay out of the symbol table.
- Playwright directories (`e2e/`, `playwright/`) classify as test paths.
- A standard SVG prologue (`<?xml ...?>`, SVG DOCTYPE) is ignored instead of counted as parse errors, so icon-heavy repositories build cleanly.

## [1.3.7] - 2026-12-09

Patch release on top of 1.3.6.

### Added
- **Stale Memory Filtering & Doctor Diagnostics**: Added `eg mem query --stale` (and MCP `mem_query {stale: true}`) to surface `[modified-ref]` / `[broken-ref]` notes directly, plus stale/broken ref counts in `eg doctor`.
- **Batched Symbol Context & Byte Budgets**: Extended `eg context` to accept up to 20 symbols in one call (`names[]` in MCP, fail-fast on missing/ambiguous targets) and added `--max-bytes` line-boundary capping to both `eg context` and `eg search`.
- **Branch / PR Diff Impact (`eg impact --diff --base <ref>`)**: Added `--base <git-ref>` to compare `<merge-base>..HEAD` with base-revision signature classification (`[body-only]`, `[signature-changed]`, `[added]`).
- **Antigravity `PostToolUse` Auto-Build Hook**: Added `scripts/eg-post-edit-build.sh` and automatic `~/.gemini/config/hooks.json` registration in `scripts/install.sh` (opt-out via `--no-hooks`) to keep `.engram/index.db` fresh after indexed source edits.
- **Query Outcome Telemetry**: Each journaled query now records an `outcome` (`data`, `empty_ok`, `empty_target`, `miss`, `ambiguous`), and `eg usage --quality` prints every bucket with a resolution rate computed as `(data + empty_target) / total`.
- **Unresolved Resolver Gaps (`eg unresolved --internal`)**: Added `--internal` to keep only unresolved names that exist in the index, plus an `unresolved` MCP core tool (14 tools by default). `--names` now tags indexed names `[internal]` in every mode.
- **Judge Verdict Cache**: `eg reuse --judge` keys verdicts by the two source texts plus the checkpoint identity and stores them in `.engram/judge-cache.jsonl`, so an unchanged pair is judged once and later runs skip the child process.

### Fixed
- **Pointer Round-Trip for Shared Qualnames**: A printed `path:line qualname` pointer now resolves when conditional definitions share one qualname. The ambiguity hint switches to the pointer form when the `Class.method` form cannot disambiguate.
- **Ambiguous Exit-2 Telemetry**: An ambiguous-name exit now journals the candidate count instead of recording `ambiguous=0`, and `miss` / `empty_target` are no longer conflated with genuine empty results.

### Changed
- **Release Metadata Gate**: `tests/scripts/version_check.sh` rejects a `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`, or tag version that disagrees, and runs in both CI and the release workflow.

## [1.3.6] - 2026-12-04

### Changed
- **Strict Memory Schema v5 & Clean-Break Upgrade Policy**: Bumped `MEMORY_SCHEMA_VERSION` to `5`, renamed `memories_fts_v2` to `memories_fts`, removed the unused `memory_meta` table and legacy `mem_row_sql` / `schema_compatible` historical probes, enforced `check_memory_version` in `eg dashboard`, and documented the Clean-Break Upgrades rule in `AGENTS.md`.

### Removed
- **Deprecated CLI Aliases & Installer Shims**: Removed `eg memory` alias, `eg mem import --overwrite` alias, `eg dashboard --global` flag, legacy `agent-weave` / `aw` / OpenCode v1 migration shims in `scripts/install.sh`, and obsolete partial-schema tests.

## [1.3.5] - 2026-12-03

### Changed
- **Analytics-Driven Terminal Dashboard (`eg dashboard`)**: Redesigned the Ratatui TUI into four job-focused tabs (`1 Pulse`, `2 Efficiency`, `3 Reuse`, `4 Memories`) with pure-ASCII trend histograms, pillar token-ROI share bars, outcome/surface funnels, and actionable anomaly alerts.
- **Dynamic In-Memory Cross-Filtering**: Added interactive time-window (`24h`, `7d` default, `30d`, `All`), repository, agent, and surface (`cli`/`mcp`) filters with same-elapsed-time period deltas and small-sample (`< 5`) honesty guards across all KPIs, charts, and tables.
- **Journal, Reuse & Impact Consolidation**: Unified `usage.log` and dashboard ingestion on typed `serde` models, folded `eg-judge` process transport into `judge.rs`, eliminated redundant mode/corpus wrappers, and unified reverse-BFS impact and MRO resolution helpers.

## [1.3.4] - 2026-12-03

### Changed
- **Direct CLI/MCP Dispatch**: Collapsed the intermediate `CommandRequest` DTO and `from_cli` / `mem_mut` / `scope` adapters so `cli::Cmd` routes directly through `service::execute` for both CLI and MCP.
- **Strict Memory Schema v4 & Simplified Hygiene**: Enforced `PRAGMA user_version == 4` on `memory.db`, removed legacy v1–v3 auto-migration and redundant retry/HEAD-parser shims, and simplified `mem write` ref hygiene while preserving symlink/escape/.tmp/.engram/abs-path guards.
- **Dashboard & Codebase Consolidation**: Simplified `eg dashboard` to 3 tabs (`Overview`, `Reuse`, `Memories`) using native ANSI colors, unified `extract/` and `query/` helpers, and brought `src/` under 30,000 LOC (29,897 LOC vs 39,608 LOC baseline).

### Removed
- **Pre-write `--propose` / `--callees` & Persistent `eg-judge serve`**: Removed `eg reuse --propose` / `--callees` (use `eg search` + `eg reuse`) and replaced the persistent `eg-judge serve` MCP coprocess with one-shot `eg-judge` execution.

## [1.3.3] - 2026-12-03

### Changed
- **Build Engine Simplification**: Replaced incremental row carry-forward and delta propagation with a no-op fast path when no files changed and a clean parallel atomic rebuild otherwise.
- **Staleness & Telemetry Deduplication**: Unified file freshness checks across `eg reuse` and query staleness, shared latency percentile aggregation, and removed dead detector variants and redundant MCP cache layers.
- **Installer Consolidation**: Deduplicated JSONC comment stripping, JSON/TOML MCP configuration upserts, and post-install verification loops across all supported agents in `scripts/install.sh`.

### Removed
- **Ambient Memory & Write-Time Consolidation**: Removed ambient `memory:` blocks from `eg context`, `eg impact`, and `eg build`, 3-hop call-graph expansion in `eg mem query`, write-time Jaccard consolidation hints, `--expected-rev` optimistic locking, and `eg mem reindex` while preserving `MEMORY_SCHEMA_VERSION = 4` store compatibility.

## [1.3.2] - 2026-12-02

### Changed
- **Terminal Dashboard (`eg dashboard`)**: Replaced the embedded HTTP/HTML/CSS/JS web dashboard with a pure-Rust Ratatui + Crossterm terminal UI (`--local`, `--refresh-ms`, `--no-color`) backed by typed in-process data models, eliminating all listening sockets and web assets.
- **Codebase Cleanup**: Removed dead dashboard touch leftovers (`AggregatedData`, `resolve_store`, `store_ids`, `resolve_single_ref`), deduplicated memory revision write/validation helpers (`note_digest`, `is_active_duplicate`, `normalize_body_and_meta`), and removed stale `#[allow(dead_code)]` attributes.

## [1.3.1] - 2026-11-30

### Added
- **MCP Root Discovery**: `eg mcp` now falls back to MCP `roots/list` when `initialize` omits `rootUri` and the client declares `capabilities.roots`, infers the workspace root from `paths[]` (`reuse`) and `refs` (`mem_write`) arguments, and records missing-root errors to `~/.engram/usage.log`.

### Changed
- **MCP Profiles**: Removed `eg mcp --all-tools`; default `eg mcp` exposes the 13 core tools (`path` removed) and `eg mcp --compact` exposes 10 essential tools (promoting `symbols` and `mem_touch`, removing `path`).
- **Memory Store (`MEMORY_SCHEMA_VERSION = 4`)**: Consolidated onto the single Unicode FTS5 index (`memories_fts_v2`) and removed legacy `memories_fts` dual-indexing overhead, with automatic v1/v2/v3 -> v4 migration.
- **Installer Hardening (`scripts/install.sh`)**: Added JSONC comment-stripping for Zed `settings.json`, auto-creation of `~/.claude/CLAUDE.md`, git/index gating on the Zcode `UserPromptSubmit` hook, `root` parameter & `--compact` CLI fallback guidance, 13/10 MCP verification, and stale `eg mcp` PID warnings.
- **Code Quality & Consolidation**: Consolidated `clean_git_command`, `walk::contained_path`, `walk::read_bounded`, and `insert_revision` helpers; decomposed oversized handlers and replaced raw cache tuples with named structs.

- **Dashboard (`eg dashboard`)**: Compressed to a strictly read-only 5s auto-refresh UI (`index.html`, `style.css`, `app.js`), removing SSE `/events` and `POST /api/memory/touch`.

### Removed
- **YAGNI Sunset**: Removed `eg path`, `eg monitor`, `eg audit`, `eg mem triage`, `eg mem restore`, `eg mem delete --retire`, `--format markdown` export/import, `eg reuse --coverage`, `eg reuse --deep-callee`, `eg mcp --all-tools`, `eg mem reindex --embed`, `eg mem query --legacy`, `EG_JUDGE_MEM_HINT`, and obsolete design/report/script artifacts.

## [1.3.0] - 2026-11-30

### Added
- Post-edit diff impact (`eg impact --diff [--staged]`): maps `git diff -U0` hunks to indexed symbols, classifies `[body-only]` vs `[signature-changed]`, separates statically affected tests (`is_test = 1`) from production callers, and surfaces guarding memory notes and scoped reuse hints.
- Git co-change mining (`SCHEMA_VERSION = 13`, `eg impact --co-change`): mines recent non-mega-commits (`co_count >= 3`, `P >= 0.35`, cached by `HEAD` SHA in `meta.co_change_head`) into `co_changes` and surfaces non-AST co-changed files.
- Compact MCP mode (`eg mcp --compact`): exposes 9 essential agent tools (`tools/list` `-44.7%` bytes), moves `usage` out of default core tools, and compresses `skills/engram-first/SKILL.md` with a `Verify-Once-and-Stop` rule.
- Line-cost scouting tags (`[<N>L]`) in `search`, `symbols`, and `context`, plus bounded AST body retrieval (`eg context --body [--max-lines 80..200]`) with repo-root containment.
- Cache-aware token accounting (`Raw Context Tokens Avoided` + `Cache-Weighted Equivalent` at `0.05x–0.10x`) in `eg usage` and Dashboard, 3 read-only process-waste checks in `eg audit` (`process.repeat_query_loop`, `process.stale_burst`, `process.unused_core_tools`), and `--max-bytes` / `512`-byte ambient memory caps.

### Changed
- Unified `eg-judge` coprocess management (`serve --dtype f16` in `src/memory/judge_proc.rs`) across memory embedding, consolidation hints, and `eg reuse --judge` (`MCP`), removing legacy `owl-int4` fallback in `mem reindex --embed`.
- Updated `scripts/install.sh` to deploy default 14-tool MCP schemas for Antigravity and `--compact` (9-tool) profiles for Claude Code, Claude Desktop, OpenCode, Codex, Grok, Zcode, and Zed.
- Synchronized CLI, MCP, and architecture documentation (`cli-reference.md`, `usage.md`, `agent-integration.md`, `health.md`, `getting-started.md`, `concepts.md`, `evaluation.md`, `code-index.md`, `memory-store.md`).

## [1.2.4] - 2026-11-29

### Fixed
- Dashboard `Real-Time Graph Navigation Invocations`:
  - Widen `recent_graph_window` from `50` to `200` entries and filter `state.recentQueries` before slicing to `FEED_LIMIT` (`10`) so `Scope`, `Agent`, `Status`, and search filters surface matching queries across the full retained window with accurate empty-state feedback.
  - Fix `explainToolArgs` for `path` (`args.name` + `args.to`) and `impact` (`args.file`), fix `shown: 0` fallback in `createQueryRow`, and keep `state.recentQueries` consistent on live SSE events.
- Installer (`scripts/install.sh`):
  - Update OpenCode MCP registration to OpenCode v2 schema (`mcp.engram` directly with `environment` instead of nested `mcp.servers.engram`).
  - Add post-install verification gate checking MCP stdio handshake (`initialize` + `tools/list`), per-agent JSON/TOML schemas, ZCode hook array shapes, `opencode mcp list` recognition, and `AGENTS.md` invariant injection.

## [1.2.3] - 2026-11-29

### Added
- Incremental `eg build` acceleration while preserving `SCHEMA_VERSION = 12` compatibility:
  - Stable file and symbol ID preservation (`match_stable_ids`) paired with per-file `ResolvedInterface` diffing and bounded fixed-point propagation across `MRO`, `class_fields`, `module_stars`, `module_exports`, and one-hop inbound callers, eliminating transitive re-extraction on body-only hub edits.
  - Copy-on-write cloned SQL delta commits (`std::fs::copy` + `ON CONFLICT(id) DO UPDATE` + `fsync` + atomic `rename`) for small incremental edits (`delta_files * 4 <= total_files`), validated by a read-only `sqlite_master` allowlist and ownership/mode checks with automatic full-rebuild fallback.
  - Per-mode `eg build` journal telemetry (`noop`, `delta`, `full`) and stratified `eg audit` latency budgets.
  - `bench/build_bench.py` reproducible multi-corpus benchmark harness and a 200-step seeded multi-language differential fuzzer.

### Changed
- `eg build` reads `.git/HEAD` and worktree `commondir` directly (removing `git status --porcelain` from the build write lock), while `eg doctor` reports working-tree dirty status lazily.
- Read-only index opens (`open_for_query`, `try_open_index`, `probe_old`, `attach_old_index`) enforce `PRAGMA trusted_schema = OFF` and `SQLITE_DBCONFIG_DEFENSIVE`.
- Build-time memory hints query repo-local guarding notes for disk-changed files only, sanitized via `crate::query::sanitize` and capped at five hints.
- Extended `tests/scripts/write_path_check.sh` with a dedicated SQLite-open confinement check (`SQLITE_OPEN_READ_WRITE`, `SQLITE_OPEN_CREATE`, `Connection::open(`).

## [1.2.1] - 2026-11-28

### Added
- Memory self-healing lifecycle:
  - Write-time `--refs` hygiene in `eg mem write` / MCP `mem_write`: normalizes repo-internal absolute paths and rejects `.tmp/`, `.engram/`, `..`, `.gitignore`-matched paths, symlink escapes, and external absolute paths on `durable` notes unless `--scope session`, `--confirm` (`confirm=true`), or `ENGRAM_MEM_HYGIENE=0`.
  - `eg mem triage` / MCP `mem_triage`: deterministic classification of broken and modified memory anchors with bounded read-only git rename/split evidence and code-index symbol candidates, plus read-only triage badges and suggested CLI actions in `eg dashboard`.
  - Soft-retire and restore (`eg mem delete --retire`, `eg mem restore`, MCP `mem_retire` / `mem_restore`, `eg mem get --include-superseded`) and optimistic concurrency (`--expected-rev` / `expected_rev`) across `mem_write`, `mem_touch`, `mem_delete`, and `mem_retire`.

### Changed
- Redesigned `eg dashboard` into a 3-tab minimalist layout (`Telemetry`, `Anti-Reinvention`, `Memory`).

## [1.2.0] - 2026-11-27

### Added
- `eg search` now uses tiered matching (`phrase -> AND* -> OR*`), falling back to `OR*` only when `AND*` yields zero hits, reducing single-token noise and false capping while evaluating caller counts only on the bounded result page.
- `eg audit` `quality.empty_results` now tracks `exit 1` (`NoResults`) misses across navigation, `search`, and `mem_query`, and `performance.p95` measures `exit 0` invocations gated on at least 20 latency samples.
- `eg mcp` caches read-only SQLite handles (index and memory stores) keyed by `(path, dev, ino, mtime_ns, len)`, evicts cached handles automatically before `build` and memory mutations, promotes `mem_touch` and `mem_get` to the 15-tool core surface, exposes `unresolved` and `stats` under `--all-tools` (22 total), and accepts an optional per-call `root` string override on `tools/call`.
- `eg reuse <paths> --coverage <class|unresolved|tests>` now supports scoping coverage detectors to explicit paths.
- Index schema advances to `v12` (and extraction revision `5`) to persist `module_exports` and `module_stars` across incremental carry-forward (preserving TypeScript barrels, default exports, aliased re-exports, and star re-exports) alongside covering indexes on `unresolved_calls`, `edges`, and `symbols`.
- Extraction and resolution now scope builtins and stdlib tables per language (Python, Rust prelude, TypeScript/JavaScript globals), support TypeScript `nested_type_identifier`, `export * from` barrels, bare `.`/`..` imports, `| null`/`undefined` unwrapping, qualified generic bases, Rust `type_item` and TypeScript `type_alias_declaration`/`enum_declaration`, and `Enum::Variant(...)` calls.

### Changed
- Consolidated memory-reference validation into a single exact-first `db::resolve_ref_detail` helper shared across `mem_query`, `audit`, and `dashboard`; unified path normalization into `normalize_repo_path`.
- Consolidated `eg-judge` binary/model discovery and bounded child execution into a single shared helper; expanded `eg reuse --judge` eligibility to `Low` and `Provisional` candidates across detectors plus `D3` (excluding `High`), matching the `finalize` tip.
- `eg usage` and `eg dashboard` now accumulate per-call `reuse` token savings instead of re-pricing aggregate counts; `journal::finalize` skips rotation locking and directory/mode calls on routine appends.
- `eg mem reindex --embed` now batches note embeddings via `embed_batch` (`eg-judge embed --stdin`) instead of spawning one process per note, `mem_query` runs on-disk ref staleness checks even when `.engram/index.db` is absent, `journal::finalize` skips global `~/.engram/usage.log` appends for ephemeral temp repositories, and `scripts/install.sh` propagates `EG_JUDGE_BIN`/`EG_JUDGE_MODEL` into generated MCP `"env"` blocks.
- `eg reuse` skips repo-wide `new_file_walk` on file/symbol scopes, gates `CorpusIndex` on target count, uses zero-allocation `LangFamily` and `RAW_CLIENTS` matching, honors path scope in `--coverage`, and applies stoplists symmetrically in `--propose`.
- Incremental `eg build` scopes `symbol_qualname_files` to changed qualnames, carries `olddb.symbols_fts` rows for unchanged files, short-circuits `syntax_stats` when `!root.has_error()`, eliminates per-node `Vec`/`TreeCursor` allocations in `push_children_rev`, and dispatches extraction dynamically by descending file size.

### Fixed
- Fixed `eg path <file>:<line> <target>` out-of-bounds panic and `pointer_span_ids` outer-container selection (now orders innermost non-module span first).
- Fixed `callees_transitive` positive-ID collision (`COALESCE(ds.id, -e.id)`), cycle amplification, and double CTE execution.
- Fixed `symbols_directory` rejecting extensionless directories named `ts`, `py`, `js`, or `rs`, and replaced unindexed `substr(...)` scans with indexed range predicates.
- Fixed `child.rs` >16 KiB stdout pipe deadlock and `coprocess.rs` wedged dead session / batch abort handling for `eg-judge`.
- Fixed Rust top-level `use` alias scoping (respecting local shadowing and module-scope calls), `emit_scoped_use_list` external-crate path fabrication, `src/lib.rs` vs `src/main.rs` module qualname collision, and `load_carried_inherits` incremental MRO parity.
- Fixed `ref_matches_target` matching file extensions and middle module segments, `graph_expand` non-determinism and unescaped `LIKE` queries, `secret.rs` prose false positives, `mem_export` Markdown `created_at` omission, `mem_reindex --embed` incremental backfill, and read-only compatibility on un-migrated v1 memory stores.
- Fixed `eg monitor` ephemeral filtering and Arrow-key `ESC` quit, dashboard `shown: null` and `mem_reindex` classification, `Allowlist` O(log N) lookup, and `journal::finalize` / `doctor` / `audit` N+1 SQL queries.

## [1.1.2] - 2026-11-27

### Added
- Python static resolution now unwraps `Optional[T]`, `Annotated[T, ...]`, `ClassVar[T]`, `Final[T]`, single-target `Union[T, None]` / `T | None`, generic classes and superclasses (`Generic[T]`), and quoted forward references, while keeping ambiguous multi-class unions unresolved.
- Python extraction and resolution now track typed `self.attr: T`, class-body/dataclass fields, constructor injection (`self.field = param`), local alias copies, module-level annotated constants, module-qualified constructor chains (`pkg.Cls().m()`), function/method/`@property` return annotations, MRO-inherited `self.field` lookups across files, multi-hop receiver chains (`obj.field.m()`), and `__init__.py` re-exports (`pkg.Cls.m()`, `from .sub import *`, and carried re-exports). Index schema advances to `v11` (and extraction revision `4`) to persist `symbols.return_type` and `class_fields` across incremental builds.
- `eg mem write --refs` emits non-blocking advisory warnings on `stderr` when local refs do not match any indexed symbol or on-disk repository file.
- `eg` navigation and `symbols` misses emit actionable command-boundary hints (`eg symbols <path>`, `eg search "<terms>"`, `eg context <name>`) without altering exit codes; `eg reuse` accepts contained absolute paths, advises scoping repo-wide scans when candidates are omitted, and suggests `--judge` when gray-band candidates and a local judge model are present.
- MCP `mem_export` exposes the `scan` flag for parity with the CLI.

### Changed
- `eg usage --global` now includes the `query resolution` breakdown alongside `engine health`, and `Reliability` surfaces `query misses` (`exit 1/2`) separately from operational crashes (`exit >= 3`).
- `eg audit --global` folds linked git worktrees onto their main repository and filters ephemeral temporary repositories, matching `eg usage --global`.
- `ENGRAM_SESSION` takes precedence over the process-scoped `MCP_SESSION` tag so multi-task MCP runners can attribute per-task sessions.
- MCP tool descriptions and schemas fix `impact` default `edges` (`calls,imports,inherits`), allow `reuse` `limit: 0` (count-only), clarify input boundaries, and forward exit-0 `stderr` notices (staleness warnings, cap notices, advisory tips) across navigation, search, memory, and reuse tools.
- `eg-first` skill and `install.sh` guidance update pre-task recall to targeted `mem_query` (`terms`/`--ref`/`--limit 5–10`), prefer MCP tools when configured, and reinforce scoped `reuse --judge`, immediate `eg build` on stale warnings, and `eg mem touch` after verifying modified refs.

### Fixed
- Eliminated `context` and `impact` latency spikes by caching `reject_tracked_eg_dir` (5s TTL, `.git/index` mtime invalidation, `GIT_OPTIONAL_LOCKS=0`), probing `memory.db` schema columns in one `pragma_table_info` query, skipping `PRAGMA synchronous = FULL` on read-only opens, filtering guarding notes by `kind` and `limit` in SQL with deterministic `MAX(anchored_at, created_at) DESC, created_at DESC, key ASC` ordering, removing per-ref `format!` allocations, reusing `symlink_metadata` mtime in staleness checks, and returning early in `count_then_page` when `total == 0`.
- Fixed false-positive `broken` memory refs on valid non-indexed repository files (`.md`, `.html`, `.toml`, `.sql`, `.json`) by falling back to contained on-disk file and `mtime` checks in `resolve_single_ref` and `check_ref_status_with_root`; normalized leading `./` and duplicate tokens in `normalize_refs`.
- Guarded `memory_embeddings` against un-migrated v2 memory stores missing the `embedding` column, eliminated the double FTS5 rebuild in `eg mem reindex`, and deduplicated `embed_text` across merged local/global `mem_query` calls.
- Dropped external `import pkg` module calls (`Outcome::Dropped`) from Python `unresolved_calls` so third-party libraries no longer inflate unresolved counts.
- `pointer_qualname` now strips the `kind` column from `eg symbols` output lines (`path:line kind qualname`).

## [1.1.1] - 2026-11-19

### Added
- `eg dashboard` opens on a new Overview tab (mission control): four KPI
  tiles (graph queries, avoided tokens, duplicate candidates, anchor
  currency), an alerts banner that appears only when memory anchors or a
  reuse scan needs attention, top repository and agent tables, and a live
  five-row activity stream fed by the SSE connection.

### Changed
- The dashboard is rebuilt on the Shibumi token set: the header collapses
  to an SSE transport beacon (Live/Syncing/Offline), a global repository
  scope select, the data-age chip, and the theme switch; the per-tab
  explainer banners are gone; selection uses inset rings and share bars sit
  as 3px tracks under each row. The client controller runs on one state
  object, and `T` toggles the theme outside text inputs.
- The MCP KPI footer drops its decorative prefix and reads `eg: {latency}ms |
  {N} items[ | ~{T} tokens saved]`; the hygiene gate no longer carries an
  emoji exception and now also rejects Unicode 13+ symbol blocks.

### Fixed
- Incremental builds on Windows no longer fail to publish the replacement
  index: the old read connection closes before the atomic rename, and the
  build lock rejects unlinked inodes and reports the holder pid reliably.
- Re-exported traits and interfaces now carry inheritance edges through
  preludes/index files; `export default foo;` identifier exports resolve for
  default imports; Rust `impl pkg::Type` targets with scoped type paths
  extract; deeply nested destructuring no longer recurses on the thread
  stack.
- Transitive callee listings collapse to one row per destination (strongest
  confidence wins) and no longer list a seed symbol as its own callee in
  call cycles; BFS path traversal and direct-caller ordering gained the
  remaining deterministic tie-breakers.
- Reuse detector D1 ranks confidence before raw overlap, D5 class coverage
  reports the lexicographically-first class as canonical, proposal
  candidates skip filesystem freshness stat, `eg reuse` with zero results
  prices zero tokens, and the judge child keeps `$HOME` after its env clear.
- Memory writes supersede expired session notes so revision chains stay
  connected, confirm FNV-1a hash matches against stored fields before
  reporting duplicates, and `mem import` preserves exported `created_at`
  dates; the MCP `mem_import` tool gained the `global` flag for CLI/MCP
  parity.
- Secret screening catches JWTs before a trailing sentence period, database
  URLs on the `redis://`, `rediss://`, and `mariadb://` schemes, and URLs
  that carry only a password.
- The dashboard Host guard rejects `0.0.0.0` (wildcard-loopback attacks),
  duplicate `Host`/`Content-Length` headers refuse the request, request logs
  sanitize ANSI escapes, SSE streams detect a half-closed client instead of
  spinning, the connection cap reserves slots atomically, and `eg monitor`
  reads the real terminal size and restores the terminal with `stty sane`.
- `eg doctor --invalidate` refuses tracked `.engram` directories before the
  reset, audit checks report the alias/value of the repository or family
  behind the worst finding instead of the first warning, journal pruning
  survives invalid UTF-8 bytes, and usage-log rotation holds a file lock
  across the size check and rename.

## [1.1.0] - 2026-11-15

### Changed
- Repository maintenance release: git history consolidated to one commit per
  release (merge commits and process bookkeeping removed; every release
  tag still resolves to the exact same tree), merged branches and a stale
  linked worktree removed, and the changelog section ordering corrected.
  No functional changes.

## [1.0.15] - 2026-11-15

### Added
- The dashboard header parity guard now covers the live feeds too
  (recent-queries and tool-profile tables), so a body edit that outlives
  its header fails CI instead of misaligning the rendered table.

## [1.0.14] - 2026-11-15

### Fixed
- Fifth adversarial pass over the lean rebuild: the unified agent table's
  Tokens Saved column read a nonexistent payload key (`tokens_saved`; the
  field is `saved_tokens`) and rendered ~0 for every agent; the card
  carried a stale 4-column graph-only header over the 5-pillar body; the
  pre-write feed kept a ghost latency cell after its header column was
  removed; the resolved-twins denominator counted over-cap repositories
  whose sample cannot prove absence (both sides of the fraction are now
  sample-complete-gated); the memory repos table still rendered always-on
  reliability badges.
- Monitor TUI parity: the memory tab drops the permanently "—" Session
  Recall line, the Reuse tab gates its ratio and preventable-LOC
  projection behind a measured scan, and the ratio carries the estimate
  marker.

### Changed
- Recent-feed column wording matches its capped semantics ("shown to the
  agent"); KPI tooltips disclose that `eg build` counts inside the graph
  tile; `repo_candidate_pools` is documented as path-keyed.

### Added
- Thead-vs-body column-count parity guard over every rendered table — the
  regression class that shipped twice (recent feed 8-over-7, agent card
  4-over-5) now fails CI instead of the user's eyes.

## [1.0.13] - 2026-11-15

### Fixed
- Round-4 verification over the lean rebuild: the unified agent table's
  savings column read a nonexistent `tokens_saved` payload key (field is
  `saved_tokens`) and rendered ~0 for every agent; its header carried the
  stale 4-column graph-only contract over the new 5-pillar body; the
  pre-write feed kept a ghost latency cell after its header column was
  removed; and the memory repos table still rendered always-on reliability
  badges.

### Added
- A thead-vs-body column-count parity guard over every rendered table, and
  stay-removed pins for the Preventable LOC tile and the pre-write feed's
  latency column.

## [1.0.12] - 2026-11-15

### Changed
- Lean rebuild (round-3 deletion mandate): Session Recall KPI, Semantic
  Judge tile, LIVE badge, and worktree sub-rows removed (permanently
  unmeasured or presentation-only); avg latency dropped (p95 carries the
  tail); Preventable LOC merged into the Candidates subtitle; reliability
  badges render only when errs > 0; pre-write feed latency column and Top 3
  view options removed; the three per-tab agent attribution tables
  collapsed into one unified all-pillar table on tab 01.

## [1.0.11] - 2026-11-15

### Fixed
- Second adversarial round (verification of the 18-lens wave itself): the
  "N of M surfaced twins resolved" subtitle never rendered — the backend
  emits `surfaced` while the client read `surface_distinct`; and the count
  itself reported false resolutions (pairs from gated, unreadable, or
  over-cap repositories were counted merged with no merge happening).
  Resolution now counts only sample-complete repositories (pool ≤ the
  25-candidate cap), pools are keyed by repository path so same-basename
  checkouts cannot read each other's pools, and the subtitle is pinned by
  an end-to-end JSON contract test.
- The memory dossier's "Never queried in current session" claim ships
  corrected to "Never recalled in the retained journal" (the counter
  derives from the journal window, not the session).
- The Δ badge titles its baseline date; a null percentile (calls without
  latency samples) renders an em dash instead of 0.0ms; the monitor TUI
  says "recorded" instead of "caught" and shows an em dash ratio with no
  memory activity.

### Added
- Contract pins: resolved_twins JSON keys end-to-end, judge rejection-rate
  template, reuse degraded banner, monitor detector line with coverage
  detectors, em-dash static placeholders, single-scan null baseline.

## [1.0.10] - 2026-11-15

### Changed
- Eighteen-lens adversarial audit over every displayed metric (the six
  canonical lenses each split into three independent checks). Fixes:
  Latest Scan no longer mistakes a proposal run for a scan and reads its
  "truncated" verdict from the journal instead of comparing against
  `args.limit`; "recalled N×" counts only successful lookups (a failed
  `mem_get` is not a recall); worktree sub-rows are graph-scoped to match
  their parent row; the CLI `--quality` judge counters skip zero-judgeable
  runs, matching the dashboard tile; the memory dossier stops interpolating
  `scope`/`source`/`kind` into HTML unescaped.
- Consolidation loop closes on the dashboard: the Latest Scan cell carries
  a pool delta against the previous scan (Δ badge), and the candidates KPI
  subtitle reports how many previously surfaced twins are absent from the
  current scan ("N of M surfaced twins resolved") — a successful merge no
  longer vanishes silently from the panel.
- Observability: unmeasured states render an em dash everywhere (latency
  tile, judge tile, recall tile static placeholders); detector pill
  tooltips disclose sample-floor provenance; the Search Hit Rate tooltip
  notes that misses can be healthy; the Anchor Currency tooltip states its
  freshness is bounded by the last `eg build`; the data-age stamp carries
  the retained-journal window in its tooltip; the monitor TUI renders every
  detector type present.
- Performance: repository discovery stats once per distinct root instead of
  once per journal line; touch-button `rev` values are number-coerced.

## [1.0.9] - 2026-11-15

### Changed
- Six-lens metrics audit (correctness/spec, security/trust,
  performance/reliability, test quality, API/observability,
  effectiveness/calibration) over every dashboard display. `/api/reuse`
  summary moves to schema 4: the never-rendered `confidence_counts`,
  `reason_counts`, and `sample_strategy` blocks are retired; `detector_counts`
  now counts every detector type present (D5 class-shape, D1L unresolved, DT
  test helpers were invisible to the filter pills).
- The Semantic Judge tile renders an em dash when the judge has never
  produced a verdict (zero-judgeable runs no longer count as runs) and adds
  the rejection rate — the judge's calibration signal — to its subtitle.
- Memory recall effectiveness is now measurable: repo/agent rows carry
  `memory_read_hit_rate_pct` (ok reads that returned content over all reads,
  `null` when unmeasured), rendered as a Read Hit Rate column.
- Unmeasured states no longer fabricate numbers: graph latency KPIs and the
  per-tool p50 render an em dash with no samples, the Anchor Currency tile
  no longer ships a static 100.0% placeholder, and gated/unreadable
  repositories surface a degraded banner on the Anti-Reinvention tab
  instead of silent "—" cells. The memory dossier stops reading
  `prev_category`/`prev_detail` — fields the payload never sent.

## [1.0.8] - 2026-11-14

### Added
- `eg reuse --judge` arbitrates gray-zone candidates as one NDJSON batch: a
  single `eg-judge` subprocess loads the checkpoint once, reviews up to 20
  pairs within a 256 KiB stdin/stdout cap and a 20 s deadline, and reports
  `eg: judge: reviewed N, rejected M` on stderr. Runs with no judgeable
  candidates print `eg: judge: 0 judgeable candidates` instead of staying
  silent. A `recipe.json` next to the checkpoint is passed through as
  `--recipe` automatically.
- Reuse journal lines carry a structured `judge` object (`reviewed`,
  `rejected`, `failed`). `eg usage --quality` aggregates the counters on the
  reuse row, and `/api/reuse` (schema 3) exposes `summary.judge`; the
  Anti-Reinvention tab gains a Semantic Judge tile reading that block.
- `EG_JUDGE_MEM_HINT=1` makes the `mem write` consolidation hint append the
  judge's semantic similarity, e.g. `(similarity=41%)`. Advisory only, off by
  default; any judge failure keeps the token-overlap wording.
- `scripts/install.sh` detects `eg-judge`, creates `~/.engram/judge`, warns
  about a missing checkpoint, and exports `EG_JUDGE_BIN`/`EG_JUDGE_MODEL`
  into `~/.zshrc`/`~/.bashrc` when absent.
- The dashboard's Anti-Reinvention tables report effectiveness instead of
  usage: Search Hit Rate (share of pre-write searches that returned a
  result, `null` when the row has no searches), Candidates rendered as
  "sampled / pool" — the top-overlap sample shown (at most 25 per repo)
  next to the repository's full candidate pool, e.g. "25 / 115", with an
  em dash for repositories the scan could not measure — and Latest Scan
  (newest ok `eg reuse` run with its size and a limit-capped marker).
  Candidate cards gain a "surfaced N×" badge when a twin was reported
  before and is still present. The usage-weighted `reuse_hits`
  "Duplicate Hits" column is gone: it summed per-run result caps, so a
  repository nobody scanned looked clean (mskit showed 10 hits while one
  controlled scan returns 95 candidates).

### Changed
- `eg-judge` v1.0.1: `--stdin` now reads newline-delimited JSON batches (one
  verdict line per pair, `index` on every line for multi-pair batches, 1 MiB
  payload cap), the `similarity` stdin shape is fixed to `{"text_a","text_b"}`,
  `judge-duplicate`/`judge-supersede` verdict lines carry `threshold`, and
  `bench --threshold` is validated. `eg reuse --judge` previously failed on
  every invocation because the binary had no `--stdin` flag and the
  similarity stdin parser expected the supersede shape.
- The deep-shared 10k reuse bench budget moves to 800 ms p95: the hosted
  macOS runner measures 520-537 ms on this bench (local Apple Silicon ~197
  ms), so the previous 500 ms gate failed CI on main for every merge.
- git probes (`tracked-engram`, build walk, meta head/dirty) strip `GIT_*`
  environment variables: an `eg` command inside a git hook inherited the
  hook's `GIT_DIR` and inspected the hook repository instead of its own.
- `eg usage` states the anti-reinvention line honestly: "N duplicate
  candidates surfaced" instead of "N duplication warnings caught", and the
  candidate total is Ok-only (exit 1/2 scans surfaced nothing), matching
  the dashboard. Unmeasured states render an em dash instead of a default
  100%: zero graph calls, zero worktree calls, and zero-search repository
  rows no longer display as perfect scores.

## [1.0.7] - 2026-11-14

### Added
- The dashboard header carries the brand logo with a theme-aware pair:
  `/logo.svg` (dark badge) on dark and the new `/logo-light.svg` (white
  badge on the light token palette) on light, toggled in CSS with no
  JavaScript involvement; the favicon stays theme-independent.
- Brand SVG assets (dashboard favicon, dashboard logo, repo-root icon and
  logo used by the README) now parse as strict XML — the previous
  `--refs` comment text was an illegal double hyphen inside an XML
  comment and broke `<img>` rendering of the header logo.

### Changed
- `eg usage` savings now count only successful calls (exit 0): empty (exit 1)
  and ambiguous (exit 2) results no longer price into `Estimated Token
  Savings`, matching the dashboard summary; totals for sessions with
  empty-result or ambiguous calls decrease accordingly.
- `eg usage --global` now applies the same truthfulness rules as the global
  dashboard: linked worktrees fold into their main repository's row, and
  repositories under the OS temp tree stay hidden, so both surfaces list the
  same repositories from the same journal.
- The MCP `reuse` tool defaults `min_confidence` to `low` when the argument is
  omitted, matching the CLI default; the usage journal records `low` instead of
  an empty string.
- Documentation faces state the real contracts: the `docs/health.md` automation
  prompt passes the `mem write` key as a positional argument (no `--key` flag
  exists), `docs/cli-reference.md` documents 20 tools behind `--all-tools`
  (7 extended memory tools), and the `eg mem` help plus the README maintenance
  list include `touch` and `reindex`.
- The MCP telemetry footer examples in `README.md` and `docs/agent-integration.md`
  show the current footer format: latency, `N items`, and
  `~T tokens saved vs file reads`.
- `eg mem write --touch` re-asserts the invocation's TTL (`expires_at`) and
  refreshes `created_at`; it no longer moves `anchored_at`, which stays owned
  by `eg mem touch`. Re-asserting a session note without `--ttl` applies the
  7-day default. Superseded and expired keys are unreachable by every touch
  path — `eg mem touch`, `mem write --touch`, and the dashboard's
  `/api/memory/touch`, which now answers 404/409 instead of re-anchoring a
  dead revision — and re-writing a dead key appends a revision (restoring its
  FTS rows) instead of reporting a duplicate while the dead row keeps its
  supersede chain.
- Vietnamese notes written in decomposed Unicode (NFD, e.g. macOS clipboard
  text) tokenize to whole syllables again; stores reindex their derived Unicode
  FTS automatically on the next write (tokenizer epoch 3).

## [1.0.6] - 2026-11-14

### Added
- Dashboard telemetry folds linked git worktrees into their main repository:
  one row per repository with a per-worktree breakdown behind an expandable
  row, and `from <main-repo>` provenance on Recent Queries feed rows and live
  SSE frames. The main root resolves from the worktree's `.git` pointer file,
  so no schema change and no git spawn are involved.

### Changed
- The global dashboard treats repository roots under the OS temp directory
  (`/tmp`, `/private/tmp`, `/var/tmp`, `$TMPDIR`) as scratch identities:
  probe fixtures and throwaway checkouts never reach the repository tables,
  and `eg dashboard` start drops their lines from the global journal. Local
  dashboards and `eg usage` keep their full history.

### Changed
- `eg reuse` now supports four confidence tiers: `low`, `provisional`,
  `medium`, and `high`; `--min-confidence` filters candidates and the summary
  reports each tier. `--limit` is 1..100, output adds a 30 KiB cap, and stale
  files downgrade confidence with a reuse-specific header.
- Phase 2 proposal mode: `--propose "<signature>"` with optional `--callees`
  matches indexed canonical symbols without creating a file. Proposal runs are
  journaled as `mode=propose` and can be judged.
- Phase 3 allowlist: a current memory note keyed
  `reuse-allow/<target>-><canonical>` suppresses an intentional pair; stale
  refs invalidate the note, High candidates are never suppressed, and
  `--show-suppressed` exposes the count. MCP allowlist writes require
  `confirm=true`.
- Phase 4 coverage: `--coverage class,unresolved,tests` adds D5 class-shape,
  D1L unresolved-call, and DT test/production detectors, off by default.
- Security hardening: journal pruning rejects symlinks and rewrites atomically;
  MCP `mem_import` rejects traversal paths and `reuse-allow/` keys; allowlist
  writes reject `--global`; judge and reuse output escape bidi/format controls.
- Reuse quality fixes: stale/unknown freshness caps every tier at Low; D3 is
  capped at Medium; scan output sorts by confidence first; D2 indexes name
  tokens with a generic-token stoplist; coverage requires shared class methods,
  rejects paths, and uses deterministic canonical selection.
- Phase 5 judge: `--judge` restores optional local `eg-judge` arbitration with
  a 15 s deadline, process-group termination, environment clearing, a 64 KiB
  stdin/stdout caps, path containment, and a closed verdict whitelist. Source
  is passed through stdin, never argv. Any failure leaves static output
  unchanged and emits one stderr note.
- `tests/scripts/reuse_oracle.py` adds McNemar discordant counts, p-value,
  power, and MDD against a baseline prediction file.
- Path typos and absolute paths are rejected explicitly; file, directory,
  `file:line`, and unique symbol scopes resolve before the scan. Directory
  matches stop at a path-component boundary, and ambiguous bare names list
  their candidates with exit 2.
- Freshness distinguishes `fresh`, `stale`, and `unknown` (new file, 16 MiB
  hash budget, walk/stat/unsafe path, or deleted file). Unknown pairs downgrade
  to `low`; empty scopes emit `eg: freshness unknown (<reason>)`.
- Caller counts are distinct production callers (`COUNT(DISTINCT src_id)`,
  self/test excluded), shared by `eg search` and `eg reuse`.
- `mem touch` and `mem write --touch` use `max(anchored_at, created_at)` for
  ref staleness; `[stale-ref] [modified-ref]` clears after verification.
- The Phase 1 surface temporarily removed `--judge`; Phase 5 restores it with
  the hardened protocol above.
- Reuse journal lines carry `mode`, `truncated`, and typed `reuse` counts;
  dashboard candidates carry `confidence` and `reasons`. `guarded_out` now
  counts explicit guard rejections instead of a hardcoded zero.
- `eg reuse --explain` appends `detector=D#; reasons=[...]`, with candidate
  reasons covering caller-callee, same-name subsets, zero-name, size
  imbalance, stale/unknown freshness, and unsafe paths. CLI, MCP, dashboard
  JSON, and journal candidate IDs escape control characters.
- Empty reuse output is `eg: reuse — 0 duplication candidate(s) found`.

## [1.0.5] - 2026-11-12

### Added
- Unicode-aware project memory: `memories_fts_v2` folds Vietnamese diacritics
  (`remove_diacritics 2`), maps `đ` to `d`, and keeps the legacy ASCII index so
  1.0.4 continues to read and write. Reads use the new index only after a clean
  reconcile and fall back to legacy otherwise.
- `mem query --since/--until` half-open UTC windows (`YYYY-MM-DD`,
  `YYYY-MM-DDTHH:MM:SSZ`, or `@unix-seconds`), also on `mem export`.
- `mem query --explain` causal `why:` labels without scores or note bodies;
  `--local` project scope; `--legacy` diagnostic override.
- `eg mem reindex` rebuilds the derived Unicode index; the write open repairs
  rows written by older binaries in 5,000-row chunks.
- `mem export --scan` advisory suspected-secret report on stderr.
- Suspected-secret detection now uses provider prefixes, length bounds, and
  token boundaries, so ordinary words such as `task-1` are accepted.

### Changed
- `mem touch` help now states that it refreshes `anchored_at`; `mem write
  --touch` refreshes `created_at` (last assertion). The architecture page
  defines both timestamps.

## [1.0.4] - 2026-11-11

### Added
- `eg audit` is a read-only health report over the retained journal, index
  snapshots, and memory refs. It separates `status` (pass/warn/critical) from
  `data_status` (sufficient/partial/insufficient), applies fixed windows and
  hard floors plus a baseline, and exposes a versioned JSON document for the
  daily automation. Repositories are printed as aliases; `--reveal-paths` is
  human-only. The command is excluded from journaling and never prunes,
  rotates, or writes.
- The audit standards and the daily ZCode automation were documented in
  `docs/health.md` (removed in v1.3.1). The daily note uses a fixed path-free template and
  is written with journaling disabled.

### Changed
- `eg doctor` now computes its index facts through a shared read-only
  snapshot. Its printed output is unchanged.
- Indexed-path staleness rejects absolute paths, `..`, backslashes, symlinks,
  and non-regular files before reading, so a hostile index cannot probe
  outside the repository.

## [1.0.3] - 2026-11-11

### Changed
- Reuse candidates now carry per-candidate usage: each `eg reuse` run
  journals the surfaced `symbol->canonical` pairs (capped at 25) in
  `args.candidates`, and the dashboard aggregates `reuse_count` and
  `last_reused_ts` from the retained journal. Tab 02 cards show
  "surfaced N× · last used <date>" (or "never surfaced in retained journal").
- Both live feeds (Recent Queries on tab 01, Pre-Write Discovery on tab 02)
  show only the newest ten rows, with a "Showing X of Y" counter; the full
  journal stays queryable through the CLI.
- Command lists now say what the tool did in plain words ("Find who calls
  _read", "Look for duplicate code in every file") instead of raw JSON or
  "(all paths)"; the raw arguments stay available in the cell tooltip.
- The Anti-Reinvention filter bar no longer carries a free-text search box;
  repo, detector, and view filters remain.
- Memory and reuse lists collapse to a view selector: Memory defaults to the
  10 notes with the latest activity (created, verified, or recalled), with
  Top 3, Most used, and All available; Reuse defaults to the 10 candidates by
  canonical call-site usage, with Top 3 and All. Each list shows
  "Showing X of Y", and memory cards now carry `created`, `recalled N×`,
  `last used`, and `verified` timestamps instead of a bare recall badge.
- The dashboard now renders only server payloads and tells the truth about
  every number. The client-side aggregate mirror (including its 10x-off token
  coefficients) is deleted; KPIs refresh from a bounded scheduler instead. The
  Session Recall KPI counts tagged sessions only, per-tool savings are
  success-only (`sum(tool saved) == saved_tokens`), D3/D4 carry an evidence
  label instead of a fabricated 100% overlap, and payloads declare
  `schema_version: 2`, `generated_at`, `window: "retained_journal"`, and
  `*_estimated` flags. Memory payloads are `{notes, degraded, errors}` so an
  unreadable store is visible instead of rendering as empty. The monitor TUI
  reads the canonical tool keys (real p50/OK%/saved), reports its real version,
  and shows "—" for recall when nothing is tagged.
- Interaction fixes: agent drill-down can no longer blank the console
  (`switchTab` allowlists its keys), filters survive SSE refetches, selection
  is keyed by stable ids, and a log shrink or rotation emits a named SSE
  `reset` event instead of replaying the journal. Memory Verify (formerly
  Touch Anchor) addresses one store by canonical `memory.db` path, requires
  the displayed revision (409 on skew, applied atomically), and refreshes a
  new `anchored_at` column (memory schema v2, additive) instead of rewriting
  `created_at`. Refs in stores without an index are `unverified`, not broken.
- Security: the dashboard binds loopback only, rejects foreign `Host` headers,
  sends CSP/nosniff/frame-ancestors headers, refuses cross-origin or
  non-JSON Touch requests, removes the wildcard CORS header from `/events`,
  caps connections/headers/journal lines, and contains snippet paths to the
  repository root. All inline event handlers are gone in favor of delegated
  listeners.
- Performance: the reuse detector scan is cached on index mtimes (2.2 s cold,
  ~2 ms warm), journal parsing is cached per log generation, snippets read
  only the requested window, and `/api/reuse` is fetched only when its tab is
  active.
- Accessibility: full tabs pattern (ARIA state, roving tabindex, arrow keys),
  keyboard-activatable rows and cards, live-region announcements for state
  transitions, visible focus rings, reduced-motion guards, AA contrast fixes,
  and truncation for long refs/args.

### Fixed
- Integration-test fixtures now delete their temporary repositories on drop.
  A full `cargo test` run previously left ~6,000 `eg-*` directories (933 MB) in
  the system temp dir; the MCP suite left another eleven per run.
- Usage entries of deleted scratch repositories no longer reach the dashboard or
  `eg usage`. The staleness predicate originally keyed on the linked-worktree
  flag, which benchmark temp roots never set; benchmark builds now pass
  `--no-journal` so they stop writing these lines at all.
- Deleted repositories now vanish from every telemetry surface. One staleness
  predicate decides it all: an entry whose absolute repo root is no longer a
  real directory is dropped by every reader (CLI global summary, dashboard APIs,
  Recent Queries, the SSE stream, and `eg monitor`'s live feed) and purged from
  `usage.log` on the next `eg dashboard` or `eg doctor` run. A path that has
  been replaced by a symlink counts as gone, since the journal records
  canonical paths and the symlink aliases a different repository. The same
  rule retires the `(unattributed)` bucket: identityless legacy lines and
  relative-path test artifacts are pruned and skipped, and an invocation that
  resolves no repository is no longer journaled at all, so totals contain only
  live, attributed calls. The active-worktree KPI can no longer count deleted
  worktrees, and dashboard responses send `Cache-Control: no-store` so a
  long-lived tab never reuses a stale asset bundle.
- Agent attribution now recognizes the calling CLI. `CLAUDECODE`,
  `CODEX_TOOL_CALL_ID`, `ZCODE_MANAGED_PACKAGE`, `ZCODE_APP_VERSION`,
  `ZCODE_PROCESS_LABEL`, `OPENCODE_CLIENT`, and `ZED_ENVIRONMENT=worktree-shell`
  are read as markers, with agent markers taking precedence over editor
  markers; `ENGRAM_AGENT` still overrides every marker. `TERM_PROGRAM=zed` is
  deliberately ignored, since Zed sets it for terminals a person opens too.
  Caller names are canonicalized, so `antigravity-client`, `claude`, and
  `CLAUDE_CODE` resolve to one slug each. The dashboard tags the `user`
  fallback with hover help: no marker was detected, so the invoker may be a
  human terminal or an unidentified agent.
- Anti-Reinvention tab: the Semantic Judge tile now reports the real judged-run
  count instead of always zero, the detector card states the implemented
  thresholds (D1 80%, D2 60%), and the excess-code subtitle marks the figure as
  an extrapolation from sampled candidates.
- `eg build` refuses the filesystem root with a usage error (exit 2) instead of
  trying to create `/.engram` and failing later with an opaque I/O error. An MCP
  client that reports a `rootUri` of `/` used to reach the second case.
- `eg mem` commands reject an explicit `--root` that cannot resolve, instead of
  silently falling back to the global store.
- D2 no longer reports two functions that merely share a signature. Similarity
  is measured on the symbol names instead of the signature-dominated token bag,
  and numbered siblings in one file (`find_best_d1` / `find_best_d2`) are treated
  as a family. This removes the `check_d3`/`check_d4` and `find_best_d1`/
  `find_best_d2` classes of sibling pair.
- Usage lines for calls that resolved no repository are marked
  `"attribution":"no_root"`, and the dashboard files them under `(unattributed)`
  instead of `workspace`, so a repository actually named `workspace` stays
  readable.
- `eg` resolves the project root once per run and hands that path to the arm and
  to the journal. Previously both resolved separately, so a command could succeed
  and still be logged without a repository.
- One repository identity replaces the per-surface guesses. `src/repo.rs`
  resolves a canonical root, a subdirectory now resolves to its work tree root
  instead of inventing a repository named after the directory, and the journal
  writes the canonical path. The dashboard keys `repo_aggs` by that path and
  shows the directory name in `display`, so two checkouts sharing a name stay
  apart. The `"workspace"` and `"repo"` fallbacks in the journal, dashboard,
  monitor, and reuse panel are gone.

### Added
- `eg usage` prints a `Savings basis` line splitting the token estimate by tool
  family. The reuse coefficient dominates that estimate, and the single total no
  longer reads as measured savings.
- `eg reuse --judge` explains a no-op run: when no candidate falls in the 45-75%
  band it says so, instead of returning silently as if a verdict had been given.

### Changed
- The pre-rename `aw` compatibility layer is gone. `AW_AGENT`, `AW_SESSION`,
  `AW_ARM`, `AW_NO_JOURNAL`, and `AW_GLOBAL_DIR` are no longer read, `.aw/` is
  no longer skipped during discovery, and the one-shot migration of
  `.aw/memory.db` and `~/.aw/memory.db` is removed with its test. Migrate a
  store that only exists under `.aw/` before upgrading; this release does not
  read it.

## [1.0.2] - 2026-11-10

### Added
- `eg reuse --judge`: sends candidates with 45-75% overlap to a local `eg-judge`
  binary and appends its verdict. Reads `EG_JUDGE_BIN` and `EG_JUDGE_MODEL`; a
  missing binary, missing checkpoint, timeout, or malformed answer leaves the
  static output byte-identical and prints one stderr note. Exposed on the MCP
  `reuse` tool as `judge`.
- Usage log field `"judged": true` on invocations that dispatched `eg-judge`
  successfully. The dashboard shows a `judge` badge on those rows and a
  "Semantic Judge" counter in the Reuse panel.

### Changed
- Companion repository `engram-laya` renamed to `engram-judge`; binary
  `eg-laya` renamed `eg-judge`, and the checkpoint variables are now
  `EG_JUDGE_BIN` / `EG_JUDGE_MODEL` with no legacy alias.

### Fixed
- Fixed clippy `unneeded_wildcard_pattern` warning in `src/query/analysis/unresolved.rs`.

### Fixed
- **MCP background embed (`bg_embed`)**: Do not cache failed passes (`LazyEmbedStatus::JudgeFailed`) in `completed_cache` when `eg-judge` fails or crashes so subsequent tool calls recover, and wait in `BgEmbedWorker::pause_guard` for any active `run_embed_pass` (`BuildLock`) to finish before foreground `build` runs.

### Documentation
- Grounded canonical specs and guides in peer-reviewed research papers (RepoReuse, Zero-Mem, Agent Zero Memory, Agent-Native Memory Systems).
- Removed 185 non-shipping historical baseline snapshots and archive drafts from `docs/archive/` and `docs/baselines/`.
- Updated cross-references across `CONTRIBUTING.md`, `AGENTS.md`, and GitHub templates to canonical architecture paths.

## [1.0.1] - 2026-11-09

### Added
- `eg reuse --deep-callee`: extends the D1 callee footprint to second-hop
  callees (weight `0.5`), catching wrappers that forward through an
  intermediate helper.
- `eg mem write` near-duplicate guard: at 80% Jaccard token similarity the
  write appends an advisory hint naming the existing key and suggesting
  `--supersedes`. The note is still written.
- `eg mem query` call-graph expansion: when `.engram/index.db` is readable,
  query terms seed a bounded `calls` traversal (depth <= 3, decay
  `0.5^depth`) so notes anchored to downstream callees surface. A missing
  index falls back to plain FTS5 ranking.

### Changed
- `eg reuse` builds inverted posting lists for callees, token pairs, and raw
  clients above 1,000 symbols, replacing the per-target corpus scan with
  posting-list candidates. Output is unchanged; a parity unit test compares
  the indexed and flat detector results.
- `eg reuse` folds caller counts from the call edges it already loads instead
  of running a correlated count subquery per symbol.
- `eg reuse` skips the unresolved-call span index when the index has no
  unresolved call rows.

## [1.0.0] - 2026-11-09

### Highlights & Official Release

- **Official Open-Source Release**: `engram` (`eg`) reaches v1.0.0 with unified single native binary architecture.
- **USP 1: Sub-2ms Deterministic Graph Navigation**: Tree-sitter AST indexing for Python, TypeScript, JavaScript, and Rust with SQLite FTS5 search and content-addressed incremental builds.
- **USP 2: Real-Time Anti-Reinvention Engine**: Pre-write interface discovery with caller weighting and post-edit duplicate detection across 4 structural detectors.
- **USP 3: Zero-Token Layered Memory**: Code-anchored persistent project and global memory with SQLite BM25 + recency/ref fusion.
- **Native Web Dashboard & TUI Monitor**: In-process HTTP SSE dashboard and terminal streaming monitor with zero Python dependencies.
- **Model Context Protocol (MCP)**: Conforming stdio server for Claude, Cursor, Antigravity, Grok, Zcode, and OpenCode.
- **Security & Confinement**: Strict write confinement to `.engram/` and `~/.engram/`, rejection of Git-tracked repository state, POSIX 0700/0600 modes.

### Changed — project rename: `engram` / `eg` (2026-11-09)

- The package is now `engram` and the installed command is `eg`. The crate
  compiles into one native binary with every subcommand, including
  `eg dashboard` and `eg monitor`.
- Confinement directories move to `.engram/` and `~/.engram/`. A pre-rename
  `.aw/memory.db` or `~/.aw/memory.db` is migrated automatically on the first
  memory read or write when the new store is absent; the legacy file is copied,
  never moved, so a downgrade keeps working. Indexes are not migrated: `eg build`
  rebuilds them.
- Environment variables use the `ENGRAM_` prefix. `ENGRAM_NO_JOURNAL`,
  `ENGRAM_SESSION`, `ENGRAM_GLOBAL_DIR`, and `ENGRAM_AGENT` resolve the legacy
  `AW_*` spelling as a fallback, so existing privacy opt-outs and global-store
  overrides keep applying.
- The MCP server identifies itself as `engram`, the KPI footer carried a
  decorative emoji prefix (removed in a later release), and CLI output
  prefixes read `eg: ...`. The routing skill moves to
  `skills/engram-first`, and the installer provides clean configuration for all running agent hosts.
- Security hardening: repo-local `.engram/` state that is tracked in Git is
  rejected with exit 2 (`eg: security: ...`) to block committed memory
  injection, `~/.engram/` is created `0700` with `0600` stores and journals on
  Unix, and `eg doctor --invalidate` unlinks symlinked entries instead of
  traversing them.

### Added — portable memory exchange (2026-11-09)

- **`eg mem export --format markdown`**: renders current notes as fenced
  Markdown (`@@ engram-note <slug> @@`, one-line JSON front-matter, body,
  matching closer) so durable memory can be reviewed in pull requests and
  versioned in Git. JSONL stays the default and keeps its restore contract.
- **`eg mem import <path>`**: symmetric restore from a Markdown or JSONL export,
  or stdin (`-`). The command parses at the service boundary, validates every
  note, and writes the batch in one transaction. Imported rows carry
  `source=import` and render `[imported]`.
- **Reject-on-conflict import**: a key whose local content differs is skipped
  and the command exits 2 unless `--force` (alias `--overwrite`) opens a new
  revision. Identical content is a no-op.
- **`procedure` note kind**: the closed taxonomy is now `decision | gotcha |
  fact | task | procedure`, with dashboard badge/filter support.
- **MCP**: `mem_import` joins the `--all-tools` surface (repo-relative path,
  project store only); `mem_export` gains a `format` argument. CLI and MCP
  success payloads stay byte-identical.

## [0.5.3] - 2026-11-09

### Added

- **Memory touch & anchor freshness refresh.** Added `aw mem touch <key>` subcommand and `mem_touch` MCP tool to refresh note timestamps without creating new revisions. Added `--touch` flag to `aw mem write` to refresh timestamps when content hash matches.
- **Reference filter & empty query normalization.** Added `--ref <path_or_symbol>` parameter to `aw mem query` and `mem_query` tool to filter candidate notes by exact code reference target. Normalized empty string terms in `mem_query` to fall back to listing current notes (`effective_all = true`) with exit code 0.
- **Broken vs. modified reference distinction.** Clarified stale reference statuses by distinguishing between missing targets (`[stale-ref] [broken-ref]`) and targets modified after note authoring (`[stale-ref] [modified-ref]`).
- **Ambient memory co-retrieval and guard hints.** `aw context <name>` now co-retrieves active gotchas and decisions referencing the target symbol. `aw impact <file>` displays warnings when modified files are guarded by architectural decisions. `aw build` emits non-invasive stderr notes during incremental builds when modified files touch guarded areas.
- **Three-pillar dashboard redesign & redundancy elimination.** Aligned web dashboard tabs 1:1 with the three core USPs: Tab 01 strictly owns Code Graph Navigation (graph metrics, sub-ms latency, avoided reads, graph SSE stream); Tab 02 strictly owns the Anti-Reinvention Engine (D1–D4 detectors, snippet diff triage, pre-write helper discovery feed); Tab 03 strictly owns Zero-Token Project Memory (Read:Write ratio, Session Recall Rate, Anchor Currency Rate, Guarded Hotspots, and Action Center with 1-click Touch).
- **Dashboard Action Center with 1-click Touch.** Web dashboard Action Center alerts on broken and modified references with 1-click touch action calling `POST /api/memory/touch`.

## [0.5.2] - 2026-11-09

### Added

- **Global telemetry default with backlog streaming.** `aw dashboard` and `aw monitor` now default to machine-wide global telemetry (`~/.aw/usage.log`), providing cross-repository visibility by default. Added `--local` flag to scope down to the current workspace (`.aw/usage.log`).
- **Initial backlog replay in `aw monitor`.** Terminal query monitor pre-loads and streams the 15 most recent invocations on launch, eliminating blank screen confusion before live events arrive.
- **Agent caller attribution & tagging.** Invocations are automatically attributed to calling agents via MCP handshake `clientInfo.name` (e.g. `antigravity`), CLI environment variables (`AW_AGENT`, `ANTIGRAVITY_AGENT`), or fallback to `user`. Added dedicated `AGENT` column on terminal monitor and colored badge tags (`.agent-tag`) on the web dashboard.
- **Workspace & Agent workload comparative analytics charts.** Interactive horizontal comparative bar charts on the web dashboard for workspace distribution and agent attribution, tracking call volume, percentage share, reliability %, tokens saved, and last active timestamp with 1-click cross-filtering.
- **Automated orphaned worktree pruning.** Dual-layer cleanup for temporary or deleted Git worktrees: runtime filter immediately excludes missing worktree paths from metrics and charts, and physical disk pruning (`prune_deleted_worktrees_all`) purges orphaned records from `usage.log` during `aw dashboard` startup and `aw doctor`.

## [0.5.1] - 2026-11-08

### Fixed

- **Memory retrieval via code-anchored `--refs`.** `aw mem query` now indexes and retrieves candidate notes directly by `--refs` tokens even when the search query term does not appear in `key`, `tags`, or `body`, eliminating candidate drops for AST entity lookups.
- **Automated `[stale-ref]` verification across CLI and MCP.** `aw mem query` and `aw mem get` now automatically verify referenced files and symbols against `.aw/index.db`. If an anchor symbol/file has been removed or modified since the note was authored (`mtime > created_at`), the note is flagged with `[stale-ref]`, matching the contract documented in `README.md` and `docs/usage.md`.
- **MCP `build` incremental reuse hint delivery.** `aw build` over MCP now forwards `stderr` diagnostic hints (including `aw: reuse-hint:`) within the tool call response text when build succeeds (exit code 0), ensuring coding agents on MCP receive real-time anti-reinvention alerts.
- **Targeted incremental hint filtering.** `incremental_reuse_hints` now inspects `resolution.existing_ids` to evaluate only genuinely new or modified symbols, eliminating false-positive reuse alerts on carried symbols in dirty closures.
- **Intra-file duplicate detection in `aw reuse`.** Detectors D1 (callee containment), D2 (interface token overlap), and D3 (raw client bypass) now detect duplicate helper functions authored within the same file (protecting against multi-turn intra-file duplication), while ignoring overlapping/enclosing AST spans.
- **Symmetric D1 containment.** Callee footprint containment in D1 now uses symmetric containment $\max\left(\frac{|C(t) \cap C(c)|}{|C(c)|}, \frac{|C(t) \cap C(c)|}{|C(t)|}\right) \ge 0.80$ guarded by a size ratio ($2 \times \min \ge \max$) to catch both subset and superset duplicates.

### Added

- **Native Rust web dashboard: `aw dashboard`.** Pure Rust HTTP 1.1 +
  Server-Sent Events (SSE) server implemented with `std::net`, requiring zero
  Python and zero external web/async crates. Serves embedded static assets
  (`assets/index.html`, `style.css`, `app.js`) with a responsive 3-tab layout:
  1. *Telemetry & Operations*: QPS, p50/p95 latency, token savings, active repo
     breakdowns, and live-streaming error triage.
  2. *Anti-Reinvention Inspector*: Direct engine-driven D1–D4 duplicate
     detection with side-by-side source code preview panels.
  3. *Agent Memory Inspector*: Interactive layered local/global memory notes
     with real-time recall counts and verified index references.
  Accessible via `aw dashboard [--port 7890] [--global] [--open]`.
- **Native Rust terminal streaming monitor: `aw monitor`.** Real-time ANSI query
  event streaming monitor tailing `usage.log` with zero external dependencies.
  Supports repository filtering (`--repo <NAME>`) and error triage (`--errors-only`).
- **Global telemetry logging & multi-repo dashboard.** Dual-write telemetry to
  `<repo>/.aw/usage.log` and global `~/.aw/usage.log` (configurable via
  `AW_GLOBAL_DIR`), tracking repository attribution and Git worktree flags.
  Added `aw usage --global` (CLI and MCP) for machine-wide performance,
  active-repo breakdowns, and recent error triage. Updated `scripts/aw-dashboard`
  wrapper to invoke `exec aw dashboard --global "$@"`.

### Removed

- **Deprecated Python scripts.** Removed `scripts/aw-monitor` and
  `tests/scripts/render_dashboard.py`, fully standardizing on native Rust
  `aw dashboard` and `aw monitor`.
- **Documentation standardization & 3 USPs overhaul.** Complete public GitHub
  showcase landing page in `README.md` with badges, 3 USPs deep-dive (sub-2ms
  deterministic navigation, real-time anti-reinvention engine based on RepoReuse
  `arXiv:2609.35357`, and zero-token layered memory based on Zero-Mem
  `arXiv:2607.29377`), comparison matrix, 60-second quickstart, and 1-click MCP
  configs. Aligned task-oriented guides (`docs/getting-started.md`,
  `docs/usage.md`), CLI reference for 10 core commands matching schema v10
  (`docs/cli-reference.md`), agent integration and real-time telemetry
  (`docs/agent-integration.md`), sitemap (`docs/README.md`), and updated agent
  routing policy (`skills/aw-first/SKILL.md`).
- **Cross-project global memory: `aw mem --global`.** aw now supports a global
  memory store in `~/.aw/memory.db` (`$AW_GLOBAL_DIR/memory.db`) for developer
  profiles, personal preferences, and cross-project conventions. Transparent
  layered queries (`aw mem query`) simultaneously retrieve from both local and
  global stores with `[global]` badges and local key shadowing. Operations can
  be targeted explicitly to the global store via `--global` across write, query,
  get, delete, export, and gc, with full MCP parity.
- **Project memory: `aw mem write/query/get/delete/export/gc`.** aw now keeps
  agent-authored project notes (decision/gotcha/fact/task) in
  `.aw/memory.db`, a separate SQLite store with its own FTS5 index, revision
  chains, content-hash idempotent replay, and a deterministic resolver
  (BM25 + ref/token overlap + recency fusion). Notes are candidates, never
  proof: every mem command opens with the caveat line. Bodies cap at 8 KiB;
  the journal carries `body_len`, never body text. Design:
  `docs/architecture/memory-store.md`.
- **`aw mem export` JSONL backup.** stdout is pure JSONL (the caveat goes to
  stderr); restore = `mem write` replay, idempotent by content hash. This is
  the recovery path for the primary memory store.
- **MCP `mem_write` + `mem_query` join the default tool set** (owner decision
  OQ1); `mem_get`, `mem_delete`, `mem_gc`, and `mem_export` sit behind
  `--all-tools` (17 tools total, 13 by default). The `aw-first` skill gains
  a non-mandatory "Project memory" section.
- **Memory lifecycle (Phase 2, OQ2 default TTL 7 days).** `--scope session`
  expires after a TTL (`--ttl <SECS>`, default 604800 = 7 days) and drops out
  of every read once expired; `aw mem gc` now purges expired session notes
  (with their search-index rows) and superseded revisions older than 30 days
  clocked by `superseded_at`, printing
  `expired=N removed, superseded=M removed, durable=K rows`.
  `mem write --supersedes <key>` records a cross-key replacement in the same
  transaction (unknown target exits 1, same key exits 2);
  `mem query --all --include-superseded` lists replaced revisions tagged
  `[superseded]`.
- **Memory measurement (Phase 3).** `tests/scripts/mem_recall.py` (stdlib
  Python) measures `aw mem query` recall against the frozen 30-note/20-query
  oracle `tests/fixtures/memory/oracle-v2.json` with a Wilson 95% interval
  and a seeded negative control (gate: recall >= 0.8, shuffled mapping below
  the gate). First run: recall@5 = 1.000 [0.839, 1.000], negative control
  0.050 — see [Evaluation](docs/evaluation.md). Weight tuning stays gated on
  a sub-threshold oracle run.

### Changed (breaking)

- **`aw doctor --invalidate` keeps `.aw/memory.db`.** The reset removes the
  derived state (index, journals, locks, orphans) and preserves the primary
  memory store and its crash-recovery sidecars; `rm -rf .aw/` remains the
  one-command exit that discards memory too. `--help` documents the new scope.
  Graft-learning Decision B1 (`aw note add`) is superseded by this store
  (owner decision OQ6).

### Fixed

- **`aw resolve --stdin` journals non-zero batch exits.** A missing or
  ambiguous name returns exit 1/2 through the batch-output path, which now
  finalizes the pending journal line; `aw usage --quality` counts those
  invocations instead of dropping them.

## [0.5.0] - 2026-11-05

### Changed (breaking)

- **Schema v9; rebuild required.** An older index exits `5` on every query;
  `aw build` replaces it atomically. Removed: the `clone_groups` table and its
  five-line shingling pass, `symbols.cyclomatic/branches/nesting`,
  `files.loc/cyclomatic`, and the five-column `symbols_complexity_idx`
  (replaced by an `effective_loc` ranking key). A fresh build is smaller and
  skips the shingle pass.
- **`aw complexity` ranks by effective LOC only.** `--min-cyc`,
  `--min-branches`, and `--min-nest` are gone; rows print `path:line loc=N
  qualname`. `aw symbols --metrics` appends only `loc=`.
- **`aw clones`, `aw hotspots`, `aw report`, and `aw tests` are removed**, along
  with their MCP tools. Clone detection, git-log churn scraping (including the
  hardcoded fix-keyword list), the four-section report, and static test-reach
  candidates are outside the call-graph navigation core. `dead
  --exclude-tests` keeps the `is_test` classification.
- **Search no longer applies a morphology fallback.** A zero-hit query is not
  retried with derived stems (`rotation` -> `rotate`); prefix matching over
  identifier tokens is the documented behavior.
- **One dispatch layer for CLI and MCP.** `src/service.rs` owns root
  resolution, index opening, journaling, output rendering, and exit-code
  mapping. The MCP tool schemas and required-argument checks render from one
  declarative tool table, so the two surfaces cannot drift.
- **The usage journal line is serialized with serde_json.** The JSONL file
  keeps the same keys and format. The journal no longer refuses a symlinked,
  hardlinked, or FIFO `usage.log`: an append follows the path as given, so a
  repository that ships such a link can redirect the journal or block the
  writer. Treat repository-controlled `.aw/` entries as untrusted.
- **AST traversal uses an explicit work stack.** Nesting depth is bounded by
  the 1 MiB file cap, not the thread stack, so parse workers run on the default
  thread stack (the former 64 MB stack forcing is gone). Depth is no longer
  truncated at a nesting ceiling.
- **One build lock.** `RootLock` (a flock on the repository directory) is
  removed; `BuildLock` on `.aw/build.lock` is the single lock identity for
  builds and `doctor --invalidate`.

### Added

- `--explain` for `aw callers`, `aw callees`, and `aw context` appends the
  stored edge metadata: kind, confidence, site line, destination, grouped
  edge count, and a typed-receiver hint when a `type_ref` edge exists. It
  reports ambiguous rows as ambiguous and states that the candidate set is not
  stored. The flag is opt-in; default output is byte-identical and no schema
  change is required.

- `aw usage --quality` adds the empty-result split (`empty_ok` for exit 0,
  `empty_error` for non-zero), the capped-result count (`total > shown`), and
  the `empty_ok` percentage. It reads only fields already written to
  `.aw/usage.log`; the default summary and the journal schema are unchanged.

- `symbols.is_test` (schema v7 -> v8): test classification computed once at
  extraction from test paths (`tests/`, `test/`, `__tests__/`), test-shaped
  names (`test_*`, `test` + uppercase) and files (`test_*.py`, `*_test.py`,
  `*_test.go`, `*_test.dart`, `*.test.*`, `*.spec.*`), Rust `#[test]` and
  `#[cfg(test)]` ancestry, and TS `describe`/`it` scope. `aw tests`, the
  `dead --exclude-tests` filter, and the build-time `test_symbol_count`
  counter now read the column instead of repeating name-shape SQL, so
  Rust-attribute test functions (for example `fnv1a64_known_vectors`) are
  recognized without `test_*` names. Assert-family macro bodies
  (`assert!`, `assert_eq!`, `assert_ne!`, `debug_assert!`) now contribute
  call edges from their token trees, bounded per site.

**User impact:** `aw tests` finds attribute-only Rust test fns; `dead
--exclude-tests` drops the same rows the v7 heuristics dropped plus
attribute-classified tests. Callers that parse output see no shape changes.
**Required action:** run `aw build` to replace v7 indexes with schema v8.
Query opens on v7 exit 5.

- Typed Python receiver calls (`x.m()` with `x: cls`) now also emit an
  internal `type_ref` edge to the receiver's class. The incremental fast
  path's dirty closure follows that edge, so a method added on an ancestor
  class re-extracts carried callers and their MRO answer matches
  `aw build --force` instead of staying stale. The edge participates in the
  gap queries and in `aw dead` (a class referenced only through an
  annotation is not dead); `impact --edges` and callers/callees traversal
  keep their existing kinds. Output shapes are unchanged; edge totals grow
  by one per typed receiver call site.

- `aw impact <file>` in the default calls-only mode no longer answers a bare
  `0 impacting files found` when the target file has importers or
  inheritors. The empty result now carries the calls-only caveat header and
  a detail line with the counts, for example `0 impacting files found
  (calls only); 1 file(s) import and 0 file(s) inherit from this file —
  rerun with --edges imports,inherits`. Exit code stays 1. Consumers that
  match the old empty stderr byte-for-byte must accept the new
  no-results detail; non-empty results are byte-identical.

## [0.4.0] - 2026-11-05

**User impact:** faster fresh builds, broader dependency navigation, and more reliable incremental resolution.
**Required action:** run `aw build` to replace older indexes with schema v7. Query opens on v6 exit 5.
Consumers that parse output must review the query-shape changes listed below before upgrading.

### Removed

- `aw usage --verify` and its `--limit` flag, and the MCP `usage` tool's
  `verify`/`limit` arguments. `aw usage` (CLI and MCP) summarizes the journal
  only.
- The result-payload journal `.aw/usage-results.jsonl`: `aw` 0.4 no longer
  writes or reads pointer payloads. A file left by 0.3 stays on disk and can
  be deleted manually.

### Fixed — re-review hardening (2026-11-04)

- Incremental builds re-apply the inbound dirty closure after gap healing,
  invalidate ambiguous sites when a candidate is removed or renamed, and choose
  duplicate import candidates deterministically (`AMBIGUOUS` instead of an
  insertion-order pick). `load_carried` queries are chunked, and file reads are
  bounded at 1 MiB even if a file grows after discovery. Incremental and forced
  builds should agree on normalized edge sets.
- Source discovery rejects a tracked path whose ancestor is a symlink outside the
  repository root.
- Resolution fixes: assignment and arrow-parameter shadowing, nested
  `self`/`cls`/`this` parameters, ordered bindings at each call site,
  annotation-as-initial-binding, TS type annotations and `new C()`, Rust struct
  literals and `Self::new()`, scoped import aliases, default exports, and Rust
  inline-module aliases.
- Lock and journal files reject FIFO, device, symlink, and hardlinked targets;
  journal readers are regular-file and byte bounded. MCP validates JSON-RPC
  envelopes and does not answer notifications.
- Search counts the exact ∪ FTS union by symbol identity; impact ties use stable
  semantic fields; the trust contract lists
  capped, stale, ambiguous, empty, and safety/review exceptions.
- Root `lib.rs`/`main.rs` inline modules now use the crate-root namespace (`a`),
  not the file-module prefix (`lib.a`), so `crate::a` resolves consistently for
  file and inline modules. Duplicate module/symbol import candidates are
  reported as `AMBIGUOUS` instead of one arbitrary candidate.

### Added — transitive callers (2026-11-03)

- `aw callers <name> --depth N` follows the resolved reverse call closure up to
  N hops. Depth 1 keeps the existing output unchanged; deeper rows append
  `[depth=N]`. MCP exposes the same `depth` argument. No schema change.

### Changed — agent trust contract (2026-11-03)

- The `aw-first` skill now states that successful navigation output is ground
  truth for the fields it returns. `tests`, `dead`, and `unresolved` remain
  candidate-only. Source reads still gate behavioral claims, edits, safety, and
  review. No CLI, output, or MCP contract changed.

### Changed — project rename (2026-11-03)

- The package is now `agent-weave` and the installed command is `aw`. The
  index directory is `.aw/`, environment variables use the `AW_` prefix, and
  the MCP server identifies itself as `agent-weave`. Repository and
  documentation links move to `https://github.com/quy-doan/agent-weave`.
- Historical benchmarks recorded before 0.3.0 used the former name `kg`; the
  evaluation summary keeps those names only when quoting old artifacts.

### Changed — internal module layout (2026-11-03)

- `src/extract.rs` is now a facade over `extract/walk.rs` (AST walk) and
  `extract/resolve.rs` (global resolution). `src/query.rs` is a facade over
  `query/callgraph.rs`, `query/impact.rs`, `query/analysis.rs`, and
  `query/scope.rs`. Public crate paths and all output bytes are unchanged.
- `tests/scripts/write_path_check.sh` scans nested `src/**/*.rs` and its
  negative control covers a write inside a subdirectory.
- Production code no longer mutates process environment: `GIT_OPTIONAL_LOCKS=0`
  is set on each git probe, and the MCP `--no-journal` flag disables the
  journal through a process-local flag instead of `AW_NO_JOURNAL`.

### Fixed — query edge cases and diagnostics (2026-11-03)

- `Class.method` names now resolve as a qualname suffix when the exact name is
  absent (for example `aw callers Pointer.render`); several suffix matches
  still exit 2 with the candidate list.
- A single-token `aw search` keeps exact matches first and appends
  deduplicated prefix/compound matches, so `search run` still returns
  `run_build` after an exact `run` symbol.
- Ambiguous pointers keep the space before `[ambiguous]`, and `callees`
  renders the recorded target name for unresolved/ambiguous rows.
- `dead` rows carry the qualified name; `symbols .` and `symbols ./` cover the
  repository root without a `/` prefix.
- Path-scoped SQL binds its scope instead of escaping string literals and
  uses a sargable range predicate. Fresh v7 builds add the
  `symbols_file_path` secondary index, and `complexity --path` omits the
  forced complexity index so SQLite selects it. Existing v7 indexes remain
  compatible (the planner falls back).
- Usage and payload journal lines parse through `serde_json`, so quoted
  queries and escaped pointers survive. `stats`, `hotspots`, and `report`
  record real result counts, `resolve` records latency on its early exit, and
  `doctor` reports a build lock only while another process holds it.

### Fixed — Rust receiver and module resolution (2026-11-03)

- Rust method calls on `self`, typed parameters, and constructor-typed locals
  now produce call edges. `let x: Foo`, `let x = Foo::new()`, and
  `let x = Foo { .. }` type the receiver; `&`/`&mut` wrappers are unwrapped.
- `Self::assoc()`, `self::f()`, and `super::f()` resolve through the enclosing
  impl target or the module tree.
- Free functions inside an inline `mod` keep kind `function` instead of being
  labeled methods.
- When a receiver type is unknown, a uniquely named same-file method resolves;
  common stdlib/trait names and multi-match names stay unresolved instead of
  producing ambiguous fan-out.

### Fixed — build walk over ignored trees (2026-11-03)

- When `git ls-files` succeeds, `build` enumerates the repository-relative
  path list directly instead of walking the whole tree. Ignored trees such as
  `target/` and `node_modules/` are never traversed, so a large or unreadable
  ignored directory cannot slow or abort a build. `WalkBuilder` remains the
  fallback when git is unavailable.
- `build` still indexes tracked-but-ignored files, untracked-unignored files,
  and hidden files, and still skips `.aw/`, symlinks, directories, and files
  over 1 MiB.

### Removed — ineffective surfaces (2026-11-03)

- `aw api` and its MCP tool are removed. The `symbols.exported` column and
  extraction remain for schema compatibility; no CLI or MCP surface reads it.
- `search --kind`, `search --path`, and `search --exact` are removed. Base
  `aw search <terms>` and the identity fast path remain.
- The six `--exclude-generated` flags on `dead`, `clones`, `hotspots`,
  `report`, and `complexity` are removed. `files.generated`, `stats
  generated=N`, and the generated tag remain.
- `dead` stays as a command but is no longer routed by `aw-first`; it is
  candidate-only until a precision gate exists.
- Package version moves to `0.3.0` for the breaking CLI/MCP contract change.
  Schema stays v7.

### Changed — build performance (2026-11-03)

- Fresh builds create secondary indexes after the bulk insert
  (`schema_indexes.sql`); the final schema (index names and key order) is
  unchanged. The index file is about 4% smaller.
- The disposable `.aw/index.db.new` connection runs with
  `journal_mode=OFF`/`synchronous=OFF`; the finished file is fsynced before the
  atomic rename, so the published index stays durable.
- Meta totals come from one scan per table; insert paths borrow rows instead
  of cloning them; forced builds populate FTS from the in-memory extraction.
- Parse/extract collects error, decision, comment, LOC, and code-mask data in
  one tree walk, shares line bounds and metric tables across callables, and
  reuses one parser per worker.
- Resolution looks up a parent symbol kind through `by_qualname` instead of a
  reverse scan.
- No schema, stats-line, or query-semantics change. Query outputs are
  byte-identical except `aw stats`'s `db_bytes`, which reports the smaller
  index file. Best-of-7 `build --force` on the 2,025-file synthetic corpus:
  1.87 s vs 3.61 s baseline on a heavily loaded host (interleaved A/B); details
  come from an internal optimization report (original evidence unavailable publicly).

### Changed — schema v7

- `symbols.file_path` denormalizes `files.path`; `symbols_complexity_idx`
  covers `(cyclomatic, effective_loc, qualname, file_path, line_start)` so
  `aw complexity` tie-breaks by path, not insertion-order `file_id`.
- v6 indexes are not migrated: query opens exit 5 and `aw build` rebuilds.
  Fresh inserts and carry-forward both populate the column; `probe_old`
  rejects a v7-stamped index that lacks it.

### Fixed — incremental resolution and index validation

- Incremental Rust `impl Trait for T` resolves against carried
  traits/interfaces; qualified `crate::Trait` impl targets resolve.
- Root TS `index.*`, Python `from .. import X`, and Rust inline `mod` members
  resolve their imports/calls; Rust trait-impl exports no longer leak
  inherent private methods, while module-parent `pub fn` exports.
- A pre-manifest v7 index rebuilds instead of reporting an empty default
  `complexity` result.

### Fixed — import resolution and query consistency

- Python dotted imports keep every ancestor module edge; Rust crate roots,
  wildcard use trees, and single-segment module/symbol imports resolve; star
  imports heal after destination restore.
- Cross-file Rust impls and non-identifier TS mixin calls store unresolved
  `inherit` rows; `--context` per-site behavior is normative.
- `search --exact` bypasses FTS and journals no fuzzy miss; path scopes
  reject embedded `..` and root `api`; per-site empty reasons keep their
  suffix; nested `test_*.py` files are excluded from `dead`; `unresolved
  --names` has the standard staleness header and unlocated-row count.
- `effective_loc` uses comment-node byte coverage; TS `protected` is private;
  Rust trait and trait-impl methods of an exported type are exported.
- Gate commands select real tests; GT harnesses report Wilson precision.
- 1M-symbol `complexity` default is 6.9 ms via `meta.callable_count`;
  path scope is amended to a 250 ms budget (201 ms measured).

### Fixed — structural graph correctness and latency

- Rust imports: structural `use` trees (grouped, alias, `self`/`super`,
  wildcard, single-segment), `mod.rs`/`lib.rs`/`index.*` module mapping, and
  external-crate suppression. Star imports suppress unresolved names only on
  their own statement; deleted destinations become unresolved and restore
  when the file returns.
- TypeScript imports: `.ts/.tsx/.js/.jsx/.mts/.cts/.mjs/.cjs` and trailing
  `index` collapse to one module identity; default imports emit no symbol
  edge; `from pkg import mod` keeps only the canonical child edge unless the
  statement also imports a symbol.
- Exports: two-pass resolution exports methods of `impl Type` declared before
  `pub struct Type`; TS arrow exports and local `export { X }` are tagged;
  `api` covers interfaces.
- Metrics/complexity: TS const arrows use the arrow node for both metrics and
  line range; `complexity` excludes zero-metric trait signatures; schema v7
  orders ties by path with a covering index.
- Contract: import sites count once per statement; `--context` tags only
  function/method sites; `complexity`/`api` carry staleness and payloads;
  unknown directory scopes report `0 symbols in '<dir>' (indexed)`; `context`
  enforces its documented 50-row section cap; `timing_assert.sh` measures
  semantic exit codes with one interpreter.
- Latency: `tests` and `impact --depth>1` keep only the top-`limit` display
  set plus an exact distinct count; fresh build best-of-7 is 2.82 s on the
  2,025-file corpus (budget 2.91 s).
- Gates: committed real-corpus ground truth and harnesses for imports
  (40 pairs), tests (20 symbols), and inheritance (11 pairs), plus a
  Flutter-corpus build smoke; determinism dumps include schema-v7 columns
  and `unresolved_calls`.

### Added — dependency, test, and symbol queries (schema v6)

- `aw implementers <name>`: resolved inbound `inherits` edges; Rust
  `trait_item`/`function_signature_item` and TS `interface_declaration`
  extraction; same-file Rust `impl Trait for Type`; cross-file impls are a
  documented limit.
- `aw imports <file>`: outbound resolved imports for Python plain/dotted/
  relative/star, TS relative/side-effect/require, and Rust `use`/`mod`;
  unresolved imports are stored as `unresolved_calls(kind='import')`.
- `aw tests <name|file>`: reverse call-edge test candidates with explicit
  static-resolution caveats and depth/truncation reporting.
- `aw impact` gains `--edges calls,imports,inherits,all`, `--depth N`,
  `--context`, and `--explain`; the default grouped output is unchanged.
- `aw symbols <dir> --outline`, `aw files`, `aw complexity`, `aw api`, and
  `aw resolve --stdin`.
- `aw unresolved --names`: `path:line kind name` sites with the `kind`
  column and real site lines.
- `aw dead` now treats inbound imports/inherits as usage, excludes
  trait/interface signature methods, and supports `--exclude-generated`;
  test exclusion uses `tests`/`test`/`__tests__` segments and filename globs.
- Schema v6 additive: per-symbol `cyclomatic`/`branches`/`nesting`/
  `effective_loc`/`exported`, `files.generated`, and
  `unresolved_calls.kind`/`site_line`; the fast-path probe verifies every
  new column and the complexity index, and `metrics_version` invalidates
  formula changes.
- Generated-file tagging (path suffix or first-five-line marker) surfaces
  `generated=N` in `aw stats`.
- MCP tools added for `implementers`, `imports`, `tests`, `complexity`,
  `api`, `files`, and `resolve`; `impact`, `dead`, `symbols`, `search`,
  `unresolved`, `clones`, `hotspots`, and `report` gained their new flags.

### Fixed — bounded queries and structural analysis

- `dead` trait/interface parent exclusion is materialized and indexable:
  2,025-file corpus 15.57 s -> 0.14 s; 1M-symbol COUNT no longer scans
  symbols².
- Import edges are deduplicated and reconciled: one edge per
  `(source, destination, site)`, parent-package edges for dotted imports,
  no unresolved row when any candidate resolved, star/self duplicates
  removed.
- Inheritance ignores generic arguments and scoped-path leaves; lexical
  namespace/inline-mod bases resolve; AMBIGUOUS and unresolved `inherit`
  rows are written; Rust impl-trait edges no longer enter `class_bases`;
  Rust impl targets resolve by full qualname and reject tuple/pointer types.
- `aw tests` requires `function|method`, skips seed tests, normalizes `./`,
  and chunks BFS frontiers at 500 ids.
- `aw report --path/--exclude-generated` no longer crashes on the section-4
  alias; `complexity`, `api`, `files`, `unresolved --names`, and
  `symbols <dir>` use SQL LIMIT + COUNT; `symbols <dir>` is one query.
- `aw api` now reads the populated `exported` flag, includes signatures,
  accepts a file or directory path (root `.` stays rejected), and follows
  Python `__all__`, Rust `pub`, and TS `export` rules.
- `aw resolve` requires `--stdin`, enforces 1,000 names / 4,096-byte lines /
  1 MiB, journals count/candidate_limit, and MCP sets `isError`.
- `search --exact` uses the untokenized input (case-sensitive); `--path`
  inputs are validated (exit 2); empty results carry their caveats.
- `effective_loc` handles docstrings and block comments; Rust
  `non_comment_loc` recognizes `line_comment`/`block_comment`; Python
  `match_statement` is no longer double-counted; trait signature methods
  store zero metrics; generated marker scan no longer caps at 4 KB.

## [0.2.1] - 2026-11-02

**User impact:** fuller signatures, better call resolution, and lower no-op build cost.
**Required action:** run `aw build` to refresh old signatures; review pointer identity and grouped `impact` output in integrations.

### Fixed — accuracy, utility, and latency hardening

- Signatures capture the full multi-line parameter list (collapsed, capped
  160), stopping before the body; 500/3,039 truncated Python signatures on
  corpus A drop to 0. A one-time `signature_version` marker re-extracts old
  indexes without a schema bump.
- Lexical scopes: Python nested defs belong to the enclosing function; Rust
  inline `mod` and TypeScript `namespace` qualify members; module symbols no
  longer create false ambiguity when a callable shares the bare name.
- `super()`/constructor receivers and re-exported base classes resolve.
- Caller/callee/context lines carry the call-site identity; context callees
  dedupe by destination with `[ambiguous]`; `impact` defaults to one row per
  file (`--sites` restores sites); `dead` suppresses per symbol and gains
  `--exclude-tests`.
- Clones: hash prefilter, merge-before-`--min-lines`, longest-first ordering,
  and enclosing-symbol identity per span.
- Search: qualified-phrase and exact-name fast paths, acronym splitting,
  and a bounded stem fallback for zero-hit queries.
- `unresolved` reports distinct names, `internal=` gaps, and top names;
  hotspots count Python `elif`/`case` and TS ternaries and exclude
  comment-only LOC; `report` warns when sampled files changed; `stats` reads
  manifest counters in O(1).
- A no-op `aw build` skips the database write (2,201 files: 0.09-0.11 s to
  0.02-0.03 s, index byte-unchanged); MCP returns `-32602` for a missing
  required argument.

## [0.2.0] - 2026-11-02

**User impact:** symbol context, call paths, search, outlines, and clone candidates expand navigation beyond individual call queries.
**Required action:** rebuild older indexes with `aw build`; query opens reject incompatible schemas with exit 5.
Review the output-contract changes below if scripts consume query text.

### Added — `aw context <symbol>`

- One call returns the definition line with signature, direct callers, and
  direct callees (resolved `calls` edges only), with per-section showing
  counts and a first-line caveat. `--limit N` per section (default 10).
- Journal `args` gains `name` + `limit`; payload carries the displayed
  pointer lines; MCP tool `context` with G10 byte parity; contract-bump
  entry recorded in the spec.

### Added — `aw path <from> <to>`

- Shortest call path between two symbols over resolved call edges
  (`kind = 'calls' AND dst_id IS NOT NULL`): level-batched BFS, deterministic
  (FIFO frontier, neighbors ordered by `dst qualname, dst path, site_line`,
  multi-edges deduped to the smallest `site_line`, parent = first
  discoverer); `--depth N` (default 10, clamp 1-10).
- Output contract (contract-bump): first-line caveat
  `aw: path — resolved static edges only; dynamic dispatch may hide paths`,
  hop call-site pointers in path order (no cap — `path` has no limit
  surface, recorded deviation), final line
  `aw: chain <resolved qualnames> (K hops)`. Exit 1 negatives distinguish
  exhaustive vs depth-cap-truncated; exit 2 ambiguity names the failing
  endpoint (`as the from|to endpoint`).
- Journaled (`args` gains `to`; no `limit` key); payload
  per result line (`name` = the `from` argument; `usage --verify` unchanged).
  MCP tool `path` with G10 byte parity.
- Spec review: six independent Goldfish reviewers, 73 findings consolidated
  to 20, 2 fix cycles, round-2 APPROVE
   (internal review unavailable publicly); internally reported G17 gate
   evidence (original evidence unavailable publicly): 10/10 exact-byte fixtures,
  8/8 frozen GT pairs, 0.6-1.4 ms in-process best-of-7 across the 85k-symbol
  synth corpus and the 26-file self-index (spawn-inclusive wall < 10 ms).

### Changed — `aw search` readability

- Indexed text widened with `split_ident(path)` + `split_ident(signature)`
  tokens (derived data; schema stays v4; the FTS is repopulated at build
  end). Signature-only vocabulary ("usize", "option path", "any", "i64 vec")
  now retrieves the symbols that carry it — frozen gap set 6/6 improved,
  frozen G14 recall unchanged at 0.850 pre-rebuild; the shipped index
  measures 0.800 (23/28) — the G18(i) premise is corrected in the
  remediation.
- Search hit lines gain the stored one-line signature:
  `path:line qualname signature` (contract bump; empty signature keeps the
  12b byte shape). Payload/G10 parity unchanged.

### Changed — residual closures (2026-11-02)

- PEP 420 namespace-package imports resolve (longest indexed prefix).
- Empty `dead`/`clones` results now print the mandatory caveat on stdout.
- MCP `initialize` negotiates the protocol version with the client.
- Serial-vs-parallel build determinism tested via `AW_WORKERS`.
- GitHub Actions pinned by SHA in both workflows.

### Reverted — `aw search` docstring indexing (attempted)

- Attempted schema v6 `symbols.docstring` + FTS widening. Retrieval improved
  (prose-gap 5/6, G14 unchanged at 0.800) but the Stage 2c utility A/B failed
  (Grok tool calls +12%, OpenCode −9%) — reverted under gate G20's kill rule.
  Evidence retained internally; original Stage 2c evidence is unavailable publicly.

### Fixed — remediation (schema v5)

- Build abort on deeply nested source replaced by an explicit depth guard
  (8,192) and 64 MB worker stacks; 2,000-20,000 nesting now builds cleanly.
- `clones` pair generation bounded (64 regions/group, 20,000 pairs) with a
  lower-bound note — a shared license header no longer OOMs.
- `callees --depth N` now closes exactly N levels (was N+1).
- Fast path heals resolution gaps via schema v5 `unresolved_calls`: a new
  symbol re-extracts only the carried files whose unresolved names match.
- Rust `impl` methods scope to the impl type (grammar `type` field).
- Constructor calls emit edges to both the class and its constructor.
- MCP: 8 MiB frame cap, per-call panic isolation, `--no-journal` honored,
  `stats`/`build` newline parity.
- Grammar identity derived from `Cargo.lock`; `.git/index` no longer
  rewritten; broken pipe exits 0; tracked-but-gitignored files indexed;
  deterministic search tie-break.
- Bounded query cost: SQL LIMIT+COUNT (1.05M-edge callers 550 ms/109 MB ->
  0.14 s/7.4 MB; 1M-symbol search 1.02 s/162 MB -> 4.2 MB), work-queue dirty
  closure (4,000-chain edit 42.5 s -> 0.26 s), search terms cap 32,
  ambiguity render cap 50 with true total.
- Claims corrected: unresolved rate inverted (coverage 10-48% / unresolved
  52-90%), G14 0.800 on the shipped index (was 0.850 before), G13 -62.7%
  (was -64.8%), denominators (40 primary runs + 2 fills; 10-run second host),
  test count 105, self-index epoch-labeled.

### Fixed

- `tests/scripts/write_path_check.sh`: stale exclusion pattern (G5 was red
  on the committed tree after the qualified `std::fs::rename(crate::db::...)`
  refactor); `src/journal.rs` added to the aw_dir-scoped allowlist.
- `db::probe_old`: a v4-stamped index from the first landing
  wave (no `clone_groups` table) now disables the fast path and rebuilds
  fresh instead of failing carry-forward with
  `no such table: olddb.clone_groups`.

### Added — `aw symbols --outline`

- New `--outline` flag on `aw symbols <file>`: each line gains the stored
  one-line signature (first line of the symbol's node text, trimmed, hard
  cap 160 chars, no bodies). Default output (no flag) is byte-identical to
  the previous contract — contract-bump note: additive flag only, pointer
  shape unchanged, exit codes unchanged.
- Schema v4 (additive): `symbols.signature TEXT NOT NULL DEFAULT ''`,
  captured during the build parse phase at zero extra passes; carried
  forward by the fast path. Old indexes exit 5 with the rebuild hint
  (single normative version policy).
- Journal `args` for `symbols` gains the `outline` key (journal
  extension); MCP `symbols` tool gains the optional `outline` arg with G10
  byte-parity coverage.


### Added — agent-tooling design companion (docs)

- `docs/archive/designs/2026-11-01_p4-agent-tooling_amendment.md`: four agent-tooling
  features distilled from the pi-sherlock reference analysis — F1
  `aw symbols --outline` (signature column), F2 `aw search` (FTS5 symbol
  lookup), F3 skill hardening + drift gate, F4 `aw clones` (shingle
  candidates). Proposal spec-reviewed by an independent stateless Goldfish
  reviewer (round 1 NEEDS FIXES with 12 findings, round 2 APPROVE; record
  internal review unavailable publicly). OQ4a (signature text) and OQ4b
  (symbol-slice `search` deferral lift) approved by the owner 2026-11-01.
  Gates G13-G16 registered in the spec's Gate Registry. Implementation
  follows (F3 -> F1 -> F2 -> F4), one schema v4 bump for whatever survives
  the gates.

### Added — `aw search`

- New `aw search <terms>`: symbol-level FTS5 lookup — OR of prefix terms over
  camelCase/snake_case-split identifier tokens, `bm25()`-ranked. Output
  pointers `path:line qualname` (tier position empty — search hits are symbol
  identities, not call edges), standard cap/staleness/exit-code contract;
  empty terms exit 2, no match exits 1 with a reason line.
- Schema v4 (same bump as F1): standalone virtual table `symbols_fts`,
  repopulated by one pass from `symbols` at the end of every build (covers
  fresh and carried rows). No new dependencies (FTS5 is SQLite builtin).
- Journal `args` gains the `terms` key (journal extension); `search`
  joins the payload list; MCP `search` tool with G10 byte-parity.
- G14 gate PASS: mean per-query recall 0.850 on 20 frozen queries
  (pooled 24/28, Wilson 95% [0.685, 0.943]) —
  internally reported G14 evidence (original evidence unavailable publicly).

### Added — `aw clones`

- New `aw clones [--min-lines N]` (default 5): duplicate-block candidates —
  normalized 5-line-window FNV-1a shingles computed during the build parse
  phase (workers already hold the bytes — no extra reads), carried forward
  with the fast path; adjacent matching windows merged per file at query
  time; pair lines `pathA:startA-endA pathB:startB-endB` under the standard
  cap/staleness contract. Mandatory caveat first line: candidates, never
  proof. NOT payload-journaled (deviation: pair lines are not
  single pointers, `usage --verify` structural checks do not apply).
- Schema v4 (same bump as F1/F2): `clone_groups` + `clone_groups_hash`
  index. No new dependencies.
- G16 PASS: 10/10 seeded pairs, 0 spurious (bar >= 8/10, <= 20%); build
  overhead +23.2% interleaved-measured — owner amended the proposed 15% bar
  to 25% with INSERT-I/O attribution on record
  (internally reported G16 evidence; original evidence unavailable publicly).

### Changed — performance ceiling pass

Four changes, all measured on a 2,025-file / 7.9 MB synthetic Python corpus
(index 4.6 MB, same seed as the review baseline) plus the aw self-index; gates
`cargo test --locked` (91 tests), `cargo clippy -D warnings`, G2 self
precision/recall PASS.

- Query path: `PRAGMA quick_check` removed from `open_for_query` (full B-tree
  scan, 0.71-1.10 ms/MB measured, ran on every CLI open and every MCP tool
  call). Corruption now exits 3 via SQLITE_NOTADB/SQLITE_CORRUPT mapping with
  the unchanged contract message; `aw doctor` keeps `integrity_check`.
  `aw callers` best-of-7: 15.1 ms -> 7.6 ms; `aw unresolved` 13.9 -> 7.6 ms;
  latency is now flat at spawn floor + query regardless of index size.
- Build inserts: one transaction per build (500-row prepared statement batches
  retained; per-chunk BEGIN/COMMIT fsyncs dropped). Insert phase measured on
  identical row volume: 154 ms -> 55 ms; db phase 0.39 s -> 0.09 s.
- Parse+extract: parallel on `std::thread::scope` workers
  (`available_parallelism`, capped 8; no new deps, no unsafe, order-preserving
  merge). Parse phase 0.66 s -> 0.11 s; `aw build --force` wall 1.16 s ->
  0.27 s on the corpus, 0.43 s -> 0.13 s on aw self.
- Schema v3 (additive): `files.loc`, `files.cyclomatic` computed during the
  build parse phase; `aw hotspots`/`aw report` read the index instead of
  re-parsing every file per call. hotspots 409-781 ms -> 31 ms; report
  560 ms -> 44 ms. Behavior deltas: files deleted from disk are no longer
  silently skipped by hotspots; metrics are frozen at each file's last fresh
  extraction (changed files are always re-extracted by the fast-path rules).

### Added — navigation baseline and measurement harness (P0, f9d57b9..1ca1d0e)

- Frozen A/B baselines: 5 navigation task definitions (T1-T5), 30 verified
  ground-truth call sites on corpus-a, provisional top-10 pain list.
- D0 harness: `g` call logger (byte/call accounting both directions),
  `count.py`, `check.py` (precision/recall with AMBIGUOUS-candidate and
  dynamic-dispatch rules), derivation scripts, cold-run equivalence check.
- Grep-arm baseline: 12 tool calls / 49,224 bytes; P0 exit criterion passed
  (premise not weak).
- R0 independent review record (APPROVE after 1 fix cycle).

### Added — local call-graph navigation (9f75656..e72b9b0)

- `aw` Rust CLI (single binary, 5 pinned deps, `#![forbid(unsafe_code)]`):
  `build`, `callers`, `callees [--depth N]`, `impact`, `doctor`, `stats`,
  `hotspots`, `report`.
- Resolution algorithm: local module -> import alias map (with re-export
  following) -> receiver-class (self/this, constructor assignment, typed
  params, single-constructor fields, MRO over known bases) -> builtin table.
- Full-atomic-replacement builds with per-file fast path, flock build lock,
  FNV-1a staleness on the post-cap displayed set.
- Exit-code contract 0-7; response contract with caps and tier tags.
- Safety: zero network (Seatbelt/seccomp CI), Cargo.lock allowlist,
  write-path grep, tree-snapshot (content-hashed), proc-hygiene test.
- 54 tests; clippy `-D warnings` clean.
- Gate results on corpus-a (~102k LOC): G1 1.91s/21.4MB/1.9MB; G2 recall 29/29,
  precision 493/495; G3 p95 10.1ms; G6 -50% tool calls, -67% bytes.
- Independent review record (APPROVE after 2 fix cycles).

### Added — index statistics and repository reports (d9951ce..5034939)

- `aw stats`, `aw hotspots` (per-metric min-max normalization of
  cyclomatic + LOC + churn-90d + fix-density), `aw report` (4 sections).
- G7 rank-overlap 8/10 vs pain list (degraded: pain list provisional).
- G8 -67% tool calls on architecture questions (via `callees --depth`).
- `code-index` skill wrapper in the agent-skills repo (OQ2).
- Independent review record (APPROVE after 1 fix cycle).

### Added — TypeScript, JavaScript, and Rust indexing (2aeeb9d..7a99343)

- TypeScript/TSX and JavaScript/JSX grammars (one-commit upgrade rule);
  Rust grammar (rs-0.24.2).
- TS/TSX extraction: classes, methods, arrow-const components/hooks,
  `new` -> constructor redirect, `this`/`super` MRO calls, ESM imports
  (default/named/namespace/type), directory-based relative resolution
  (dot-stem safe), external-module drop rule.
- Rust extraction: functions, structs/enums/impls, `use` and `mod`
  declarations, `crate::` call paths, scoped identifiers.
- G2-corpus-b: 20/20 recall, 57/57 precision. G2-self (dogfooding): 9/10,
  14/14. Python regression green throughout.
- Independent review record (APPROVE after 2 fix cycles).

### Added — docs

- In-repo canonical spec + concepts brief under `docs/archive/designs/` (cross-repo
  references retired); GitHub community health files.

### Fixed — post-review

- Fast path: files with any call/import/inherits edge into a changed file are
  re-extracted (transitive dirty closure). Previously their copied edges died
  with the old destination ids and `aw callers`/`aw impact` silently lost
  results after any incremental build.
- Schema v2 (additive): per-file `files.unresolved` column;
  `unresolved_callee_count` is now an authoritative SQL total and no longer
  inflates monotonically on incremental builds.
- mtime keys use nanosecond precision; same-second, same-size edits no longer
  defeat the fast path or the staleness check.
- Build lock: orphan sidecar cleanup happens after the flock is held, so a
  second concurrent build can no longer delete the in-progress
  `index.db.new` of the build holding the lock.
- MRO resolution: multiple same-level matches (diamond) now emit an AMBIGUOUS
  edge as documented, instead of silently dropping the call site.
- hotspots: language-aware cyclomatic proxy (Python/TS/JS/Rust) and churn/fix
  filters over all source extensions, not `.py` only.
- `callers`/`callees`: no false ambiguous match when a symbol's bare name
  equals its qualname; `--max-parse-error-rate` is validated to [0, 1].
- README review-records table corrected (early cycles in-tree; later cycles live in
  commit history).

### Added — usage observability layer

- Result-payload journal: `.aw/usage-results.jsonl` — one self-contained
  JSONL line per successful pointer query (callers/callees/impact/dead/
  symbols) carrying the displayed set byte-identical to the stdout data
  lines plus index `built_at`/`source_rev`. Non-pointer tools and
  empty/ambiguous/error outcomes write none. Rotation (5 MB), opt-out
  (`AW_NO_JOURNAL` / `--no-journal`), and best-effort contract mirror
  usage.log.
- Session attribution: `AW_SESSION`/`AW_ARM` env tags ride every usage.log
  and payload line as additive fields — A/B attribution per task
  without transcript parsing.
- `aw usage --verify [--limit N]`: deterministic even-stride sample over
  payload entries; the index's staleness check separates CHANGED
  (unverifiable, never counted wrong) from OK/FAIL; unchanged files get
  structural checks (line bounds; `callers` also requires the queried
  name's bare segment on the pointer line). Report-only exit 0; exit 1 on
  an empty payload log. The MCP `usage` tool accepts optional
  verify/limit args (G10 byte parity preserved per invocation).
- `aw usage` payload section: entries/pointers totals and top-5 queried
  names by call count (demand map). `aw doctor` reports payload journal
  volume or its explicit absence.
- G11 gate (payload conformance) added to the Gate Registry: one payload
  line per successful pointer call, byte-equal pointers, verify FAIL=0 on
  fresh builds. Conformance run on the 3 GT repos (aw self / corpus-a /
  corpus-b): 594 pointers verified, FAIL=0; byte-parity payload-vs-stdout
  confirmed. Tests 91/91; clippy -D warnings clean.
- Support changes: index meta `built_at` now carries millisecond precision
  (the verify epoch comparison must not collide on same-second rebuilds);
  aw-self GT rows G01/G02/G07/G09/G10 refreshed after the journal line
  shifts (provenance in the GT file; G06 annotation corrected — the M3-era
  file mislabeled the Dead dispatch as Stats).

### Added — prebuilt index artifacts

- Dual-key fast path: (mtime, size) match carries as before; a (mtime,
  size) mismatch with same size AND matching FNV-1a content hash also
  carries — a restored `index.db` from a CI cache is reused without
  re-parse. Hash-carried rows get their stored mtime refreshed to the fresh
  checkout's stat (staleness contract stays truthful).
- Cost model: extra reads only in the restore case (one read+hash per file,
  parse+extract still skipped); the normal workflow pays zero extra reads.
- Dirty closure, parse-quality gate, and version-gate semantics unchanged.
- Restore-equivalence test: cache -> fresh checkout -> build carries all
  files, queries byte-correct, no stale flags, and a subsequent real edit
  still re-resolves via the dirty closure.

### Added — MCP stdio server

- `aw mcp`: newline-delimited JSON-RPC 2.0 server on stdin/stdout; 21 tools
  mapping 1:1 to CLI subcommands (doctor excluded — `--invalidate` stays a
  human-CLI maintenance action). Spawned by the agent host; aw still spawns
  no daemons. Zero network; writes confined to `.aw/`.
- Tool results return the CLI's byte-identical stdout text (G10 parity
  conformance is automated in tests/mcp.rs); ambiguous names carry the
  candidate list in the result text with isError (exit-2 semantics
  preserved); unknown tools rejected with -32602.
- J2: every tool call journals with `surface:"mcp"` (same journal
  schema); the server process itself is not journaled.
- Dependency policy (additive): `serde_json = "1"`
  joins the pinned set — the MCP boundary parses untrusted client JSON;
  `rmcp` rejected (tokio runtime tree contradicts minimal-dependency/no-daemon
  build semantics).
- Structural refactor: `run_build` moved to shared `src/build.rs` (CLI and
  MCP share it); ambiguous-name candidates now travel in
  `AwError::Ambiguous` instead of being printed mid-query (stdout stays a
  pure protocol/data channel on every surface).
- aw-self GT rows G02-G10 refreshed after the M3 line shifts (provenance in
  the GT file); G2 corpus-a 29/29 + 493/495, corpus-b 20/20 + 57/57 unchanged.
- Tests 76/76 (3 new MCP conformance tests); clippy -D warnings clean.

### Added — resolution recall

- `crate::a::b` calls now resolve when intermediate segments are plain
  namespaces (src/ layout without mod.rs): module-chain attempt first, then a
  direct qualname lookup under the crate root. Root cause of the G2-self G01
  gap was deeper: `dotted_chain` did not recognize the Rust `crate` keyword
  node, so whole `crate::` call chains were never recorded — fixed.
- Receiver typing (typed params, constructor assignments) now takes
  precedence over module interpretation for 2-segment calls: a local binding
  shadows a same-named module, matching Python scoping.
- aw-self GT rows G02-G10 refreshed after M1's line shifts (provenance noted
  in the GT file); G01 unchanged.

### Added — usage journal

- Every journaled subcommand appends one JSONL line to `.aw/usage.log`:
  ts, surface, tool, args summary (names/paths/scalars only — never file
  contents), result/shown/total, ambiguous count, exit code, latency, stale
  flag, aw version. Opt-out: `AW_NO_JOURNAL=1` or `--no-journal`. Rotation
  at 5 MB (one prior generation). Best-effort writes — journal failures can
  never alter output or exit codes.
- `aw usage` — journal summary: calls per tool, error/empty/stale rates,
  ambiguous pointer counts, p50/p95 latency. Read-only; no index required;
  exit 1 on an empty journal.
- QueryOutput carries `stale` (header fired on the displayed set) for
  journaling; `unresolved`/`symbols` record their own result counts.

### Added — query surface

- `aw dead` — dead-code CANDIDATES (zero inbound call edges, AMBIGUOUS-name
  aware) with a permanent first-line caveat: candidates, never proof.
- `aw unresolved` — per-file unresolved-callee counts, descending; exit 1 on
  full coverage.
- `aw symbols <file>` — one file's symbols as `path:line kind qualname`.
- Resolution fix: `from .x import y` inside a repo-root plain module resolved
  to ".x" (stray leading dot) and the call was misclassified as dropped
  external; root-level relative imports now resolve to the sibling module
  (fixture regression test added).
- Test-fixture fix: the shared fixture constants lost their indentation to
  Rust `\`-line continuations, so class bodies collapsed to top-level defs
  and method resolution was never exercised; fixtures are now raw strings
  (all 63 tests pass against the semantic fixtures).

### Changed — M0 re-baseline (Elephant/Goldfish cycle)

- All measurable gates re-run on the post-fix binary (internal M0 rebaseline
  evidence unavailable publicly): G1 0.47s/22.8MB/1.98MB, G2 corpus-a 29/29 + 493/495,
  corpus-b 20/20 + 57/57, self 9/10 + 14/14 (all matching pre-fix numbers —
  zero regression), G3 p95 9.8ms, G7 8/10.
- G2-corpus-b G02 row refreshed (corpus-b working tree moved; GT staleness,
  not a regression). G6/G8 A/B re-runs marked pending with rationale.
- README gates table updated to the re-baselined numbers.

### Skipped

- Stdio MCP server (original trigger): "CLI discoverability measurably
  fails" never occurred — the phase was skipped per its trigger rule, then
  ACTIVATED by owner decision (MCP-native demand), recorded as
  an additive dependency change.
- M5 additional languages (Go/Java/C#): trigger "real workload demand" not
  met — no such workload identified. Re-evaluable on request; the
  per-language template (grammar pin -> extraction -> fixtures -> GT -> G2)
  remains the playbook.

[Unreleased]: https://github.com/dmoreq/engram/compare/v1.3.2...HEAD
