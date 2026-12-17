# Engram Telemetry, Log Compaction, Layer-2 Correctness, and Real-Time Sidecar v2

- Author: engram maintainers
- Status: In Review (Goldfish Reconciled)
- Date: 2026-12-17
- Target Repositories: `engram` (`eg`), `engram-judge` (`eg-judge`)

## Overview

This specification defines the end-to-end v2 upgrade of telemetry, log compaction, Layer-2 semantic judge integration, core correctness, and the real-time Antigravity/Claude Code sidecar (`engram-sidebar`). The design unifies token-savings accounting across all surfaces, surfaces real-time execution state (`pending/`, `build.lock`, `bg_embed`, `engram-judge`), aggregates parent and subagent conversations in `This Chat`, bounds per-repo log storage via tiered JSONL compaction (`usage.log` + `usage.rollup.jsonl`), and eliminates polling bottlenecks in the sidecar.

### Heilmeier Catechism

| Question | Specification Summary |
| :--- | :--- |
| Objective | Make `eg` and `eg-judge` telemetry accurate, real-time (`<= 450 ms` in-flight visibility), storage-bounded (`<= 2.5 MiB/repo` across `>= 365 days`), and directly actionable in `engram-sidebar`. |
| State of the Art | Measured on workstation: local `usage.log` averages `737.9 B/line` (`45.3%` in `args` bloat); global `usage.log` is `3.38 MB`; `eg session --json` takes `73.4 ms` per `2,000 ms` poll and triggers duplicate Node full-log re-parses; `hook.mjs` adds `~150 ms` per tool call; `engram-judge` (`0.9-8.7 ms` p50 Metal) drops device, load, cache, and veto telemetry over IPC; `flush_batch` can stall `22 min` on model failure. |
| New Approach | Strict Clean-Break `usage.log` v2 (`ts_ms`, sparse `args`, `net_saved_tokens`, `src_bytes`, `mem_keys`) + `usage.rollup.jsonl` (`1h`/`1d` buckets with 16-bin log-latency histograms) + `eg-judge` IPC telemetry & `SimilarityBatch` + `main.mjs` file-stamp/tail change detector + 4-tab sidecar (`Overview | Evidence | Engine | Tools`) with keyed DOM patching. |
| Impact | Users observe live progress during `build`/`reuse --deep`/`bg_embed`, honest net token savings & source compression ratios, Metal vs CPU fallback alerts, and active memory/directive usage across parent + subagent trees. |
| Risks | Schema clean-break resets existing `usage.log` and `judge-cache.jsonl`; `write_path_check.sh` and `500 LOC/file` hard limits require strict confinement of Rust file writes to top-level `src/db.rs`, `src/doctor.rs`, and `src/journal.rs`. |
| Cost | Hot-path journal append `<= 0.05 ms`; sparse query log line target `<= 280 B` (estimated, `reuse`/`build` lines `350-500 B`); total telemetry disk `<= 2.5 MiB/repo`; steady-state sidecar poll `<= 2 ms` Node CPU with `0` `eg` child-process spawns. |
| Timeline | 7 independent, buildable phases across `engram-judge` (Phase 1) and `engram` + `engram-sidebar` (Phases 2-7). |
| Metrics and Exams | Zero `hygiene_check.sh`, `write_path_check.sh`, `allowlist_check.sh`, `sync-sidebar-view.sh --check`, `cargo clippy -- -D warnings`, `cargo test --locked`, and `node --test` failures. |

### Prerequisites, Glossary & Architecture Overview

- **Code Index & Memory Docs**: See `docs/architecture/code-index.md`, `docs/architecture/memory-store.md`, and `docs/cli-reference.md`.
- **Environment & Paths**: `$ENGRAM_GLOBAL_DIR` defaults to `$HOME/.engram`; `$EG_ENGRAM_MODELS` defaults to `$HOME/.engram/judge/models`; `$EG_JUDGE_MODEL` overrides a single checkpoint dir; `<app_data>` is the host agent's local brain directory (`<app_data>/brain/<conv_id>/`).
- **Layer-1 vs Layer-2 Reuse**: `Layer-1` runs deterministic AST/graph reuse detectors (`D1` callee footprint, `D2` signature overlap, `D3` raw-client bypass, `D4` guarded pass-through, `D_AST` subtree hash, `YAGNI` orphan/single-impl). `Layer-2` runs semantic clone recall (`D5`) and gray-zone arbitration via the external `engram-judge` (`eg-judge`) ModernBERT bi-encoder over newline-delimited JSON (`NDJSON`) stdio IPC.
- **`bg_embed` & `veto`**: `bg_embed` (`src/mcp/bg_embed.rs`) is the in-process `eg mcp` background thread that lazily embeds main-repo symbols into `symbol_embeddings`. `veto` (`single_site_veto` and `sibling_veto`) suppresses false-positive behavioral mutants (e.g., negated conditions or sibling roles).
- **Host Sidecar Model (`Antigravity` & `engram-sidebar`)**: Host lifecycle hooks (`hooks/hook.mjs` on `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`) write per-conversation state (`pending/*.json` for in-flight calls, `ledger.jsonl` for host-timed tool kinds, `meta.json` for repo root and injected directives/recall cards) under `<app_data>/brain/<conv_id>/scratch/.engram_sidebar/`. The Node sidecar (`main.mjs` via `SidecarApp`) serves `public/app.js` and reads `eg session --json` + scratch state.

```mermaid
flowchart LR
    EG["eg CLI / eg mcp"] -->|append O(1)| ULOG[".engram/usage.log (v2, <=7d, <=1MiB)"]
    EG -->|compact under usage.lock| RLOG[".engram/usage.rollup.jsonl (1h/1d, <=1.5MiB)"]
    EG -->|batch update| ESTAT[".engram/embed-status.json"]
    EJ["eg-judge serve (NDJSON)"] -->|device, load_ms, veto, cache| EG
    HOOK["hook.mjs (Pre/PostToolUse, PreInvocation)"] -->|pending/, ledger.jsonl, meta.json| SCRATCH["brain/<conv>/scratch/.engram_sidebar/"]
    ULOG & RLOG & ESTAT & SCRATCH --> TAIL["main.mjs (Stamp/Tail Detector + Subagent Tree)"]
    TAIL -->|"eg session --json (on change) /api/session, /api/build"| UI["app.js (4-Tab Keyed DOM Patcher)"]
```

## The Problem

