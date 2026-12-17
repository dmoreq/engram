# Goldfish Review Report: Engram Telemetry, Log Compaction, and Real-Time Sidecar v2

- Target: `docs/designs/2026-12-17_engram-telemetry-sidecar-v2.md` (`FeatureRange` lines 1-212 / `DetailedRange` lines 213-314)
- Date: 2026-12-17
- Lenses run: 5 (`Zoom-Out`, `Comprehension`, `Design Critic`, `Implementation Readiness`, `Codebase Details`)

## Findings (Deduplicated)

### F1: 500 LOC Hard Limit & `write_path_check.sh` Bottleneck on `journal.rs`, `db.rs`, `reuse.rs`
- Severity: Critical
- Lens: Codebase Details, Zoom-Out
- Scope: `tests/scripts/hygiene_check.sh:106-123`, `src/journal.rs` (459 LOC), `src/db.rs` (459 LOC), `src/query/reuse.rs` (498 LOC)
- Description: `journal.rs` has 41 lines and `reuse.rs` has 2 lines before hitting the 500 LOC hard-fail cap. Adding v2 serialization, `write_embed_status`, rollup swap, and `judge-cache` compaction directly into `journal.rs` will breach 500 LOC, while `write_path_check.sh` forbids write primitives in submodules.
- Recommendation: Expose one generic `atomic_write_file` / `atomic_swap_file` primitive in `src/journal.rs`, move `judge-cache` logic to `src/journal/judge_cache.rs`, extract `BuildLock` to `src/db/lock.rs` (keeping `OpenOptions` in `db.rs` or `journal.rs`), and extract post-Layer1 filtering from `src/query/reuse.rs` into `src/query/reuse/finalize.rs`.

### F2: Compaction Append Race, Crash Ordering, and `2.5 MiB` Rollup Overflow
- Severity: Critical
- Lens: Design Critic, Comprehension, Zoom-Out
- Scope: `Technical Plan §1` (lines 139-145), `Goals (G1)` (line 48)
- Description: Concurrent CLI `O_APPEND` writes during `usage.log` -> `usage.log.new` rename are silently lost; crash between `usage.rollup.jsonl` and `usage.log` swaps duplicates or drops records; `usage.log` at `2 MiB` + unbounded `usage.rollup.jsonl` multi-dimensional rows can exceed `2.5 MiB/repo`.
- Recommendation: Use shared/exclusive `flock` on `.engram/usage.lock` (shared on append, exclusive on compaction), swap `usage.rollup.jsonl.new` before `usage.log.new` with `(ts_ms, seq)` watermark dedup, lower raw compaction trigger to `1 MiB` (and enforce overflow folding for `<= 7d` when `> 1 MiB`), cap `usage.rollup.jsonl` at `1.5 MiB`, and apply the same compaction to `$ENGRAM_GLOBAL_DIR`.

### F3: Cross-Repo `engram-judge-core` Fork Expansion vs Crate Reuse
- Severity: Critical
- Lens: Zoom-Out, Design Critic
- Scope: `The Problem` (line 38), `Technical Plan §3` (line 166), `File Ledger`
- Description: Porting `syntax.rs` (118 LOC) expands the `957` LOC fork of `engram-judge-core` to `1,075` LOC without explaining why crate reuse was not chosen or adding an automated drift check.
- Recommendation: Document the standalone packaging constraint (`engram` cannot depend on a sibling-repo relative path in `Cargo.toml` with `publish = false`/standalone builds) in `Alternatives Considered`, and add an automated parity check script/test across `engram` and `engram-judge-core`.

### F4: Missing Glossary, Host Architecture Context, and Clean-Break Contract Ambiguity
- Severity: Critical
- Lens: Comprehension, Implementation Readiness
- Scope: `Overview` -> `Technical Plan` (lines 10-44, 122, 209)
- Description: Fresh readers lack definitions for `Layer-1`, `Layer-2`, `D1`-`D5`, `D_AST`, `bg_embed`, `veto`, `Antigravity`, `hook.mjs`, `ledger.jsonl`, and `meta.json`. The v1-to-v2 reset rule is ambiguous between silent skip vs auto-reset vs manual deletion.
- Recommendation: Add a `Prerequisites & Glossary` section and move the architecture diagram before `The Problem`; lock one deterministic Clean-Break rule (auto-reset incompatible v1 `usage.log`/`judge-cache.jsonl` on first v2 write/compaction, plus `eg doctor --invalidate` cleanup).

