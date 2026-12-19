# Changelog

All notable changes to engram are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versioning is
[Calm SemVer](https://calver.org) 1.x — breaking CLI, MCP, or memory-store
contracts bump the minor, while features and index-schema changes ship in a
patch because a version mismatch resets `.engram/index.db` by contract.

## Reading this history

- Start with [getting started](docs/guides/getting-started.md) for installation and rebuild steps, not historical rollout instructions.
- Entries describe their dated implementation snapshot. Later entries can supersede earlier schemas, limits, and output formats.
- Historical measurements and review verdicts below are internally reported, not new verification of this checkout.
  Original internal evidence is unavailable in the public distribution; this history does not make it publicly reproducible.
- Read [evaluation](docs/benchmarks/evaluation.md) for the public evidence summary and its limitations, not replacement original evidence.
- Internal evaluation corpus names are neutralized as `corpus-a` and `corpus-b`.

## [1.6.1] - 2026-12-19

### Added
- **Homebrew tap `dmoreq/tap`**: `brew trust dmoreq/tap && brew install dmoreq/tap/eg` installs the released binary. The Release workflow renders `scripts/homebrew/eg.rb.tmpl` and pushes `Formula/eg.rb` to `dmoreq/homebrew-tap` after each release (needs a `HOMEBREW_TAP_TOKEN` secret). The Getting Started guide documents the tap and the release tarballs.

### Changed
- **crates.io package name `egr`**: the name `engram` on crates.io belongs to an unrelated project, so the Cargo package is `egr`. Everything else keeps the `engram` name: library `engram` (`use engram::...`), binary `eg`, repository, MCP server id, `.engram/` paths, and env vars. Publishing stays off until `engram-judge-core` and `egr-judge` are on crates.io.
- **Judge dependency `egr-judge`**: the optional in-process judge crate from `engram-judge` is now the package `egr-judge` (same library `engram_judge`). Both judge dependencies pin tag `v1.3.0`.
- **README**: opens with a one-line value statement and a 30-second quick start with the demo GIF; benchmarks follow the usage sections.

- **Release binaries**: GitHub release tarballs and Homebrew packages include the in-process judge. Linux x86_64 binaries require glibc 2.39 or later.
- **Installation guide**: Added verified tarball installation, local v3 judge model setup, and agent configuration for an existing binary.

### Fixed
- **Installer**: `--skip-build` can use an existing `eg` on `PATH`. `--bin-only` leaves shell startup files untouched, unknown flags fail, and Gemini CLI and Antigravity setup requires an existing Gemini configuration directory.

## [1.6.0] - 2026-12-18

### Added
- **Graph-Guided Localization & `eg arch` (`SCHEMA_VERSION = 22 -> 23`)**: Added shared CSR graph (`src/query/graph_csr.rs`), Hybrid PPR on `eg symbols --ranked --seed` (BM25 teleport + `Class/Struct <-> Method` containment + convex git `co_changes` at `beta = 0.25`), Adamic-Adar 2-hop ego-graphs + `related types / traits:` on `eg context --hops 2`, and `eg arch` (CLI + MCP) for contracted Tarjan SCC + minimal Feedback Arc Set break sites (auto `--level file` under `--path`), Robert Martin coupling, `crossing hotspots` (`cyclomatic * churn * degree` with static `churn + 1` fallback), `largest files`, `AST_FLAG_PUBLIC_VIS`, `is_arch_code_file` production scoping, and structural slimming (`pass-through`, `single-impl`, `feature-envy`, `test-only`) with `--diff` guardrails. Exposed `context.hops` and `symbols.diff`/`symbols.seed` in `eg mcp --compact`.
- **AST Signals & Git Churn**: Added `symbols.cyclomatic`, `AST_FLAG_CALLBACK_REF` callback-reference veto, `#[cfg(test)]` scope propagation, `files.is_test`, and `files.churn` across a 500-commit `git log` window.
- **Dashboard `5 Arch` Tab**: Added a fifth tab (`5 Arch`) to `eg dashboard` displaying subsystem cycles, coupling hubs, crossing hotspots, `largest files`, and slimming `cut_loc` potential.
- **Antigravity Lifecycle Steering & `Stop` Hook**: Updated `integrations/antigravity/engram-sidebar/` (`hooks.json`, `hooks/hook.mjs`) with a Turn-0 MCP routing card, surgical `PreToolUse` inline-answer soft-redirect for pure symbol `rg`/`grep_search` calls (with immediate retry escape), verification-phase `reuse`/`impact` post-edit reminders with repo-relative paths, and a one-shot `Stop` backstop (`continuationActive`-safe).
- **Performance & Caching**: Added shared `JudgeSession`, `CsrGraph`, `ReuseCorpus`, `FileExtraction`, and dual `memory.db` in-process caches; pure-Rust `.git/HEAD` and `.git/index` (DIRC) fast-paths for `has_head_commit`, `git ls-files`, and diff/YAGNI scoping; parallel `resolve_call_sites`, batched symbol/edge inserts, zero-SQL `symbols --ranked`, and 5-minute TTL backoff on `EG_AUTO_BUILD` self-healing.

### Fixed
- **`eg stats` Edge Breakdown**: Included `type_refs` in global and scoped `eg stats` output.
- **YAGNI Orphan Veto**: Added `unresolved_calls` and `AST_FLAG_CALLBACK_REF` filtering before flagging diff-scoped orphan helpers.
- **Shell `eg` Chain & Path Classification (`integrations/shared/ledger.ts`)**: Recognized path-qualified `eg` binaries (`./target/release/eg`) and chained `eg` commands (`classifyShellAll`) so multi-step `eg build && eg reuse && eg impact` invocations record all subcommands accurately.

### Removed
- **Claude Code & OpenCode Sidebar Plugins**: Removed `integrations/claude-code/engram-sidebar`, `integrations/opencode/engram-sidebar`, `.claude-plugin/marketplace.json`, and Claude Code-only `panel-*` shared UI modules (`MCP`, `engram-first` skill, and rule registration for both hosts remain unchanged in `scripts/install.sh`).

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
- **Seven-era evidence consolidation**: [`docs/benchmarks/evaluation.md`](docs/benchmarks/evaluation.md) now indexes Eras 1–7 with separate protocols, and the README carries a reproducible multi-model summary.
- **Hardened `eg doctor` & `JudgeSession`**: `eg doctor` probes `eg-judge --version` with a 2 s cap (`>= 1.1.3` check) and reports `embedded=N/M`; `JudgeSession` uses bounded reader/writer `sync_channel(1)`, desync detection, idle reaping, and `/bin/kill` group cleanup.

### Changed
- `eg reuse --judge` drops legacy `probability` verdict fallback and `$EG_JUDGE_MODEL`/`--recipe` overrides, accepting signed cosine `[-1.0, 1.0]`.
- `scripts/install.sh` exports `EG_JUDGE_BIN` and `EG_ENGRAM_MODELS` into shell rc files and MCP server `"env"` maps.

---

## Older Releases (`v0.1` – `v1.3`)

See [docs/releases/CHANGELOG-1.0-1.3.md](docs/releases/CHANGELOG-1.0-1.3.md) for earlier release history.