### Core & Journal Telemetry Defects
1. **Token-savings contradiction**: `src/mcp/format.rs` subtracts `text.len() / 4` (`output_tokens`) and prices `reuse` on `(shown, shown)`, whereas `src/journal/tokens.rs`, `src/dashboard/data/analytics.rs`, `src/service/session/recent.rs`, and `session_scope.mjs` sum gross `estimated_tokens_saved` without subtracting `output_bytes / 4`, credit `+500` tokens to 0-change no-op `eg build`, and credit full savings to intra-session duplicate queries.
2. **Broken Memory recall & kind metrics**: `src/dashboard/data/memories.rs` (`aggregate_recalls`) counts only `mem_get` and `mem_touch` without checking `exit_code == 0` or store scope, missing `mem_query`, `PreInvocation` hook injections (`--no-journal`), MCP first-call directives, and graph/reuse anchored surfacing. `src/dashboard/tui/views/memories.rs` queries non-existent `"convention"` instead of `"procedure"`.
3. **Deleted-file `resolve_ref_v6` false positive**: When a referenced file is deleted on disk before `eg build`, `src/db/query_state/refs.rs` falls back to `files.content_hash` (or symbol rows) in stale `index.db` and reports `RefStatus::Valid` instead of `Broken`.
4. **Silent `5 MiB` `judge-cache.jsonl` cliff**: `store_judge_cache` in `src/journal.rs` appends without deduplication; once size crosses `ROTATE_BYTES` (`5 MiB`), `load_judge_cache` (`walk::read_capped`) returns an empty map (`0%` hit rate) and `append_line` rotates away `.jsonl` to `.1`, which is never read.
5. **Dead global error records & masked `exit_code == 2` failures**: `record_global_error` writes `repo: None` lines to `$ENGRAM_GLOBAL_DIR/usage.log` that `read_generation_entries` immediately drops. `ExitClass::of(2)` in `src/error.rs` maps `Security`, `Hygiene`, `Secret`, and `Usage` errors to `"ambiguous"`, keeping `reliability_pct` at `100.0%`.
6. **Dropped `truncated`, `resolved_candidates` multiplication, inflated `p95`, and `doctor` WAL false positives**: `ArmOut::from_line_query` drops `LineQuery.truncated`; `count_resolved_reuse_outcomes` re-counts identical resolved pairs across builds while `refresh.rs` zeroes `resolved_candidates` on `EG_AUTO_BUILD`; `execute_with_judge` includes `autobuild` duration in query `latency_us`; `doctor.rs` flags live `memory.db-wal`/`-shm` as orphan sidecars.

### `engram-judge` & Layer-2 Defects
1. **22-minute `flush_batch` timeout storm & permanent fail-caching**: When `embed_batch` fails in `src/query/reuse/judge/lazy_embed.rs`, `flush_batch` falls back to 32 serial `sess.embed` calls (up to `33 x 40s = 1,320s`) while holding `WorkerShared.judge` without checking `should_yield`, then returns `LazyEmbedStatus::Completed` when `rows.is_empty()`, caching the failure in `completed_cache` until the next `eg build`.
2. **Polyglot LRU thrashing & `BuildLock` contention**: `eg-judge serve` defaults to `--max-loaded 2` while 3 languages (`python`, `rust`, `typescript`) are shipped, and `load_candidate_rows` orders by `s.file_path`, thrashing checkpoints and wiping `EmbedCache`. Meanwhile `warm_langs` never evicts dropped languages (applying `5s` `WARM_TIMEOUT` on disk reloads), `bg_embed` holds `BuildLock` across inference/batches causing CLI `eg build` to `exit 4`, and `carry_forward_embeddings` omits `model_stamp` verification.
3. **Forked drift & unused IPC batching**: `engram` duplicates `957` LOC of `engram-judge-core` (`f16.rs`, `registry.rs`, `veto.rs`), causing divergent TypeScript defaults (`0.65/1024` vs `0.50/512`), ignored `$EG_JUDGE_MODEL`, and missed Python f-string mutants in Layer-1 `D_AST`. `D5` ignores `SimilarityBatch` (`64` pairs/call) and `syntax_factor`, and Layer-1 allowlist/low-confidence candidates shadow `D5` targets.
4. **Zero Layer-2 telemetry**: `eg-judge` drops `load_ms`, `raw_cosine`, `syntax_factor`, `veto_reason`, `truncated_count`, and `EmbedCache` stats; `engram` discards `device` (`metal` vs `cpu`), `threshold`, `latency_ms`, and `promoted` counts, and `bg_embed` exposes zero progress/error state.

### Antigravity Sidecar Defects
1. **Polling & I/O amplification**: Every `2,000 ms`, `app.js` triggers `main.mjs` -> `eg session --json` (`73.4 ms`, 24x `compute_analytics` calls, per-line `lstat`, up to `2,000` source `stat`s) plus duplicate Node full-log parsing (`usage.log` + permanent `3.38 MB` global log scan when `matched.length < convEgCalls.length`).
2. **Missing live & subagent signals**: `state_reader.mjs` ignores `pending/*.json` and `build.lock`; `app.js` omits `vm.workflow` and `vm.impactStep` already computed by `session-view.ts`; `session_scope.mjs` hardcodes `anomalies = []`; subagent conversations are excluded from `This Chat`.
3. **UI & network hygiene**: `app.js` replaces `root.innerHTML` on updates (destroying focus/scroll) and `index.html` loads external Google Fonts.

## Goals

- **G1 (Hot-Path Speed & Compact Storage)**: Keep `usage.log` append `<= 0.05 ms` (`write_all`, zero SQLite locks), keep standard query `usage.log` lines `<= 280 B` (estimated), and cap total per-repo telemetry (`usage.log` + `usage.rollup.jsonl`) at `<= 2.5 MiB` across `>= 365 days` via automatic 7-day tiered compaction.
- **G2 (Real-Time Sidecar Performance)**: Eliminate steady-state `eg` child-process spawns via a file-stamp/tail detector (`<= 2 ms` per poll when unchanged, rate-limited `--engine-only` refresh `>= 5s` on DB change) and surface in-flight tasks (`pending/`, `build.lock`, `embed-status.json`) within `<= 450 ms`.
- **G3 (Metric Parity & Honesty)**: Achieve 100% parity on `net_saved_tokens` across MCP footer, `eg usage`, `eg dashboard`, and `engram-sidebar`; add measured `src_bytes` compression ratios; isolate `autobuild_us` from query latency; capture all `mem_*` recall channels (CLI/MCP `mem_query`, `mem_get`, `mem_touch`, `mem_write`, `mcp_init`, `graph_anchor`, `reuse_decision`, plus `PreInvocation` hook cards via `meta.json`) and `engram-judge` Metal/CPU/veto/coverage telemetry.
- **G4 (Core & Layer-2 Reliability)**: Eliminate the 22-minute `flush_batch` timeout storm, `5 MiB` `judge-cache` cliff, `--max-loaded 2` thrashing, `BuildLock` CLI starvation, `resolve_ref_v6` deleted-file false positives, and `registry`/`veto` drift.
- **G5 (Actionable 4-Tab UX)**: Deliver `Overview | Evidence | Engine | Tools` across `Session | 1h | 24h | 7d | 30d`, parent + subagent aggregation (`+N sub`), 1-click `Rebuild Index`, 1-click `Copy Fix`, keyed DOM patching, and zero external network requests.

## Non-Goals

- Running persistent background system daemons or OS file-watcher services outside `eg mcp` and the host-managed `engram-sidebar` sidecar.
- Adding runtime Python dependencies, `tokio`, or outbound HTTP clients to `eg` or `eg-judge`.
- Migrating legacy `usage.log` v1 or `judge-cache.jsonl` v1 entries (strict Clean-Break reset is locked).
- Mutating `memory.db` (`mem_touch` / `mem_write`) directly from sidecar HTTP endpoints.

## Open Questions