### F5: Missing `src/extract.rs` (`SCHEMA_VERSION = 20`), `src/cli.rs` (`--window`, `--engine-only`), and Test Ledger
- Severity: Critical
- Lens: Implementation Readiness, Codebase Details
- Scope: `DetailedRange` (lines 235-314)
- Description: `schema/index.sql` bumps `user_version = 20` without updating `src/extract.rs::SCHEMA_VERSION`; `eg session` adds `--window` and `--engine-only` without updating `src/cli.rs`; test files and TS test runner commands are omitted from the File Ledger.
- Recommendation: Add `src/extract.rs`, `src/cli.rs`, `--engine-only` JSON schema, and all Rust/TS/Node test files with exact runner commands (`node --experimental-strip-types --test`) to the File Ledger.

### F6: Dual Telemetry Engine in `tail_cache.mjs` & Missing `--engine-only` / CSRF / TTL Contracts
- Severity: Important
- Lens: Zoom-Out, Design Critic, Comprehension, Implementation Readiness
- Scope: `Technical Plan §4` (lines 176-189), `File Ledger` (lines 294-298)
- Description: Re-implementing rollup/savings math in `tail_cache.mjs` duplicates Rust `session.rs` (`< 5 ms`). `POST /api/build` lacks CSRF/Host/single-flight guards; `pending/*.json` and `embed-status.json` lack crash TTLs; `tail_cache.mjs` lacks `ino`/`size < offset` reset rules; `state_reader.mjs` lacks incremental parent transcript tailing.
- Recommendation: Keep all analytics/rollup/savings math in Rust (`eg session --json`), restrict `tail_cache.mjs` to a lightweight file-stamp/tail change detector + rate-limited `--engine-only` refresh (`>= 5s` cooldown, watching `-wal` mtimes), add `Host` + `X-Sidecar-Token` + `409` single-flight guard on `POST /api/build`, define `5 min` (`pending/`) and `60s` (`embed-status.json`) crash TTLs, and define the Empty-State UI matrix.

### F7: `BuildLock` Yielding, `eg-judge` Version Skew, and `seq` / Compaction Trigger Mechanics
- Severity: Important
- Lens: Comprehension, Design Critic, Implementation Readiness, Zoom-Out
- Scope: `Technical Plan §1 & §3` (lines 124, 140, 163-169)
- Description: `bg_embed` cannot see an in-process `should_yield` flag from an external CLI `eg build`; holding `BuildLock` during inference stalls CLI `build` past `2s`; multi-process `seq` and stateless compaction checks are unspecified; `eg` has no graceful fallback if `eg-judge` lacks `{"op":"stats"}`.
- Recommendation: Acquire `BuildLock` in `bg_embed` ONLY during the brief SQLite write transaction (never during `eg-judge` inference), use `((pid << 20) | counter)` for `seq`, trigger compaction on `file.len() > 1 MiB` or `seq % 100 == 0` age check, and treat unknown `"op": "stats"` as unsupported (not fatal).

### F8: Codebase Ground-Truth Mismatches (`Run`, `BiEncoder`, `Error`, `Refs`, `Plan`, `Refresh`, `Doctor`)
- Severity: Important
- Lens: Codebase Details, Comprehension, Implementation Readiness
- Scope: `File Ledger` (lines 228-274)
- Description: `engram-judge` uses `ServeOptions` (not `ServeConfig`) and `SimilarityVerdict` already has `device`; `EgError` uses `CorruptIndex`/`CorruptMemory`/`SchemaMismatch`/`MemorySchema`; `resolve_ref_v6` has both file-anchored and symbol-anchored branches; `plan.rs` needs detector tags in `usage.log` to distinguish `YagniOrphan` vs `YagniSingleImpl`; `refresh.rs` calls `set_resolved_candidates(0)`; `doctor/judge.rs` uses `.env_clear()` which would break `eg-judge device-info` without `--model`; Phase 2 vs Phase 3 dependencies on `outcome_label` and `resolved_pairs` overlap; `PreInvocation` recall channel (`mem_query --no-journal` + `meta.json`) was unclear.
- Recommendation: Correct all symbol names and branch details in the File Ledger, pass `--model` when probing `eg-judge device-info`, move `outcome_label` & `Pending` v2 fields into Phase 2, and document `PreInvocation` `meta.json` surfacing.

