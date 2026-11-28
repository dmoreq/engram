# Goldfish Review Report

- Target: `docs/designs/2026-11-28_incremental-build-speedup.md` (`FeatureRange: L1-L218` / `DetailedRange: L219-L274`)
- Date: 2026-11-28
- Lenses run: 5 (Zoom-Out, Comprehension, Design Critic, Implementation Readiness, Codebase Details)

## Findings

### C1: Reordering `write_rows` copies stale edges and exports of edited files

- Severity: Critical
- Lens: Implementation Readiness, Design Critic, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L146,L231,L234`; `src/db/inserts/carry.rs#L64-L76`
- Description: `carry_forward_edges_and_exports` copies `olddb.edges WHERE src_id IN (SELECT id FROM symbols) AND (dst_id IS NULL OR dst_id IN (SELECT id FROM symbols))` and `olddb.module_exports WHERE file_id IN (SELECT id FROM files) AND target_sym_id IN (SELECT id FROM symbols)`. Inserting preserved fresh `files` and `symbols` into `main` before calling `carry_forward_edges_and_exports` causes `olddb` queries to copy stale edges and exports owned by freshly edited files; step 4 then inserts fresh edges and exports on top, duplicating rows and retaining deleted calls.
- Recommendation: Populate `TEMP TABLE _carried_files` and `TEMP TABLE _carried_syms` before inserting fresh rows, filter `olddb` carry-forward queries against those temp tables, explicitly `DETACH DATABASE olddb`, and use anti-join SQL against `_carried_*` for `dropped_edges`/`dropped_exports`.

### C2: `sqlite_master` allowlist omits FTS5 shadow tables and auto-indexes

- Severity: Critical
- Lens: Comprehension, Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L34,L157,L233,L244`; `schema/index.sql#L9-L84`; `schema/indexes.sql#L5-L19`
- Description: Line 157 requires a `sqlite_master` allowlist of "exact 8 tables + expected indexes", and the document mixes 7 vs 8 tables. Executing `schema/index.sql` + `schema/indexes.sql` produces 14 `type='table'` rows in `sqlite_master` (8 regular tables + virtual table `symbols_fts` + 5 FTS5 shadow tables: `symbols_fts_config`, `symbols_fts_content`, `symbols_fts_data`, `symbols_fts_docsize`, `symbols_fts_idx`) and 15 `type='index'` rows in v12 (13 explicit secondary indexes + `sqlite_autoindex_files_1` + `sqlite_autoindex_meta_1`; 17 in v13). An exact 8-table allowlist rejects every valid `.engram/index.db`.
- Recommendation: Specify the exact 14-table and expected-index allowlist in `sqlite_master` and unify all table counts across the document.

### C3: `load_carried` `NOT IN (fresh_paths)` leaks deleted files and overflows SQLite bind-variable cap

- Severity: Critical
- Lens: Design Critic, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L175,L234`; `src/db/inserts.rs#L32-L223`; `src/db/sql.rs#L9-L11`; `src/db/tests.rs#L134`
- Description: `WHERE file_path NOT IN (fresh_paths)` has four defects: (1) `old.files` retains deleted files that are in neither `carried` nor `fresh_paths`, leaking deleted symbols/edges/exports as live carried rows; (2) `src/db/sql.rs#L11` caps bound lists at `SQL_CHUNK = 500` (SQLite limit 999), so `> 999` excluded files fails with `too many SQL variables` and `NOT IN` cannot be chunked; (3) the four non-symbol loaders join `files f` and filter `f.path`, not `file_path`; (4) `load_carried(old, rels)` signature change impacts `src/db/tests.rs#L134`.
- Recommendation: Materialize `old_map.keys() \ carried` (fresh + deleted paths) into `TEMP TABLE _excluded_files`, join/anti-join on `s.file_path` / `f.path`, and update `src/db/tests.rs#L134`.

### C4: Proposed `heal_gaps` indexes are non-covering and fail `EXPLAIN QUERY PLAN`