None -- all 10 architectural branches were resolved with the owner on 2026-12-17:

| # | Branch | Locked Decision |
|---|---|---|
| 1 | Scope | Full-stack across both `engram` and `engram-judge`. |
| 2 | Log Storage & Rollup | Tiered JSONL compaction (`usage.log` 7d hot + `usage.rollup.jsonl` 1h/1d cold `<= 2.5 MiB/repo`) + RAM change-detection cache in sidecar. |
| 3 | Token Savings Model | Dual-Anchored Net Savings (`max(0, gross - output_bytes/4)`, 0 for `dup`/no-op `build`) + `src_bytes` compression ratio in `Evidence`. |
| 4 | Session Scoping | Aggregate `Parent + Subagents` with `+N sub` filter pill; store target `repo` in `ledger.jsonl` + `ts_ms` matching. |
| 5 | Sidecar Layout | 4 tabs (`Overview | Evidence | Engine | Tools`) + `Live Progress` bar + `Session | 1h | 24h | 7d | 30d` windows. |
| 6 | Sidecar Actions | Safe 1-click `Rebuild Index` (`POST /api/build`) + `Copy Fix` on anomalies; no direct `memory.db` writes. |
| 7 | Claude Code Sync | Sync 4-tab ViewModel and `30d` window in `integrations/shared/` across both hosts (`sync-sidebar-view.sh --check` green); Antigravity-only for `pending/`, subagent tree, and `Rebuild Index`. |
| 8 | Legacy Log Handling | Strict Clean-Break reset of old `usage.log` and `judge-cache.jsonl`. |
| 9 | Core Bug Scope | Fix all audited core, Layer-2, `veto`/`registry`, `doctor`, and `refs` defects across clean phases. |
| 10 | Execution Gate | Produce and Goldfish-review this Zero-Decision spec first; await owner approval before code edits. |

## Critical User Journeys

### CUJ 1: Live Progress Visibility During Heavy Tasks
- **Given** a user runs a conversation where the agent triggers `eg reuse --deep` (`3-20s`), `eg build`, or MCP `bg_embed`.
- **When** `PreToolUse` writes `<app_data>/brain/<conv>/scratch/.engram_sidebar/pending/<id>.json`, `eg build` holds `.engram/build.lock`, or `bg_embed` updates `.engram/embed-status.json`.
- **Then** the sidecar switches to a `400 ms` active cadence, renders the top `Live Progress` strip (`[ACTIVE] reuse --deep · 3.2s` or `[EMBED] rust 1,420/1,812 (78%) · metal · 145 sym/s`), and clears it on completion.

### CUJ 2: Parent + Subagent Tree Attribution in `This Chat`
- **Given** the parent agent delegates research via `invoke_subagent` to child conversations (`conv_a`, `conv_b`) that query `engram` across the main repo and a sibling worktree.
- **When** `state_reader.mjs` incrementally tails `invoke_subagent` tool calls from the parent transcript and merges valid child `ledger.jsonl` entries tagged with target `repo` and `ts_ms`.
- **Then** `This Chat` displays unified savings, workflow loop coverage, and `[sub]`-badged live feed rows alongside a `+2 sub` filter toggle (`All | Parent only`).

### CUJ 3: Actionable Anomaly Triage (`Rebuild Index` & `Copy Fix`)
- **Given** `index.db` has stale files, `memory.db` has `[broken-ref]` notes, or `eg-judge` fell back to CPU.
- **When** the user opens `Overview` or `Engine`.
- **Then** `Attention` surfaces each breach with either a `Rebuild Index` button (`POST /api/build`, gated to the verified conversation repo) or a `Copy Fix` button copying the exact CLI command / agent prompt to clipboard without modifying `memory.db`.

### CUJ 4: Long-Horizon `30d` Monitoring Within `2.5 MiB` Disk Budget
- **Given** a repository accumulates `> 7 days` or `> 1 MiB` of telemetry in `usage.log`.
- **When** `eg` journal compacts under `.engram/usage.lock`.
- **Then** records older than 7 days (or overflow `<= 7d` records beyond `1 MiB`) roll into `usage.rollup.jsonl` (`1h` buckets for `<= 30d`, `1d` buckets for `> 30d` up to `365d` with 16-bin latency histograms, hard-capped at `1.5 MiB`), keeping total disk `<= 2.5 MiB` while `eg session --window 30d` and `eg dashboard` merge raw + rollup seamlessly.

### CUJ 5 (Failure Journey): `eg-judge` Crash or Metal Fallback
- **Given** `eg-judge` crashes mid-batch or Metal initialization fails and falls back to CPU.
- **When** `bg_embed` executes `flush_batch` or `D5` runs `reuse --deep`.
- **Then** `flush_batch` aborts after 2 consecutive transport failures (`< 5s` total, no `22-minute` storm), does NOT mark the pass `Completed` in `completed_cache`, writes `state: "failed"` to `.engram/embed-status.json`, and `Engine` displays `[!] CPU Fallback` or `[x] bg_embed failed` with actionable diagnostics.

## Technical Plan

### 1. `usage.log` v2 & `usage.rollup.jsonl` Compaction (Strict Clean-Break)

- **Clean-Break Runtime Contract**: `USAGE_LOG_VERSION = 2`. On first v2 write or compaction in `src/journal.rs`, if an existing `usage.log` or `judge-cache.jsonl` has a non-empty first line lacking `"v":2` (for `usage.log`) or malformed v1 cache state, `src/journal.rs` atomically truncates/unlinks the incompatible v1 file (and `.1` generation) before writing v2. `eg doctor --invalidate` also removes `usage.log*`, `usage.rollup.jsonl*`, `judge-cache.jsonl*`, and `embed-status.json`.
- **`usage.log` v2 Schema**:
  - Core fields: `v: 2`, `ts_ms: i64`, `seq: u64` (`((pid as u64) << 20) | (counter & 0xFFFFF)`), `surface: "cli"|"mcp"`, `tool: &str`, `outcome: &str` (14-variant closed set), `exit_code: i32`, `latency_us: u64`, `engram_version: &str`, `repo: &str` (or `"__global__"` for unrooted global errors).
  - Conditional fields (`skip_serializing_if`): `repo_name`, `worktree`, `agent`, `session`, `arm`, sparse `args` (omitting defaults; `candidates` capped at 10 in local log and omitted in global log), `result_count`, `shown`, `total`, `ambiguous`, `stale`, `truncated`, `dup`, `src_bytes`, `output_bytes`, `net_saved_tokens`, `autobuild_us`, `autobuild_why`, `build_mode`, `carried_files`, `resolved_pairs` (tagged `(detector, pair_hash)`), `mem_keys` (up to 8), `mem_channel`, `reuse` (`ReuseJournalCounts` + `detectors`), `judge` (`reviewed`, `promoted`, `rejected`, `failed`, `rejected_loc`, `pair_cache_hits`, `pair_cache_misses`, `truncated_tokens`, `device`, `fallback_reason`, `load_ms`, `infer_ms`, `veto_counts`).