### F9: Unsubstantiated `280 B/line`, Unspecified `SCHEMA_VERSION = 20` DDL, and `integrations/shared/` Plan Gap
- Severity: Important
- Lens: Design Critic, Implementation Readiness
- Scope: `Goals (G1, G3)` (lines 48, 50), `Technical Plan` (lines 123, 209)
- Description: `<= 280 B/line` is an unmeasured target for sparse query rows (not `reuse`/`build` rows); `SCHEMA_VERSION = 20` has no DDL change (`meta` is key-value); `Technical Plan` omits `integrations/shared/` sync details; `VetoReason` and `python_codecs` bitmask need exact names.
- Recommendation: Qualify `<= 280 B/line` as query-row target, clarify `SCHEMA_VERSION = 20` is a clean-break version bump for new `meta` keys, add `integrations/shared/` subsection, and name `VetoReason` variants + `TOML` bit `1 << 11`.

### F10: Altitude Drop, `D_AST` Consistency, and Kill-Switches
- Severity: Suggestion / Nit
- Lens: Zoom-Out, Comprehension, Design Critic
- Scope: `Technical Plan`, `Non-Functional Requirements`
- Description: Minor altitude drops (array literals/SQL sorts in `Technical Plan`), `DAst` vs `D_AST` inconsistency, and missing rollback kill-switches.
- Recommendation: Standardize `D_AST`, keep exact constants in `DetailedRange`, and document `EG_JUDGE_NO_BATCH=1` / `EG_NO_ROLLUP=1` kill-switches.

## Reconciliation

| Finding | Decision | Evidence |
| :--- | :--- | :--- |
| F1 (`500` LOC & `write_path_check.sh`) | PROPOSE FIX | `tests/scripts/hygiene_check.sh:106-123`; `src/journal.rs` (459 LOC), `src/db.rs` (459 LOC), `src/query/reuse.rs` (498 LOC). |
| F2 (Compaction race & `2.5 MiB` cap) | PROPOSE FIX | `Technical Plan §1` (lines 139-145); `Goals (G1)` (line 48). |
| F3 (`engram-judge-core` fork vs crate) | CONTEST path dep / PROPOSE FIX parity gate | `Cargo.toml:7` (`publish = false`, standalone dependencies); sibling repo relative `path` breaks standalone packaging. Added automated parity check. |
| F4 (Glossary & Clean-Break rule) | PROPOSE FIX | `docs/designs/2026-12-17_engram-telemetry-sidecar-v2.md:10-44, 122, 209`. |
| F5 (`extract.rs`, `cli.rs`, test ledger) | PROPOSE FIX | `src/extract.rs` (`SCHEMA_VERSION`), `src/cli.rs` (`Cmd::Session`), `tests/` & `integrations/` test files. |
| F6 (Simplify `tail_cache.mjs`, CSRF, TTLs) | PROPOSE FIX | `src/service/session.rs` (`< 5 ms` target), `integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/main.mjs`. |
| F7 (`BuildLock` scope, `seq`, `stats` fallback) | PROPOSE FIX | `src/db.rs:316-376`, `src/query/reuse/judge/lazy_embed.rs:263-291`. |
| F8 (Symbol & branch ground-truth fixes) | PROPOSE FIX | `engram-judge/src/run.rs:125`, `bi_encoder.rs:38-49`, `engram/src/error.rs:34-98`, `refs.rs:327-413`, `plan.rs:168-213`, `refresh.rs:25-50`, `doctor/judge.rs:101-107`. |
| F9 (`280 B` qualification, `SCHEMA_VERSION`, `shared/`) | PROPOSE FIX | `docs/designs/2026-12-17_engram-telemetry-sidecar-v2.md:48, 73, 123, 209`. |
| F10 (Altitude, `D_AST`, kill-switches) | PROPOSE FIX | `docs/designs/2026-12-17_engram-telemetry-sidecar-v2.md:38, 133, 145, 209`. |