- Severity: Critical
- Lens: Design Critic, Codebase Details, Zoom-Out
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L20,L42,L153,L223-L224,L251`; `src/db/query_state.rs#L172-L254`; `schema/indexes.sql#L14`
- Description: `CREATE INDEX edges_conf_dst_name ON edges(confidence, dst_name)` and `CREATE INDEX unresolved_calls_dst_name ON unresolved_calls(dst_name)` are not covering (`edges` queries read `src_id`/`kind`; `unresolved_calls` queries read `file_id`). `EXPLAIN QUERY PLAN` confirms: (1) `gap_files_for_candidate_changes` (`src/db/query_state.rs#L182-L190`) filters `e.kind` and `e.dst_name` without `e.confidence`, forcing `SCAN e`; (2) `gap_files_for_new_names` (`src/db/query_state.rs#L239-L252`) uses `dst_name GLOB ?1 OR dst_name GLOB '*.' || ?1` (leading wildcard + bound parameter), ignoring `unresolved_calls_dst_name` and scanning `AMBIGUOUS` edges; (3) `schema/indexes.sql#L14` already defines `unresolved_calls_kind(kind, dst_name)`.
- Recommendation: Escalate to owner (Escalation D): either add an indexed `dst_leaf` column + `edges(dst_name, confidence)` (v13) or keep only `edges(dst_name, confidence)`, reuse `unresolved_calls_kind(kind, dst_name)`, and drop the `O(log(E+U))` suffix claim.

### C5: Multi-hop `class_fields`, `module_stars`, `ModuleRoot`, and `extract_healed` escape B1 propagation

- Severity: Critical
- Lens: Design Critic, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L136-L143,L230`; `src/extract/resolve/attr.rs#L76-L90`; `src/extract/resolve/bindings.rs#L383-L390`; `src/build/extract.rs#L46-L58`
- Description: Multi-hop `class_fields` (`x.b.c.run()`), multi-hop `module_stars` barrel chains, and namespace re-exports (`export * as ns`, `ImportTarget::ModuleRoot`) escape the stated B1 interface-diff fixed-point. In addition, `extract_healed` (`src/build/extract.rs#L46-L58`) still runs an unbounded `while !healed.is_empty()` `dirty_closure` BFS loop when gap healing runs, contradicting B1's bounded interface propagation model.
- Recommendation: Include reverse `class_fields.target_qualname`, reverse `module_stars` closure, and `ImportTarget::ModuleRoot` aliases in B1 fixed-point propagation, and replace `extract_healed`'s `dirty_closure` loop with interface-diff propagation.

### C6: Underspecified `src/build/diff.rs` contracts, `FileExtraction.rel`, `Clone`, and test compatibility

- Severity: Critical
- Lens: Comprehension, Implementation Readiness, Codebase Details, Zoom-Out
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L136-L145,L225-L228`; `src/extract.rs#L233-L270`; `src/extract/vocab.rs#L385-L405`; `src/extract/resolve.rs#L134,L253`
- Description: The spec omits the exact `ResolvedInterface` field tuple (and whether `signature`/`is_test` trigger propagation), duplicate-group shifted-position matching, added/deleted/parse-error file routing, `FileExtraction.rel: String` (absent at `src/extract.rs#L233-L270`), `#[derive(Clone)]` on `CarriedIndex`/`CarriedSymbol` (`src/extract/vocab.rs#L385-L405`), keeping `FreshPreserved` out of `src/extract/resolve.rs`, and preserving a `resolve()` wrapper for 35+ callers in `tests/fixtures/*.rs`.
- Recommendation: Lock all exact types and boundaries in `src/build/diff.rs` and `src/extract.rs`, keep `fresh_symbol_idx -> preserved_row_id` solely in the build/write layer, derive `Clone` on `CarriedIndex`/`CarriedSymbol`, and keep a `resolve()` compatibility wrapper for `tests/fixtures/*.rs`.

### C7: Hot-journal recovery runs before security checks and contradicts CUJ 5