- **Compaction & Concurrency Invariants** (`src/journal.rs` + `src/journal/rollup.rs`):
  - Both local (`<repo>/.engram/`) and global (`$ENGRAM_GLOBAL_DIR/`) journals use the exact same compaction pipeline (`EG_NO_ROLLUP=1` disables compaction as a kill-switch).
  - Appends take a shared `flock` on `usage.lock`; compaction takes an exclusive `try_lock` on `usage.lock` (checked when `usage.log > 1 MiB` or `seq % 100 == 0` detects oldest line `> 7d`). Because writers hold the shared lock during `append_line`, no `O_APPEND` writes are lost during atomic swap.
  - Compaction writes `usage.rollup.jsonl.new` (`fsync` + `rename` onto `usage.rollup.jsonl`) BEFORE writing `usage.log.new` (`fsync` + `rename` onto `usage.log`), using `(ts_ms, seq)` watermark deduplication if a prior swap was interrupted.
  - Retention & Hard Caps: `usage.log` keeps `<= 7d` raw rows up to `1 MiB` (any overflow rolls oldest `<= 7d` rows into `1h` rollup buckets). `usage.rollup.jsonl` keeps `1h` buckets for `<= 30d`, `1d` buckets for `31-365d`, prunes `> 365d`, and enforces a `1.5 MiB` hard cap (early `1h -> 1d` fold, then oldest `1d` prune). Total telemetry footprint is strictly bounded at `<= 2.5 MiB/repo`.

### 2. Dual-Anchored Net Token Savings & `src_bytes`

- `net_saved_tokens` is computed identically in `src/journal/tokens.rs`, `src/mcp/format.rs`, and `src/service/session.rs`: `0` when `exit_code != 0`, `dup == true`, or `(tool == "build" && build_mode == "noop")`; otherwise `estimated_tokens_saved(tool, shown, result_count, 1).saturating_sub(output_bytes / 4)` (where the 4th argument `1` is `calls = 1`; see `src/journal/tokens.rs` for the per-tool gross heuristic table).
- Query arms accumulate distinct referenced `files.size` from `index.db` as `src_bytes` and surface `src_bytes / output_bytes` as the measured compression ratio in `Evidence`.

### 3. `engram-judge` IPC Telemetry, `bg_embed` Hardening & Parity

- **Protocol & Capability Tolerance**: `engram-judge` raises `--max-loaded` default to `3`, wires `--task`, adds `{"op":"stats"}`, and adds `fallback_reason`, `load_ms`, `raw_cosine`, `syntax_factor`, `veto_reason`, `truncated_count` to `serve` responses (`#[serde(default)]` on `engram` side; if an older `eg-judge` returns an unknown-op error on `stats`, `engram` degrades gracefully without aborting). `EG_JUDGE_NO_BATCH=1` disables `SimilarityBatch` (`64` pairs/call) as a rollback kill-switch.
- **`engram-judge-core` Packaging Boundary**: `engram` keeps its synced port under `src/query/reuse/judge/` rather than adding a sibling-repo relative `path` dependency to `Cargo.toml` (which would break standalone `engram` builds/packaging), and enforces parity via an automated cross-repo parity test (`judge_core_parity`).
- **`bg_embed` & `BuildLock` Handover**: `bg_embed` holds `BuildLock` ONLY during the short SQLite `upsert_symbol_embeddings` write transaction (never during `eg-judge` inference), checks `should_yield` in all fallback loops, aborts as `LazyEmbedStatus::Failed` after 2 consecutive transport failures, never caches failed passes as `Completed`, and updates `.engram/embed-status.json` (`<= 256 B`, `60s` crash TTL) via `src/journal.rs`. Foreground CLI `eg build` and `eg doctor --invalidate` use `BuildLock::acquire_with_timeout(2s)`.

### 4. `eg session --json` (`engram.session/2`), `integrations/shared/` & Sidecar Real-Time Flow

- **`engram.session/2` (`src/service/session.rs` + `src/service/session/engine.rs`)**:
  - Supports `--window session|1h|24h|7d|30d` (merging `usage.rollup.jsonl` + `usage.log`), `--engine-only` (returns `{schema, generated_at, engine}` for fast refresh), single-pass `O(N)` `timeline()`, memoized `repo_is_live`, and the `engine: { index, judge, memory }` block.
- **Shared Sidebar ViewModel (`integrations/shared/`)**:
  - `session-view.ts` bumps `SESSION_SCHEMA = 'engram.session/2'`, adds `'30d'` window and `'engine'` tab (`Overview | Evidence | Engine | Tools`), and defines `EngineState` and `InflightState`. `panel-engine.ts` renders the 4th tab across both Antigravity and Claude Code (`scripts/sync-sidebar-view.sh --check` stays green).
- **Antigravity Sidecar (`main.mjs`, `tail_cache.mjs`, `state_reader.mjs`, `app.js`, `patch_dom.js`)**:
  - Single-engine architecture: Rust (`eg session --json`) remains the sole analytics/rollup/savings engine (`< 5 ms`). `tail_cache.mjs` is a lightweight file-stamp/byte-offset change detector (`usage.log`, `usage.rollup.jsonl`, `index.db`, `index.db-wal`, `memory.db`, `memory.db-wal`, `embed-status.json`, `build.lock`, `pending/`), resetting on `ino` change or `size < offset`, rate-limiting `--engine-only` refreshes to `>= 5s` cooldown, and returning cached JSON in `< 1 ms` when unchanged.
  - `state_reader.mjs` incrementally tails the parent transcript (same byte-offset pattern as `readTranscriptInfo`) to discover `invoke_subagent` child `conversationId`s (validated via `isValidConversationId` + `brainPath`), merges child `ledger.jsonl` (`sub: true`), reads `pending/*.json` (`5 min` crash TTL), and reads `meta.json` (`conv.repo` = `meta.json.repo || transcript.inferredRepo`; `injectedDirectiveCards` / `injectedRecallCards` for `PreInvocation` recall visibility). `session_scope.mjs` matches `This Chat` `usage.log` rows by `(ts_ms, repo, tool)` within `[startedMs - 500, endMs + 500]` and preserves `Session` anomalies.
  - `POST /api/build`: Validates loopback `Host` + per-launch `X-Sidecar-Token` header (injected into `index.html`), verifies `repo === conv.repo`, guards against double-clicks with a single-flight lock (`409 Conflict` if active, `400` on invalid repo, `200 {ok, exit_code, stdout, stderr}`).
  - UI & Empty States: `index.html` removes external Google Fonts. `patch_dom.js` performs keyed section patching (preserving focus/scroll). `app.js` renders `Live Progress`, `+N sub` filter, `Workflow Loop` (`vm.workflow` + `vm.impactStep`), `Engine` tab, `Rebuild Index`, `Copy Fix`, and clean empty states (`> waiting for first call_`, `index absent`, `judge absent`).

## Alternatives Considered

### A. Log Storage & Compaction
- **Alternative 1: Hybrid JSONL Buffer + SQLite `telemetry.db` (WAL)** — Rejected because adding a third SQLite DB requires a new `PRAGMA user_version` gate, `write_path_check.sh` SQLite allowlist expansion, and periodic `wal_checkpoint(TRUNCATE)` coordination.
- **Alternative 2: Direct SQLite WAL Writes (Removing `usage.log`)** — Rejected because parallel `eg` CLI calls from agent swarms contend on SQLite's single-writer lock on both local and global stores.

### B. Token Savings Model
- **Alternative 1: Pure `src_bytes / 4 - output_bytes / 4` Only** — Rejected because `reuse`, `build`, and `mem_query` lack a single avoided source-file denominator.
- **Alternative 2: Gross Heuristic Table Only** — Rejected because it disagrees with MCP `price_footer` and over-credits verbose `--body` or duplicate calls.

### C. `engram-judge-core` Sharing & Sidecar Transport
- **Alternative 1 (`engram-judge-core`): Direct `Cargo.toml` Path Dependency** — Rejected because `engram` must build and package standalone without assuming a sibling `../engram-judge` directory; mitigated by an automated cross-repo parity check.
- **Alternative 2 (Sidecar): Duplicate Rollup/Savings Engine in Node (`tail_cache.mjs`)** — Rejected by Zoom-Out review because Rust `eg session --json` (`< 5 ms`) already runs fast once `O(N)` bucketing is fixed; keeping one engine in Rust prevents cross-language drift.
- **Alternative 3 (Sidecar): SSE Streaming via `SidecarApp.api()`** — Rejected because `SidecarApp.api()` buffers `Response` bodies; adaptive `400 ms` / `1,500 ms` ETag polling delivers `<= 450 ms` live updates cleanly.

## Non-Functional Requirements

- **Security & Privacy**: Rust filesystem writes stay strictly in top-level `src/db.rs`, `src/doctor.rs`, and `src/journal.rs` (`tests/scripts/write_path_check.sh`). `POST /api/build` enforces loopback `Host`, `X-Sidecar-Token`, and `conv.repo` match. Subagent IDs pass `isValidConversationId` + `brainPath`. Zero external network requests (`index.html` drops external fonts).
- **File Size & Hygiene**: Every `.rs` file `<= 500` LOC (`tests/scripts/hygiene_check.sh`). `usage.log` + `usage.rollup.jsonl` <= `2.5 MiB/repo`.
- **Kill-Switches**: `EG_NO_ROLLUP=1` (disable compaction), `EG_JUDGE_NO_BATCH=1` (disable `SimilarityBatch`).

---

## Detailed Implementation Plan

### Zero-Decision File Ledger

#### Repository 1: `engram-judge`

| File | Action | Rationale & Exact Contract |
| :--- | :--- | :--- |
| `crates/engram-judge-core/src/languages.rs` | Modify | Align `LanguageSpec` defaults (`typescript` fallback `0.65 / 1024` when omitted, `0.50 / 512` for others). |
| `crates/engram-judge-core/src/veto/mod.rs` | Modify | Define exhaustive `pub enum VetoReason { SingleSiteMutant, ControlFlowDivergence }` with `as_str(&self) -> &'static str` (`"single_site_mutant"`, `"control_flow_divergence"`); add `pub fn check_veto_reason(...) -> Option<VetoReason>`. |
| `crates/engram-judge-core/src/veto/tokenize.rs` | Modify | Tokenize inner operators/identifiers inside Python f-string `{...}` interpolations rather than collapsing to `"{}"`. |
| `src/cli.rs` | Modify | Change `serve` default `--max-loaded` from `2` to `3`. |
| `src/device.rs` | Modify | Add `pub fallback_reason: Option<String>` to `DeviceChoice` when Metal init falls back to CPU. |
| `src/embed_cache.rs` | Modify | Add `hits: u64`, `misses: u64`, `evictions: u64` and `pub fn stats(&self) -> CacheStats`. |
| `src/tokenizer.rs` | Modify | Return `EncodedPrompt { ids: Vec<u32>, truncated: bool }` from `encode_with_specials` when `ids.len() + 2 > max_len`. |
| `src/bi_encoder.rs` | Modify | Add `fallback_reason: Option<String>`, `raw_cosine: f32`, `syntax_factor: f32`, `veto_reason: Option<&'static str>`, `truncated_count: usize` to `SimilarityVerdict` (`device` already exists); add `EmbedBatchResult { embeddings: Vec<Vec<f32>>, device: &'static str, fallback_reason: Option<String>, truncated_count: usize }` and `cache_stats(&self)`. |
| `src/engine.rs` | Modify | Measure `load_ms` in `encoder_for`, track `loads: u64` and `evictions: u64`, and expose `pub fn engine_stats(&self) -> EngineStats`. |
| `src/run.rs` | Modify | Wire `Command::Serve { task }` into `ServeOptions` (`pub struct ServeOptions`, line 125) instead of discarding `task`. |
| `src/serve.rs` | Modify | Add `ServeRequest::Stats` (`{"op":"stats"}`) returning `EngineStats` + per-language `CacheStats`; attach `EmbedBatchResult` telemetry and `SimilarityVerdict` telemetry to responses. |
| `docs/usage.md` | Modify | Document `SimilarityBatch`, `{"op":"stats"}`, and extended verdict telemetry fields. |
| `tests/serve.rs` | Modify | Test `{"op":"stats"}`, `SimilarityBatch`, `veto_reason`, `truncated_count`, `raw_cosine`/`syntax_factor`, and `--max-loaded 3`. |
| `tests/cli.rs` | Modify | Test `serve --task` forwarding and `device-info` output. |

#### Repository 2: `engram` — Schema, DB, Build, Doctor & Layer-2 Core