- Severity: Critical
- Lens: Comprehension, Design Critic, Implementation Readiness
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L86,L156,L166,L232`
- Description: Step C in the B2 pre-delta flowchart runs hot-journal recovery before Step K security checks (`nlink == 1`, sidecar symlinks), allowing rollback writes through a hardlink or symlink. Line 156 also contradicts CUJ 5 (line 86) by allowing `.new` fallback if hot-journal recovery fails, and omits the exact SQL statement (`SELECT 1 FROM sqlite_master LIMIT 1`) that triggers SQLite rollback recovery.
- Recommendation: Run Step K security checks before any RW open, specify `SELECT 1 FROM sqlite_master LIMIT 1` and exact failure exit codes, and remove the contradictory `.new` fallback under an active `-journal` (conditional on Escalation A).

### C8: Safe `geteuid()` is unavailable in Rust `std` and `mode & 0o022 == 0` breaks `umask 0002`

- Severity: Critical
- Lens: Comprehension, Design Critic, Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L91,L156,L232`; `AGENTS.md` §1; `Cargo.toml#L62-L73`; `src/db/security.rs#L71-L74`
- Description: Rust `std` provides `MetadataExt::uid()` on files but no safe function for the current process's effective UID (`geteuid`); `AGENTS.md` §1 forbids `unsafe` and unapproved crates (`libc`/`nix`/`rustix`). Furthermore, `src/db.rs#L57` creates `.engram/` with the process umask, so standard Linux `umask 0002` yields `0o775` (`0o775 & 0o022 == 0o020 != 0`), silently disabling B2 delta mode.
- Recommendation: Compare `.engram/` `MetadataExt::uid()` against the process-created `build.lock` `uid()`, and check `mode & 0o002 == 0` (world-writable bit only).

### C9: Unexamined viable B2 alternative (CoW Cloned `.new` + SQL Delta) and premature B2 lock-in

- Severity: Critical
- Lens: Zoom-Out, Design Critic
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L12,L45-L53,L153-L169,L221-L246`
- Description: The Alternatives section omits **Cloned `.new` (`fs::copy` CoW reflink on APFS/Btrfs) + SQL Delta (`journal_mode=OFF; synchronous=OFF`) + `fsync` + atomic `rename`**, which eliminates `SQLITE_BUSY`, hot-journal recovery, RW-on-untrusted-DB risks, and `SCHEMA_VERSION` bumps. `Zoom-Out` also flags committing to dual-engine B2 persistence in this spec before Post-B1 profiling measurements exist.
- Recommendation: Escalate to owner (Escalation A): choose between Cloned `.new` + SQL Delta, In-place `DELETE`-journal B2 + `.new` fallback, or deferring B2 to a post-B1 spec.

### C10: `git status --porcelain` on `eg build` critical path invalidates G3 latency targets and `--force` parity

- Severity: Critical
- Lens: Zoom-Out, Design Critic, Implementation Readiness
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L19,L33,L66,L121,L229`; `src/doctor.rs#L90,L134,L168`; `src/repo.rs#L108-L159`
- Description: `meta.source_rev` is displayed only by `eg doctor`. Keeping `git status --porcelain` (`22.34ms` at 291 files; `80–150ms` at 5,000 files) on `eg build`'s critical path plus `synchronous = FULL` (`F_FULLFSYNC` on APFS) makes the G3 `<= 50ms` / `<= 250ms` CLI targets unreachable on 1-file body edits, and inferring `-dirty` from `delta_files > 0` breaks `--force` parity on reverted files.
- Recommendation: Escalate to owner (Escalation B): either remove `git status --porcelain` from `eg build` and compute dirty status lazily in `eg doctor` (reusing `src/repo.rs#L108-L159` for `.git` parsing), or retain `git status --porcelain` in `eg build` (dropping `-dirty` inference) and relax G3 CLI targets.

### C11: File Ledger omits 7 impacted files and pre-decided 500-LOC submodule splits