| File | Action | Rationale & Exact Contract |
| :--- | :--- | :--- |
| `schema/index.sql` | Modify | Bump `PRAGMA user_version = 20` (clean break for `meta` keys `internal_unresolved_count`, `resolved_edge_count`). |
| `src/extract.rs` | Modify | Bump `pub const SCHEMA_VERSION: i32 = 20;` to match `schema/index.sql`. |
| `src/db.rs` | Modify | Keep `<= 485` LOC. Add `BuildLock::acquire_with_timeout(root, timeout: Duration)` (polls `try_lock` every `50 ms` up to `2s`) for CLI `eg build` and `eg doctor --invalidate`; move `db::test_support` helpers to `src/db/test_support.rs` if needed to stay under `500` LOC. |
| `src/db/meta.rs` | Modify | Add `INTERNAL_UNRESOLVED_COUNT` and `RESOLVED_EDGE_COUNT` constants. |
| `src/db/query_state/refs.rs` | Modify | In `resolve_ref_v6`, when `root.is_some()`, verify `!exists_on_disk || is_dir` returns `RefStatus::Broken` immediately for both file-anchored and symbol-anchored refs instead of falling back to stale `index.db` rows. |
| `src/build/write.rs` | Modify | Write `INTERNAL_UNRESOLVED_COUNT` and `RESOLVED_EDGE_COUNT` into `meta`; pass `build_mode` (`"noop"|"incremental"|"full"`) and `carried_files` to `journal`. |
| `src/build/plan.rs` | Modify | Track `resolved_pairs` as `(detector, pair_hash)` in `usage.log`, deduplicate against last 7d `usage.log` entries, and require `COUNT(DISTINCT src_id) >= 2` (or deletion) specifically for `YAGNI_SINGLE_IMPL` (distinct from `YAGNI_ORPHAN`). |
| `src/build/embed.rs` | Modify | Verify `model_stamp` matches current registry (when discoverable) in `carry_forward_embeddings`. |
| `src/doctor.rs` | Modify | Exclude `memory.db-wal` and `memory.db-shm` in `report_orphans` when `memory.db` exists; remove `usage.log*`, `usage.rollup.jsonl*`, `judge-cache.jsonl*`, `embed-status.json` in `invalidate`; expose `index_health_detail(&conn, root)`. |
| `src/doctor/judge.rs` | Modify | Scope `count_eligible_symbols` to languages in `Registry::discover()`, split `stamp_stale` vs `body_stale`, and probe `eg-judge --model <dir> device-info` (passing `HOME`, `EG_ENGRAM_MODELS`, `EG_JUDGE_MODEL` rather than blank `.env_clear()`). |
| `src/query/reuse.rs` | Modify | Keep `<= 490` LOC (move post-Layer1 filtering helper into `src/query/reuse/finalize.rs`). Run `filter_allowlisted` and `min_confidence` BEFORE `d5::detect` and `judge::apply`. |
| `src/query/reuse/judge/syntax.rs` | Create | Port `syntax_factor` (`len_factor * div_factor`, `<= 120` LOC) from `engram-judge-core/src/syntax.rs`. |
| `src/query/reuse/judge.rs` | Modify | Keep `<= 490` LOC. Batch `arbitrate_pairs` via `SimilarityBatch` (`64` pairs, bypass with `EG_JUDGE_NO_BATCH=1`); track `promoted`, `pair_cache_hits`, `pair_cache_misses`, `veto_counts`, `device`, `fallback_reason`, `load_ms`, `infer_ms`, `truncated_tokens`; fix `rejected_loc` (`line_end - line + 1`). |
| `src/query/reuse/judge/registry.rs` | Modify | Support `$EG_JUDGE_MODEL`, bare checkpoint dir, and `256 KiB` cap. |
| `src/query/reuse/judge/veto.rs` | Modify | Add exhaustive `VetoReason` matching `engram-judge-core`. |
| `src/query/reuse/judge/veto/scan.rs` | Modify | Sync Python f-string `{...}` expression tokenization with `engram-judge-core`. |
| `src/query/reuse/judge/verdict.rs` | Modify | Parse `SimilarityBatch`, `EmbedBatch` telemetry, `veto_reason`, `raw_cosine`, `syntax_factor`, `load_ms`, `fallback_reason`, `truncated_count` with `#[serde(default)]`. |
| `src/query/reuse/judge/client.rs` | Modify | Handle `SimilarityBatch` + `{"op":"stats"}` (treating unknown-op on older `eg-judge` as unsupported, not fatal); evict language from `warm_langs` on LRU eviction or respawn. |
| `src/query/reuse/judge/lazy_embed.rs` | Modify | Sort `load_candidate_rows` by `lang, s.file_path, s.line_start, s.id`; check `should_yield` in fallback loops; abort as `LazyEmbedStatus::Failed` after 2 consecutive transport failures; return `EmbedPassProgress`. |
| `src/query/reuse/detectors/d5.rs` | Modify | Apply local `syntax_factor` to skip IPC outside `threshold +/- 0.02`; batch borderline pairs via `SimilarityBatch`; count D5 `Distinct` rejections in `JudgeJournalCounts`. |
| `src/query/reuse/detectors/d5/load.rs` | Modify | Respect pre-filtered `surviving_targets` after allowlist/`min_confidence`. |
| `src/query/reuse/detectors/d5/sibling_veto.rs` | Modify | Move `"tomllib"` and `"tomli"` from `1 << 5` (`b85encode`) to dedicated bit `1 << 11` (`CODEC_TOML`). |
| `src/mcp/bg_embed.rs` | Modify | Hold `BuildLock` ONLY inside `upsert_symbol_embeddings` (never across inference); write `.engram/embed-status.json` (`<= 256 B`, `v: 1, state, pid, updated_ms, lang, done, total, sym_per_sec, device, last_error`) via `crate::journal::write_embed_status`; emit 1 `tool="bg_embed"` summary row per pass; never cache `Failed` passes. |

#### Repository 2: `engram` — Journal v2, Rollup, Service, Query & TUI Dashboard

| File | Action | Rationale & Exact Contract |
| :--- | :--- | :--- |
| `src/error.rs` | Modify | Add `pub fn outcome_label(&self) -> &'static str` mapping `CorruptIndex`/`CorruptMemory` -> `"corrupt_db"`, `SchemaMismatch`/`MemorySchema` -> `"schema_skew"`, `Security` -> `"security_blocked"`, `Hygiene` -> `"hygiene_blocked"`, `Locked`/`MemoryLocked` -> `"lock_busy"`, `ParseQuality` -> `"parse_abort"`, `Ambiguous` -> `"ambiguous"`, `Usage` -> `"usage_error"` (or `"secret_blocked"`), `NoIndex`/`NoMemory`/`NoResults`/`NoResultsCaveated` -> `"miss"`, `Io` -> `"internal_error"`. |
| `src/journal.rs` | Modify | Keep `<= 480` LOC. Provide shared `atomic_write_file` / `atomic_swap_file` primitives (`write_path_check.sh`-compliant), `USAGE_LOG_VERSION = 2` clean-break auto-reset, shared/exclusive `flock` on `usage.lock`, `write_embed_status`, compaction trigger (`> 1 MiB` or `seq % 100 == 0` age check), and `record_global_error` (`repo: "__global__"`). |
| `src/journal/judge_cache.rs` | Create | Move `judge-cache.jsonl` load/store & `4 MiB` deduplicated in-memory compaction (`<= 120` LOC) out of `src/journal.rs`, calling `super::atomic_swap_file`. |
| `src/journal/rollup.rs` | Create | Pure compaction & merge engine (`<= 350` LOC): folds `> 7d` (and `> 1 MiB` overflow) into `1h` (`<= 30d`) and `1d` (`31-365d`) buckets with 16-bin `lat_hist` (`[0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 5000.0, 15000.0, f64::INFINITY]`), enforces `1.5 MiB` cap, and estimates `p50`/`p95`. |
| `src/journal/entry.rs` | Modify | Parse v2 `UsageEntry` (`v == 2`), memoize `repo_is_live` per unique `repo` path, admit `"__global__"` on global reads, and add `set_src_bytes`, `set_dup`, `set_autobuild`, `set_mem_keys`, `set_resolved_pairs`. |
| `src/journal/tokens.rs` | Modify | Add `pub fn net_tokens_saved(tool: &str, shown: usize, result_count: usize, output_bytes: usize, dup: bool, noop_build: bool) -> usize`. |
| `src/journal/dedup.rs` | Modify | Call `set_dup(true)` on duplicate query detection; normalize path/list args before comparison. |
| `src/journal/render.rs` | Modify | Use `net_tokens_saved`, fold `usage.rollup.jsonl` into `summary`/`global_summary`, and print `net_saved_tokens` + `src_bytes` ratio. |
| `src/mcp/format.rs` | Modify | Call `crate::journal::net_tokens_saved` for MCP footer parity. |
| `src/service.rs` | Modify | Time `repair_stage` + `refresh_stage` separately as `autobuild_us`; wire `ArmOut.truncated` -> `Pending.truncated`; map `EgError::outcome_label()`; compute `net_saved_tokens`. |
| `src/service/journal_args.rs` | Modify | Omit default flag values (`limit=10`, `depth=1`, `false` booleans); omit `candidates` from global log and cap at 10 locally. |
| `src/service/refresh.rs` | Modify | Record `autobuild_us` and `autobuild_why` (`"missing"|"skew"|"stale"|"miss"`); preserve `resolved_pairs` instead of calling `set_resolved_candidates(0)`. |
| `src/service/mem_query.rs` | Modify | Record returned `mem_keys` + `mem_channel = "query"`. |
| `src/service/mem_query/render.rs` | Modify | Set `stale = true` when `[stale-ref]` notes appear; wire `truncated` on budget caps. |
| `src/service/mem_ops.rs` | Modify | Record `mem_keys` + `mem_channel` on `mem_get`, `mem_touch`, `mem_write`. |
| `src/service/directives.rs` | Modify | Record injected directive `mem_keys` + `mem_channel = "mcp_init"`. |
| `src/query/mem_surface.rs` | Modify | Record surfaced anchored note keys (`mem_channel = "graph_anchor"`). |
| `src/query/reuse/finalize.rs` | Modify | Record surfaced decision keys (`mem_channel = "reuse_decision"`). |
| `src/query.rs` | Modify | Add `src_bytes: u64` accumulator to `QueryOutput` / `LineQuery`. |
| `src/query/ppr.rs` | Modify | Accumulate `src_bytes` and wire `truncated`. |
| `src/query/impact.rs` | Modify | Fix `impact_cochange` shown count parity and accumulate `src_bytes`. |
| `src/query/impact/diff.rs` | Modify | Accumulate `src_bytes`, wire `stale` and `truncated`. |
| `src/query/callgraph/context.rs` | Modify | Accumulate `src_bytes`; call `record_result` after `finish_context` post-cap truncation. |
| `src/query/analysis/search.rs` | Modify | Accumulate `src_bytes` and propagate `truncated`. |
| `src/query/reuse/freshness.rs` | Modify | Deduplicate `file_path` sets in `FreshnessReport::merge`. |
| `src/cli.rs` | Modify | Add `--window <session|1h|24h|7d|30d>` and `--engine-only` to `Cmd::Session`. |
| `src/service/session.rs` | Modify | Keep `<= 480` LOC. Bump `SCHEMA = "engram.session/2"`, handle `--window` & `--engine-only` (emitting `{schema, engram_version, generated_at, engine}`), fold `timeline` in 1 `O(N)` pass, and merge `rollup.rs` for `7d`/`30d`. |
| `src/service/session/engine.rs` | Create | Build `engine: { index, judge, memory }` JSON (`<= 300` LOC) from `index.db`, `memory.db`, `.engram/embed-status.json` (`60s` crash TTL), and `doctor::judge`. |
| `src/service/session/recent.rs` | Modify | Export `net_saved_tokens`, `src_bytes`, `dup`, `autobuild_ms`, `mem_keys`, and granular `outcome`. |
| `src/dashboard/data/types.rs` | Modify | Add `src_bytes`, `net_saved_tokens`, `dup_count`, `autobuild_ms`, and `JudgeSummary.failed`. |
| `src/dashboard/data/ingest.rs` | Modify | Ingest `usage.rollup.jsonl` alongside `usage.log`. |
| `src/dashboard/data/analytics.rs` | Modify | Fold `RollupEntry` buckets into `AnalyticsView`, using `net_saved_tokens` and `src_bytes`. |
| `src/dashboard/data/analytics_agg.rs` | Modify | Aggregate `net_saved_tokens`, `src_bytes`, and `mem_keys` recall hits. |
| `src/dashboard/data/analytics_signals.rs` | Modify | Merge rollup buckets into `TimeBucket` (`24h`/`7d`/`30d`/`All`). |
| `src/dashboard/data/memories.rs` | Modify | Aggregate recalls across all `mem_keys` + `mem_channel` (`exit_code == 0`, scoped by `(repo_path, store)`). |
| `src/dashboard/data/reuse.rs` | Modify | Filter `min_confidence = Medium` + `allowlist` + `D5`/`YAGNI` in `scan_repos`, use `(c.line_end - c.line + 1)`, add `memory.db` mtime to `scan_key`, and apply active filters to journal signals. |
| `src/dashboard/tui/views/memories.rs` | Modify | Replace `"convention"` with `"procedure"` in `Kind Mix`; display `session_recall_pct`. |
| `src/dashboard/tui/views/reuse.rs` | Modify | Display `JudgeSummary.failed`, deduplicated `resolved_candidates`, and `YAGNI` counts. |
| `src/dashboard/tui/views/efficiency.rs` | Modify | Render `net_saved_tokens`, `src_bytes` compression ratio, and `search_hit_rate_pct`. |

#### Repository 2: `engram` — Shared Sidebar, Host Adapters & Test/Doc Ledger