- Severity: Critical
- Lens: Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L221-L246`
- Description: Seven impacted files are omitted from the File Ledger: `tests/cli/main.rs`, `src/service/mem_triage.rs`, `src/memory/guard.rs`, `src/audit/collect/parse.rs`, `src/extract/vocab.rs`, `tests/cli/stats.rs`, and `tests/cli/cuj.rs`. Near-limit files (`src/journal.rs` 497 LOC, `src/extract/resolve.rs` 484 LOC, `src/db.rs` 444 LOC, `src/db/inserts.rs` 429 LOC, `src/audit/collect.rs` 427 LOC, `src/build/plan.rs` 420 LOC) also lack pre-decided submodule splits to stay within the 500-LOC `hygiene_check.sh` cap.
- Recommendation: Add all 7 impacted files to the File Ledger and pre-assign exact submodule extractions for near-limit files.

### C12: `write_path_check.sh` `Connection::open(` rule breaks existing test files and string literals

- Severity: Critical
- Lens: Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L242`; `tests/scripts/write_path_check.sh#L16-L51`
- Description: Item 20 cites `memory_store.rs` instead of `src/db/memory_store.rs`, and `write_path_check.sh#L45` only strips `#[cfg(test)]` in `walk.rs`, scanning sibling test files in full. Three existing `Connection::open(` calls exist outside `src/db.rs` and `src/db/memory_store.rs`: `src/db/memory_tests.rs#L293,L305`, `src/dashboard/data/memories/tests.rs#L186`, and string literal `"Connection::open"` in `src/query/reuse/detectors.rs#L42`.
- Recommendation: Specify `src/db/memory_store.rs` as the audited exception and strip/exclude `*_tests.rs`, `*/tests.rs`, and test fixtures/string literals in `write_path_check.sh`.

### I1: Private repository/symbol tokens and workstation `file://` URI in tracked design docs

- Severity: Important
- Lens: Zoom-Out, Comprehension
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L6,L18,L57,L251`; `docs/designs/2026-11-28_concepts-brief_incremental-build-speedup.md`
- Description: Both tracked design documents contain a tracked internal repository/symbol name and an absolute workstation `file://` URI, violating `AGENTS.md` §6 (Zero Private Leakage) and making benchmark acceptance criteria unreproducible externally.
- Recommendation: Scrub the tracked internal repository/symbol name and absolute workstation `file://` URI from both files, replacing them with relative links and public or synthetic benchmark corpora.

### I2: `McpIndexStamp` shared with `memory.db` cache, non-Unix `(0, 0)`, and contradictory warm-cache wording

- Severity: Important
- Lens: Comprehension, Design Critic, Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L174,L236`; `src/db/open.rs#L89-L118`; `src/db/memory_store/mcp_cache.rs#L11,L84-L95`
- Description: `McpIndexStamp` is shared with `src/db/memory_store/mcp_cache.rs#L11,L88`, which relies on `mtime_ns`/`len` because `memory.db` updates in-place on the same inode. Under `#[cfg(not(unix))]`, `src/db/open.rs#L109-L110` hardcodes `(dev, ino) = (0, 0)`, breaking atomic-swap detection via `(path, dev, ino)` + `data_version` alone. Line 174 also contradicts itself on whether warm-cache state is kept or discarded across delta commits.
- Recommendation: Keep `McpIndexStamp` unchanged for `memory.db`, store `last_data_version` on cached index entries, keep `mtime_ns`/`len` on non-Unix, and rewrite line 174 to state the exact cache-refresh rule.

### I3: `schema/memory.sql` lacks repo scoping for global notes and `find_guarding_notes` queries both stores

- Severity: Important
- Lens: Implementation Readiness, Codebase Details, Zoom-Out
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L40,L119,L229`; `src/build/plan.rs#L52-L69`; `src/memory/guard.rs#L204-L230`; `schema/memory.sql#L13-L33`
- Description: `schema/memory.sql#L13-L33` has no `repo` column on global notes, and `find_guarding_notes` (`src/memory/guard.rs#L221-L228`) unconditionally queries both local and global stores. Line 119 also omits reuse of `crate::query::sanitize` (`src/query.rs#L40-L65`) and the exact omission/truncation line format.
- Recommendation: Add `find_local_guarding_notes` (repo-local store only), reuse `crate::query::sanitize`, and specify the exact hint truncation/omission format.

### I4: `EgError::Locked(u32)` requires a PID and `SQLITE_READONLY_RECOVERY` needs an extended-code match

- Severity: Important
- Lens: Comprehension, Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L86,L173,L239`; `src/error.rs#L66,L73,L201-L207,L224-L234`
- Description: `EgError::Locked(u32)` renders `pid {pid}`, which emits `pid 0` from `From<rusqlite::Error>` where no holder PID is available. Line 86 forbids exit `6` or `3` for `SQLITE_READONLY_RECOVERY` without naming the exit code within `0..=7`, and `rusqlite::ffi::ErrorCode` lacks `ReadOnlyRecovery` (requires matching `ffi.extended_code == rusqlite::ffi::SQLITE_READONLY_RECOVERY` = `264`).
- Recommendation: Add `EgError::IndexBusy` (exit `4`, matching `MemoryLocked` pattern) and map extended code `264` to an actionable exit-`6`-free error variant (exit `3` or `4`/`5` — lock exact exit code `4` or `1` with actionable recovery message).

### I5: `src/build/extract.rs` `carried_errors` subtraction must move to Phase B0

- Severity: Important
- Lens: Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L230,L247`
- Description: Phase B0 removes `carried_errors` subtraction from `absorb_batch` (`src/build/extract.rs#L19`), which is currently grouped under Phase B1 item 8. Leaving it in B1 breaks B0 compilation or panics on integer underflow.
- Recommendation: Move the `src/build/extract.rs` `carried_errors` removal into the Phase B0 checklist.

### I6: Mode enum inconsistency (`full` vs `atomic`), missing `audit` parser/meta updates, and post-open `SQLITE_BUSY` misclassification

- Severity: Important
- Lens: Comprehension, Design Critic, Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L103,L112,L168,L214,L231,L235,L241`; `src/audit/collect/parse.rs#L48-L102`; `src/audit/index.rs#L98-L134`; `src/build/write.rs#L179-L212`
- Description: Line 214 uses `"atomic"` while lines 103, 112, 157, 170, 231 use `"full"`. `src/audit/collect/parse.rs` must be updated to parse the `"build"` object; `busy_fallback > 10%` placement (`ops_errors` vs 16th check) and legacy `"build"` entry handling are omitted; `write_meta_identity` lacks full-build `meta` updates; and `src/audit/index.rs#L98-L134` maps post-open `SQLITE_BUSY` errors to `IndexState::Corrupt`.
- Recommendation: Standardize on `noop | delta | full`, specify `src/audit/collect/parse.rs`, `ops_errors` placement, `write_meta_identity` updates, and map `SQLITE_BUSY` in `src/audit/index.rs` to busy/locked rather than `Corrupt`.

### I7: `eg doctor` exits early on `open_for_query` error and `report_orphans` flags `memory.db-journal`

- Severity: Important
- Lens: Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L86,L176,L240`; `src/doctor.rs#L79-L124,L304-L329`; `src/service/run.rs#L72-L80`
- Description: `doctor::report(root)` (`src/doctor.rs#L80`) returns early on `open_for_query(root)?`, and `service::execute` emits no stdout on `Err`. Running `report_orphans` when `open_for_query` fails requires defining the return/exit-code contract (`src/service/run.rs`). Also `report_orphans` (`src/doctor.rs#L323-L328`) flags all `*-journal` files, including `memory.db-journal`.
- Recommendation: Define the `eg doctor` stdout + exit-code contract when `open_for_query` fails and distinguish `index.db-journal` from `memory.db-journal`.

### I8: Missing `## Risks and Limits` section, unanchored Post-B1 gate, and unmitigated Windows/edge-deletion paths

- Severity: Important
- Lens: Comprehension, Design Critic
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L60-L68,L217`
- Description: FeatureRange omits a dedicated `## Risks and Limits` section. The Post-B1 Profiling Gate omits a named reproducible corpus, percentile (`p50`), and no-go branch. Windows CUJ 4 `ERROR_ACCESS_DENIED` on atomic rename under concurrent readers and `dst_id` deletion on carried edges desyncing `edge_*_src_files` are unmitigated.
- Recommendation: Add `## Risks and Limits`, anchor the Post-B1 gate to a named reproducible corpus and `p50` threshold, and document Windows rename retry/error and carried-edge deletion handling.

### I9: Speculative YAGNI env-var kill-switches and unread `meta` counters

- Severity: Important
- Lens: Zoom-Out, Design Critic, Implementation Readiness
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L109-L115,L168,L235`
- Description: `ENGRAM_NO_INTERFACE_DIFF`, `ENGRAM_MCP_NO_CACHE`, `last_full_build_at`, `busy_fallback_count`, and `consecutive_delta_builds` have no operational reader and duplicate `eg build --force` / `usage.log`.
- Recommendation: Escalate to owner (Escalation C): either drop these 5 YAGNI knobs/counters or retain them with explicit `eg doctor`/`eg audit` readers and env-var validation.

### I10: Deferring `trusted_schema=OFF` / `DEFENSIVE` to B2 and unvalidated direct `.git/HEAD` reader

- Severity: Important
- Lens: Design Critic, Implementation Readiness
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L121,L156,L232`
- Description: `PRAGMA trusted_schema = OFF` and `SQLITE_DBCONFIG_DEFENSIVE = 1` are deferred to B2 instead of hardening B0/B1 opens immediately, and the direct `.git/HEAD` reader omits symlink rejection, path-traversal guard, and bounded reads (available in `src/repo.rs#L108-L159`).
- Recommendation: Apply `trusted_schema = OFF` and `SQLITE_DBCONFIG_DEFENSIVE` on all index opens starting in B0, and specify symlink/traversal/bounded-read checks for `.git/HEAD` reusing `src/repo.rs#L108-L159`.

### I11: Overloaded `Phase A`/`Phase B` naming, undefined terms, and `FeatureRange` altitude drop

- Severity: Important
- Lens: Comprehension, Zoom-Out
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L1-L218`
- Description: `FeatureRange` overloads `Phase A`/`Phase B` alongside `B0`/`B1`/`B2`, uses undefined internal symbols (`dirty_closure`, `heal_gaps`, `load_carried`, `MRO`, `edge_*_src_files`, `delta_files`, `mtime_updates`), and duplicates Rust types, SQLite pragmas, and verbatim stderr messages from `DetailedRange`.
- Recommendation: Add a concise terminology glossary, unify phase labels on `B0`/`B1`/`B2`, and hoist code-level details out of `FeatureRange`.

### I12: Test plan gaps (MCP placement, shared harnesses, exact commands, v12-hardcoded tests)

- Severity: Important
- Lens: Implementation Readiness, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L244,L253-L262`; `tests/cli/common.rs`; `tests/mcp/common.rs`; `tests/cli/stats.rs#L154-L183`; `tests/cli/cuj.rs#L113`
- Description: Test #6 (MCP cache invalidation) uses `tests/mcp/common.rs` helpers (`Server`, `rpc`, `result_text`) not present in `tests/cli/common.rs`; exact `cargo test` commands, fuzzer seed/step count, and benchmark command are omitted; and bumping `SCHEMA_VERSION = 13` breaks v12 assertions in `tests/cli/stats.rs#L154-L183` and `tests/cli/cuj.rs#L113`.
- Recommendation: Document shared test harnesses, move Test #6 to `tests/mcp/`, add exact test/bench commands, and update v12-hardcoded tests if `SCHEMA_VERSION = 13` is kept.

### I13: `src/db/delta.rs` omits FK delete order, FTS5 pre-`UPDATE` diff, `mtime_updates` cap, and downgrade steps

- Severity: Important
- Lens: Comprehension, Design Critic, Implementation Readiness
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L153-L169,L233`
- Description: `src/db/delta.rs` omits child-before-parent FK delete order vs `dropped_edges` abort scope, the exact FTS5 pre-`UPDATE` diff query, `mtime_updates` chunking/cap, `meta` update formulas, and a v13->v12 downgrade runbook.
- Recommendation: Specify exact SQL ordering, FTS5 diff query, `mtime_updates` cap, and downgrade steps (conditional on Escalation A).

### S1: Baseline CLI build spawns 4 `git` subprocesses, not 3

- Severity: Suggestion
- Lens: Zoom-Out, Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L19,L33`; `src/db/security.rs#L151`
- Description: Lines 19 and 33 count 3 `git` subprocesses; a fresh incremental CLI build spawns 4 (`git ls-files -z -- :(icase).engram` in `src/db/security.rs#L151`, `git ls-files -co --exclude-standard -z` in `src/walk.rs#L123`, `git status --porcelain`, and `git rev-parse HEAD`).
- Recommendation: Correct baseline `git` subprocess count from 3 to 4.

### N1: Minor line reference and table double-counting in `DetailedRange`

- Severity: Nit
- Lens: Codebase Details
- Scope: `docs/designs/2026-11-28_incremental-build-speedup.md#L224,L244`; `schema/index.sql#L63`; `src/db.rs#L5-L9`
- Description: The comment `"the build replaces the whole DB"` is at `schema/index.sql#L63` (and `src/db.rs#L5-L9`), not the header of `schema/index.sql`; line 244 says `"8 tables + FTS5 + meta"`, double-counting `meta`.
- Recommendation: Update the line reference and say `"8 regular tables + symbols_fts"`.

## Reconciliation

| Finding | Decision | Evidence |
| :--- | :--- | :--- |
| C1 | PROPOSE FIX | `src/db/inserts/carry.rs#L64-L76`, `src/build/write.rs#L18-L61` |
| C2 | PROPOSE FIX | `schema/index.sql#L9-L84`, `schema/indexes.sql#L5-L19`, SQLite `sqlite_master` probe (14 tables, 15 indexes) |
| C3 | PROPOSE FIX | `src/db/inserts.rs#L32-L223`, `src/db/sql.rs#L9-L11`, `src/db/tests.rs#L134` |
| C4 | ESCALATE | `src/db/query_state.rs#L172-L254`, `schema/indexes.sql#L14`, SQLite `EXPLAIN QUERY PLAN` probe |
| C5 | PROPOSE FIX | `src/extract/resolve/attr.rs#L76-L90`, `src/extract/resolve/bindings.rs#L383-L390`, `src/build/extract.rs#L46-L58` |
| C6 | PROPOSE FIX | `src/extract.rs#L233-L270`, `src/extract/vocab.rs#L385-L405`, `src/extract/resolve.rs#L134,L253` |
| C7 | PROPOSE FIX | `docs/designs/2026-11-28_incremental-build-speedup.md#L86,L156` (comprehension/security contradiction) |
| C8 | PROPOSE FIX | `AGENTS.md` §1, `Cargo.toml#L62-L73`, `src/db/security.rs#L71-L74`, `src/db.rs#L57` |
| C9 | ESCALATE | `docs/designs/2026-11-28_incremental-build-speedup.md#L45-L53,L153-L169` (owner architectural choice) |
| C10 | ESCALATE | `src/doctor.rs#L90,L134,L168`, `src/repo.rs#L108-L159`, `src/db/meta.rs#L97-L117` |
| C11 | PROPOSE FIX | `tests/cli/main.rs`, `src/service/mem_triage.rs#L30-L36`, `src/memory/guard.rs#L204-L230`, `src/audit/collect/parse.rs#L48-L102` |
| C12 | PROPOSE FIX | `tests/scripts/write_path_check.sh#L38-L51`, `src/db/memory_tests.rs#L293,L305`, `src/dashboard/data/memories/tests.rs#L186` |
| I1 | PROPOSE FIX | `AGENTS.md` §6, `docs/designs/2026-11-28_incremental-build-speedup.md#L6,L18,L57,L251` |
| I2 | PROPOSE FIX | `src/db/open.rs#L89-L118`, `src/db/memory_store/mcp_cache.rs#L11,L84-L95` |
| I3 | PROPOSE FIX | `src/build/plan.rs#L52-L69`, `src/memory/guard.rs#L204-L230`, `schema/memory.sql#L13-L33` |
| I4 | PROPOSE FIX | `src/error.rs#L66,L73,L201-L207,L224-L234`, `libsqlite3-sys` `SQLITE_READONLY_RECOVERY = 264` |
| I5 | PROPOSE FIX | `src/build/extract.rs#L11-L28` |
| I6 | PROPOSE FIX | `src/audit/collect/parse.rs#L48-L102`, `src/audit/index.rs#L98-L134`, `src/build/write.rs#L179-L212` |
| I7 | PROPOSE FIX | `src/doctor.rs#L79-L124,L304-L329`, `src/service/run.rs#L72-L80` |
| I8 | PROPOSE FIX | `docs/designs/2026-11-28_incremental-build-speedup.md#L60-L68,L217` |
| I9 | ESCALATE | `docs/designs/2026-11-28_incremental-build-speedup.md#L109-L115,L168` (owner YAGNI/ops choice) |
| I10 | PROPOSE FIX | `src/repo.rs#L108-L159`, `src/db/open.rs` |
| I11 | PROPOSE FIX | `docs/designs/2026-11-28_incremental-build-speedup.md#L1-L218` (comprehension/altitude gap) |
| I12 | PROPOSE FIX | `tests/cli/common.rs`, `tests/mcp/common.rs`, `tests/cli/stats.rs#L154-L183`, `tests/cli/cuj.rs#L113` |
| I13 | PROPOSE FIX | `schema/index.sql`, `docs/designs/2026-11-28_incremental-build-speedup.md#L153-L169,L233` |
| S1 | PROPOSE FIX | `src/db/security.rs#L151`, `src/walk.rs#L123`, `src/db/meta.rs#L97-L117` |
| N1 | PROPOSE FIX | `schema/index.sql#L63`, `src/db.rs#L5-L9` |

## Owner Decisions (Gate 2 Resolution)

- **Escalation A -> `A1`**: Phase B2 uses **Cloned `.new` (`std::fs::copy` CoW reflink) + SQL Delta (`journal_mode=OFF; synchronous=OFF`) + `fsync` + atomic `rename`**, gated behind the Post-B1 Profiling Gate. Eliminates `SQLITE_BUSY`, hot-journal recovery, `-journal` sidecars, `IndexOpenError::Busy`, and live-DB corruption risk.
- **Escalation B -> `B1`**: `eg build` removes `git status --porcelain` and uses a direct `.git/HEAD` reader (`< 1ms`); `eg doctor` computes working-tree dirty state lazily.
- **Escalation C -> `C1`**: Drop all 5 YAGNI env-var kill-switches and unread `meta` counters (`ENGRAM_NO_INTERFACE_DIFF`, `ENGRAM_MCP_NO_CACHE`, `last_full_build_at`, `busy_fallback_count`, `consecutive_delta_builds`); keep `eg build --force` as the single escape hatch and `usage.log` `build` telemetry (`mode = noop | delta | full`).
- **Escalation D -> `D3`**: Keep `SCHEMA_VERSION = 12` across B0, B1, and B2; reuse existing `unresolved_calls_kind(kind, dst_name)` for `heal_gaps` and defer `dst_leaf`/index additions unless Post-B1 profiling shows `heal_gaps > 15%` on interface edits.
- **Resolution**: All 27 Gate 2 findings and the `populate_symbols_fts` preserved-ID hazard are incorporated into `docs/designs/2026-11-28_incremental-build-speedup.md` (`Status: Approved`).

## Gate 2 Cycle 2 Audit Summary

- **Lenses run**: 3 (`Comprehension`, `Implementation Readiness`, `Codebase Details`) on `docs/designs/2026-11-28_incremental-build-speedup.md`.
- **Key catches resolved with zero new escalations**:
  - Partitioned pre-clone security checks into hard-abort failures (tracked/symlinked `.engram/`, `index.db`, `index.db.new`) vs safe full-rebuild fallbacks.
  - Replaced `ResolvedInterface.module_roots` (unavailable in v12) with `FileExtraction::has_module_root_exports()` unconditional Stage 1 propagation.
  - Removed `DETACH DATABASE olddb` inside `BEGIN..COMMIT` (which raises `database olddb is locked`) and specified `run_full_rebuild_locked` for orphan-edge fallback.
  - Derived `Clone` on `FileExtraction` + 8 nested structs, populated `rel` inside `FileExtraction::for_file`, and specified `PreservedIdMap.symbols: Vec<Option<i64>>`.
  - Fixed `parse_gate` `carried_errors` double-counting via `old_error_paths ∩ carried` and `MAX_PROPAGATION_ROUNDS = 8` fixed-point separation (structural closure vs 1-hop inbound callers).
  - Specified `resolve_git_dirs(root) -> Option<(PathBuf, PathBuf)>`, `ON CONFLICT(id) DO UPDATE`, `write_fts_text` `pub(crate)`, `BuildLock::uid()`, `db_ms` Gate alignment, 500-LOC submodule splits (`src/journal/tests.rs`, `src/db/security.rs`), and complete named test plan.