| File | Action | Rationale & Exact Contract |
| :--- | :--- | :--- |
| `scripts/sync-sidebar-view.sh` | Modify | Add `panel-engine.ts` to `ALL_MODULES`. |
| `integrations/shared/session-view.ts` | Modify | Bump `SESSION_SCHEMA = 'engram.session/2'`, add `'30d'` to `WINDOWS`, `'engine'` to `TABS`, and `EngineState` / `InflightState` / `net_saved` / `src_bytes` / `subagentCount`. |
| `integrations/shared/ledger.ts` | Modify | Add optional `repo`, `ts_ms`, `sub` fields on `Entry`. |
| `integrations/shared/evidence.ts` | Modify | Add `secondLookByTool` (repeat `discover` within 3 calls per `eg:<tool>`) and `compressionRatio` (`src_bytes / output_bytes`). |
| `integrations/shared/feed.ts` | Modify | Render `[sub]`, `[dup]`, `[mem]` badges on `LiveFeed` rows. |
| `integrations/shared/panel-engine.ts` | Create | SVG/ViewModel block renderer (`<= 180` LOC) for `Engine` tab (Index, Judge, Memory). |
| `integrations/shared/panel-overview.ts` | Modify | Render `net_saved_tokens` and `30d` baseline labels. |
| `integrations/shared/panel-evidence.ts` | Modify | Render `compressionRatio` and `secondLookByTool`. |
| `integrations/shared/panel-tools.ts` | Modify | Render `dup` and `truncated` chips per tool. |
| `integrations/shared/panel-chrome.ts` | Modify | Add `Engine` tab and `30d` window pills. |
| `integrations/claude-code/engram-sidebar/hooks/pane-engine.tsx` | Create | React/Ink terminal renderer for `Engine` tab (`<= 100` LOC). |
| `integrations/claude-code/engram-sidebar/hooks/pane.tsx` | Modify | Route `p.tab === 'engine'` to `engineTab`. |
| `integrations/claude-code/engram-sidebar/hooks/panels.tsx` | Modify | Route desktop SVG `p.tab === 'engine'` to `engineBlocks`. |
| `integrations/antigravity/engram-sidebar/hooks/hook.mjs` | Modify | Record `ts_ms` and target `repo` in `ledger.jsonl`; read `32 KiB` tail in `PostToolUse`. |
| `integrations/antigravity/engram-sidebar/hooks/node_io.mjs` | Modify | Add `readLedgerTail(path, cutoffSec, maxBytes = 32768)` helper. |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/tail_cache.mjs` | Create | File-stamp & byte-offset change detector (`usage.log`, `usage.rollup.jsonl`, `index.db*`, `memory.db*`, `embed-status.json`, `build.lock`, `pending/`), resetting on `ino` change or `size < offset`. |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/state_reader.mjs` | Modify | Read `pending/*.json` (`5 min` crash TTL), incrementally tail parent transcript for `invoke_subagent` child `conversationId`s (validated by `isValidConversationId` + `brainPath`), merge child `ledger.jsonl` (`sub: true`), and read `meta.json` (`conv.repo`, `injectedDirectiveCards`, `injectedRecallCards`). |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/session_scope.mjs` | Modify | Match `This Chat` rows by `(ts_ms, repo, tool)` within `[startedMs - 500, endMs + 500]`; preserve `Session` anomalies; support `subagents=all|parent`. |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/eg_runner.mjs` | Modify | Support `--window` and `--engine-only` flags; add `runEgBuild(repo)` returning `{ok, exit_code, stdout, stderr}`. |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/main.mjs` | Modify | Use `tail_cache.mjs` (rate-limit `--engine-only` to `>= 5s` cooldown); add `POST /api/build` gated by loopback `Host`, per-launch `X-Sidecar-Token`, single-flight lock (`409 Conflict` if active, `400` if `repo !== conv.repo`, `200` on completion). |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/public/index.html` | Modify | Remove external Google Fonts `<link>` tags; inject `<meta name="sidecar-token" ...>` placeholder. |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/public/patch_dom.js` | Create | Keyed DOM section patcher (`<= 140` LOC) preserving focus, scroll, and expanded tool rows. |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/public/app.js` | Modify | Adaptive polling (`400ms` inflight, `1500ms` active, `60000ms` hidden), `Live Progress` bar, `+N sub` pill, `Workflow Loop` (`vm.workflow` + `vm.impactStep`), `Engine` tab, `30d` window, `Rebuild Index`, `Copy Fix`, and empty states. |
| `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/public/styles.css` | Modify | Styles for `Live Progress` strip, `+N sub` pill, `Engine` tab cards, and `Rebuild Index` / `Copy Fix` action buttons. |
| `tests/fixtures/reuse/judge_core_parity.rs` | Create | Cross-repo parity test validating `engram` `veto`/`syntax`/`registry` outputs match `engram-judge-core` golden vectors. |
| `tests/cli/journal_rollup.rs`, `tests/cli/session_v2.rs`, `tests/mcp/bg_embed_status.rs` | Create | Happy-path & edge-case tests for v2 clean-break reset, `usage.rollup.jsonl` compaction & `1.5 MiB` cap, `engram.session/2`, `--engine-only`, and `bg_embed` fast-fail. |
| `tests/fixtures/memory/deleted_ref.rs` | Create | Regression test for `resolve_ref_v6` returning `Broken` on deleted on-disk files. |
| `integrations/shared/*.test.ts` | Modify | Update unit tests for `engram.session/2`, `30d`, `Engine` tab, `secondLookByTool`, and `compressionRatio` (run via `node --experimental-strip-types --test`). |
| `integrations/antigravity/engram-sidebar/hooks/hook.test.mjs`, `sidecars/engram_sidebar/sidecar.test.mjs` | Modify | Test `ts_ms`/`repo` in `ledger.jsonl`, `pending/` TTL, subagent tree merging, `POST /api/build` CSRF/409/400 guards, and `tail_cache.mjs` `ino` reset. |
| `docs/cli-reference.md`, `docs/agent-integration.md`, `docs/usage.md`, `CHANGELOG.md` | Modify | Document `engram.session/2`, `--window 30d`, `--engine-only`, `usage.rollup.jsonl`, and 4-tab sidecar. |

### Phased Build & Verification Plan

1. **Phase 1 (`engram-judge`)**: Implement `engram-judge-core` + `eg-judge` telemetry, `--max-loaded 3`, `--task` fix, `veto_reason`, and `{"op":"stats"}`.
   - Gate: `cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings && cargo test --locked && bash tests/scripts/allowlist_check.sh Cargo.lock && bash tests/scripts/write_path_check.sh && bash tests/scripts/hygiene_check.sh` (in `engram-judge`).
2. **Phase 2 (`engram` Layer-2 & Core Fixes)**: Fix `flush_batch` timeout/fail-caching, `bg_embed` status & `BuildLock::acquire_with_timeout`, `registry`/`veto`/`syntax` sync + parity test, `SimilarityBatch`, `D5` allowlist ordering, `resolve_ref_v6`, `doctor` WAL, `outcome_label`, and `truncated` wiring.
   - Gate: `cargo test --locked --lib && cargo test --locked --test fixtures && bash tests/scripts/write_path_check.sh && bash tests/scripts/hygiene_check.sh`.
3. **Phase 3 (`engram` Journal v2 & Rollup Compaction)**: Implement `usage.log` v2 clean-break reset, `net_tokens_saved`, `src_bytes`, `src/journal/rollup.rs`, `src/journal/judge_cache.rs`, and `usage.lock` atomic swap.
   - Gate: `cargo test --locked --lib journal && cargo test --locked --test cli journal_rollup && bash tests/scripts/write_path_check.sh && bash tests/scripts/hygiene_check.sh`.
4. **Phase 4 (`engram session/2`, `eg usage`, `eg dashboard`)**: Implement `engram.session/2`, `session/engine.rs`, `--window 30d`, `--engine-only`, `memories` multi-channel recall & `procedure` kind fix, and TUI updates.
   - Gate: `cargo test --locked --test cli && cargo test --locked --test mcp && bash tests/scripts/hygiene_check.sh`.
5. **Phase 5 (`integrations/shared/` & Claude Code Sidebar)**: Update `session-view.ts`, `panel-engine.ts`, `scripts/sync-sidebar-view.sh`, and Claude Code TSX/SVG hooks.
   - Gate: `bash scripts/sync-sidebar-view.sh --check && node --experimental-strip-types --test integrations/shared/*.test.ts`.
6. **Phase 6 (Antigravity Sidecar Real-Time Upgrade)**: Implement `tail_cache.mjs`, `pending/` + subagent tree in `state_reader.mjs`, `POST /api/build`, `patch_dom.js`, `Engine` tab, and `hook.mjs` tail/repo upgrades.
   - Gate: `node --test integrations/antigravity/engram-sidebar/hooks/*.test.mjs integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/sidecar.test.mjs`.
7. **Phase 7 (Full Cross-Repo Verification, Clean-Break Reset & Docs)**: Reset local/global v1 logs & rebuild `.engram/index.db` (`SCHEMA_VERSION = 20`), update public docs, and run full verification gates on both repos (`cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --locked`, `allowlist_check.sh`, `write_path_check.sh`, `hygiene_check.sh`, `git diff --check`).
