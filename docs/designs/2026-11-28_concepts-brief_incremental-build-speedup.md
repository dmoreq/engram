# Concepts Brief: Incremental Build Speedup (`eg build`)

- **Date**: 2026-11-28
- **Status**: Resolved — Promoted to 2026-11-28_incremental-build-speedup.md
- **Arbitration Precedence**: `Security & Privacy > Correctness & Data Integrity > Budget & Quota Ceilings > Simplicity & YAGNI > Ergonomics & Feature Convenience`

---

## 1. Revised Problem & Baseline Audit

- **Baseline Telemetry Contamination (`Cost & Quota F5`)**:
  - The initial `engram` `usage.log` aggregate (`n=50`, `p50=417.1ms`, `p95=1402.5ms`) pooled `12` historical versions (`v0.5.3`–`v1.2.1`), `10` `--force=true` rebuilds (`20%`), `1` `exit_code=2` failure (`0.7ms`), and `1` `v1.0.1` `5972.8ms` outlier.
  - Filtered to `v1.2.0` (`n=6`, 262–278 files): `p50=235.5ms`, `p95=480.4ms`; `v1.2.1` has `n=1` (`417.1ms`).
- **Measured Static `dirty_closure` Worst-Case Fan-Out**:
  - `engram` (`291` files, `4.42 MiB` DB): avg `70.8` (`24.3%`), p90 `150` (`51.5%`), max `180` (`61.9%`, `src/error.rs`).
  - Reference Python corpus (`428` files, `7.19 MB` DB): avg `57.4` (`13.4%`), p90 `192` (`44.9%`), max `312` (`72.9%`, hub package `__init__.py`).
- **Measured Hidden Latency Floors (`291` files)**:
  - **3 synchronous `git` subprocesses**: `43.97ms` fixed floor (`reject_tracked_eg_dir` `11.70ms` + `git status --porcelain` `22.34ms` + `git rev-parse HEAD` `9.93ms`), with `source_rev()` currently invoked inside `BEGIN..COMMIT` at `src/build/write.rs:206`.
  - **`load_carried` SQL**: `4.07ms` at `291` files (extrapolates to `80–140ms` + `45–75 MB` heap at `5,000` files).
  - **`write_meta_universe` + `meta_counts_edges`**: `3.91ms` at `291` files (extrapolates to `65–110ms` at `5,000` files).
  - **`heal_gaps` full table scans**: `2.84ms` per symbol at `291` files (`~49ms/sym` at `5,000` files).

---

## 2. Deduplicated 7-Lens Findings

### Critical

- **C1 (`Contrarian #1`, `Maintenance #2`) — 1-Hop Interface Propagation Breaks Multi-Hop MRO & Receiver-Field Chains**
  - *Hazard*: Fails `incremental_and_force_agree_on_typed_receiver` (`tests/cli/force_parse.rs:263-330`), 5-level MRO (`src/extract/resolve/emit.rs:160-194`), and `class_fields` chains (`src/extract/resolve/calls.rs:448-489`), because `heal_gaps` (`src/db/query_state.rs:223-254`) skips `EXTRACTED` edges and `plan_gap_files` (`src/build/plan.rs:310-314`) omits `module_exports`.
  - *Requirement*: Keep `dirty_closure = 0` strictly for verified body-only edits. For interface edits, propagate transitively along `inherits`, `class_fields`, and barrel chains (or reuse `dirty_closure`), and include newly resolved `module_exports` (`module_qualname.exported_name`) in `heal_gaps`.

- **C2 (`Contrarian #2`, `Maintenance #1`) — Phase A `extract_units()` Lacks Resolved Interface Fields**
  - *Hazard*: `FileExtraction` / `FileBindings` (`src/extract.rs:207-231`) hold only raw syntactic chains; `return_type`, `class_fields`, `inherits`, and `module_exports` are resolved only in Phase B (`src/extract/resolve.rs`). Comparing raw AST chains against stored resolved qualnames produces false diffs and false negatives.
  - *Requirement*: Compute the interface diff on **resolved** outputs (e.g., preliminary Phase B over `directly_edited + carried`, or conservative raw import/signature/base invalidation). Never mix raw and resolved representations.

- **C3 (`Contrarian #3`, `Maintenance #3/#5`, `Migration #3/#4/#5/#7`, `Security #5`) — Preserved Stable Symbol IDs Break 4 Existing Write-Path Invariants**
  - *Hazard*:
    1. `populate_symbols_fts` (`src/db/inserts.rs:403-429`) filters `WHERE id > max_carried_id`, silently omitting preserved-ID edited symbols (`<= max_carried_id`) from `eg search`.
    2. `carry_forward_unchanged` (`src/db/inserts/carry.rs:64-76`) runs before `insert_symbols` and drops carried inbound `edges`/`module_exports` pointing into `directly_edited`.
    3. `Resolution.existing_ids` (`src/extract.rs:86`, `src/build/write.rs:83-102`) overloads `Some(id)` to mean "carried, skip insert".
    4. Duplicate `(file_path, qualname, kind)` overloads shift ordinals on deletion, and non-deferrable v12 FKs fail on `DELETE`+`INSERT` of preserved IDs.
  - *Requirement*: Separate `is_carried: bool` from `preserved_id: Option<i64>`; insert fresh `files`/`symbols` before copying carried `edges`/`module_exports` in atomic writes; drive FTS5 by explicit delta ID list (skipping unchanged FTS text in B2); reconstruct ordinals by `(line_start, line_end, id)` and drop preserved IDs on count change in duplicate groups; `UPDATE` preserved rows in-place in B2; extend dirty set to `module_exports.target_sym_id`; enforce checked ID bounds (`min >= 1`, `max < i64::MAX / 2`).

- **C4 (`Security #3`, `Maintenance #4`, `Migration #1`, `Ergonomics #1`) — Hot `index.db-journal` + Atomic `.new` Rename Corrupts DB; `TRUNCATE` Breaks `eg doctor`**
  - *Hazard*: `SQLITE_BUSY` during B2 `COMMIT` leaves `index.db-journal` on disk; renaming `.new` over `index.db` underneath an active `-journal` causes SQLite to replay old journal pages onto the new DB. `journal_mode=TRUNCATE` leaves a persistent 0-byte `index.db-journal`, triggering false `orphan sidecar` alerts in `src/doctor.rs:323-328`.
  - *Requirement*: Mandate `PRAGMA journal_mode = DELETE; PRAGMA synchronous = FULL; PRAGMA temp_store = MEMORY;` (never `TRUNCATE` or in-place `VACUUM`). On any B2 error/busy, explicitly `ROLLBACK`, close RW handle, and verify `index.db-journal` is absent before `.new` fallback. On build start under `BuildLock`, recover any crashed hot journal before `probe_old` or `publish_new_index`.

- **C5 (`Contrarian #4`, `Migration #2`, `Ergonomics #1`, `Security #10`) — Zero `busy_timeout` on Read-Only Readers & Old-New Binary Coexistence**
  - *Hazard*: `open_for_query` (`src/db/open.rs:36`), `try_open_index` (`src/db/open.rs:77`), `eg doctor`, and `eg audit` have zero `busy_timeout` and cannot roll back hot journals (`SQLITE_OPEN_READ_ONLY`), turning B2 `COMMIT` locks into Exit 6 (`Internal`) or false `IndexOpenError::Corrupt` (`src/audit/index.rs:87-96`). Old v12 binaries also lack hot-journal cleanup before `publish_new_index`.
  - *Requirement*: Add reader `busy_timeout` (`1–5s`), map `SQLITE_BUSY`/`SQLITE_LOCKED` to Exit 4 / `IndexOpenError::Busy`, check `build_lock_held` before `try_open_index` in `audit`, surface actionable `eg build` recovery for `SQLITE_READONLY_RECOVERY`, and gate B2 rollout via `SCHEMA_VERSION = 13` (fail-closed Exit 5 for old v12 binaries) or a 2-release phased rollout.

- **C6 (`Security #1, #2, #4`) — Untrusted `index.db` Schema Objects, Sidecar Symlink/Hardlink Escapes & `write_path_check.sh` Gap**
  - *Hazard*: Crafted `.engram/index.db` triggers/views execute on RW delta writes; `reject_symlink` never checks `-journal`/`-wal`/`-shm` or `nlink == 1`; `tests/scripts/write_path_check.sh` does not catch `SQLITE_OPEN_READ_WRITE` / `Connection::open` outside top-level `src/db.rs`.
  - *Requirement*: Set `PRAGMA trusted_schema = OFF`, `SQLITE_DBCONFIG_DEFENSIVE = 1`, disable triggers/views via `DbConfig`, verify strict `sqlite_master` allowlist + non-WAL header + `nlink == 1` + non-symlink `.engram/`/`index.db`/sidecars + safe dir mode before B2; confine RW opener to top-level `src/db.rs` and extend `write_path_check.sh`.

- **C7 (`Observability #1`, `Ergonomics #2`, `Migration #9`, `Cost #8`) — `open_cached_for_mcp` `PRAGMA data_version` vs Inode Swap & Warm Cache Eviction**
  - *Hazard*: `PRAGMA data_version` misses atomic `.new` inode swaps (unlinked POSIX FD), while keeping `mtime_ns`/`len` in `McpIndexStamp` evicts the warm 16 MB page cache on every B2 commit; reusing a connection on `data_version` change without re-checking `user_version` risks schema skew.
  - *Requirement*: Key cached MCP handles on `(path, dev, ino)` (reopen on atomic swap); on same `(dev, ino)`, check `PRAGMA data_version` (with `busy_timeout`) and reopen via `open_for_query` on mismatch/error.

- **C8 (`Cost #1–#5`) — `<= 50ms` (500 files) / `<= 150ms` (5k files) Targets Unreachable Without Fixing `git`, `meta_universe`, `heal_gaps`, and `load_carried`**
  - *Hazard*: `43.97ms` measured `git` floor (including `source_rev()` inside `BEGIN..COMMIT`), `O(N)` `load_carried` (`80–140ms` est. at 5k files), `O(E log E)` `write_meta_universe` (`65–110ms` est. at 5k files), and `O(E+U)` `heal_gaps` scans exceed the proposed budgets before delta SQLite writes even start.
  - *Requirement*: Move `source_rev()` strictly before `BEGIN` and eliminate/cache redundant `git status --porcelain` on hot builds; maintain `meta` counts and `edge_*_src_files` incrementally in B2; use `NOT IN (fresh)` in `load_carried` when `carried > 50%`; re-baseline cleanly on `v1.2.1` and align the 5k-file target with Option C scope.

- **C9 (`Observability #2, #3, #4`) — Silent Edge/Export Drops, Zero Kill-Switches, and Missing `usage.log` Build Telemetry**
  - *Hazard*: `edge_rows_for` and `module_exports` silently drop unmapped rows (`src/build/write.rs:44-57,110-120`); operators have no runtime kill-switch to disable B1/B2/cache during incidents; `usage.log` lacks `build` mode/fallback telemetry.
  - *Requirement*: Count `dropped_edges`/`dropped_exports` (abort delta to atomic fallback if non-zero), extend `eg doctor` with FK/FTS parity + freelist stats, add env kill-switches (`ENGRAM_BUILD_MODE`, `ENGRAM_NO_INTERFACE_DIFF`, `ENGRAM_MCP_NO_CACHE`), and log compact scalar `"build"` telemetry in `usage.log` + `meta`.

- **C10 (`Contrarian #5, #6`) — Immediate ~25 LOC Win Is Independent of B1/B2**
  - *Hazard*: Bundling `directly_edited` hint scoping inside B1 delays an immediate, zero-risk speedup and obscures B1's true attribution.
  - *Requirement*: Isolate `directly_edited` hint scoping + pre-`BEGIN` `source_rev` + clean `v1.2.1` benchmarking as an independent Phase 0 (`B0`) cut before B1/B2.

### Important

- **I1 (`Cost #6, #7`, `Security #9`, `Observability #6`)**: Tighten B2 cap (`<= 50` files / `<= 2–5%`) and `busy_timeout` (`50–100ms`); skip FTS5 rewrites when FTS text is unchanged; auto-compact via atomic `.new` swap when `freelist_count / page_count > 20%` or `consecutive_delta_builds >= 50`.
- **I2 (`Maintenance #6`)**: Keep `cls.fresh` append-only after extraction (no sorting post-extract); compute `carried_errors` once from final `cls.carried` (`FileStat`) right before `parse_gate`; make `file_by_module` deterministically pick smallest `rel`.
- **I3 (`Maintenance #8, #9`)**: Factor a single `insert_fresh_index_data()` shared core across delta and atomic paths; decompose into `src/build/diff.rs` and `src/db/delta.rs` to stay `<= 500` LOC (`src/extract/resolve.rs` is 484 LOC, `src/db.rs` is 444 LOC).
- **I4 (`Ergonomics #3, #4, #5`, `Observability #5, #7`)**: Use `mode=noop|delta|full` (not `atomic`), emit concise stderr notices on busy fallback, >50-file reuse-hint cap, and `(+N more)` memory guards; stratify `eg audit` build p95 budgets by `mode`; sync `AGENTS.md`/`cli.rs`/`tools.rs`/`docs/*`.
- **I5 (`Security #6, #7, #8, #11`)**: Fail-closed `reject_symlink` / `reject_tracked_eg_dir` (including `try_open_index`, worktrees, dubious ownership); use `TEMP TABLE _delta_files` / `_delta_syms` for SQL safety; enforce visited sets + hop caps on cyclic barrel/inherit propagation; sanitize control chars in hints.
- **I6 (`Maintenance #11`)**: Add a zero-dep seeded differential parity fuzzer (`assert_logical_parity` across all 8 tables + FTS5 + `meta`) plus `SQLITE_BUSY` / hot-journal fault-injection tests.
- **I7 (`Migration #8`)**: Maintain `edge_*_src_files` via exact per-file membership booleans before/after mutation, falling back to full scan if any `meta` key is missing.
- **I8 (`Migration #11`)**: Require full `prep.old.is_some()` (`schema_compatible` including `GRAMMAR_VERSION`, `SIGNATURE_VERSION`, `METRICS_VERSION`) for B2 eligibility.

### Suggestions & Nits

- **S1 (`Cost #9`)**: Fold `is_error: bool` into `FileStat` returned by `old_files` to eliminate `old_error_count` SQL queries.
- **S2 (`Security #12`)**: Parameterize `ATTACH DATABASE ?1 AS olddb` in `carry_forward_unchanged`.
- **S3 (`Observability #8`, `Ergonomics #6, #7`)**: Surface `last_build_mode` / `consecutive_delta_builds` in `eg doctor`; document `--force` dual semantics in `docs/cli-reference.md`.
- **S4 (`Contrarian #7`)**: Keep stdout additions minimal and backward-compatible.

---

## 3. Open Owner Decisions Before Drafting the Design Spec

1. **B0/B1/B2 Staging & Benchmark Gate**:
   - **Option 1**: Add **B0** (~25 LOC scoped hints + pre-`BEGIN` `source_rev` + clean `v1.2.1` per-phase benchmark) as Phase 0 before B1, and gate B2 on post-B1 profiling.
   - **Option 2**: Draft all 3 phases (`B0 -> B1 -> B2`) together in one spec now.
   - **Option 3**: Ship **B0 + B1** only and defer B2 completely until real repos hit `> 2k` files.
2. **B2 Rollout Compatibility Strategy**:
   - **Option 1**: Bump `SCHEMA_VERSION = 13` when B2 lands so older v12 binaries fail closed (`exit 5`) instead of risking hot-journal corruption.
   - **Option 2**: Keep `SCHEMA_VERSION = 12` via a 2-release rollout (reader `busy_timeout` + hot-journal safety in Release N, B2 enabled in Release N+1).
   - **Option 3**: Drop B2 until 5k-file repos demand it (keeps `SCHEMA_VERSION = 12` indefinitely).
3. **5,000-File Latency Target vs Option C**:
   - **Option 1**: Relax the B2 5k-file target to `<= 250–300ms` (keeping Option C deferred) while optimizing `source_rev`, `meta_universe`, and `NOT IN (fresh)`.
   - **Option 2**: Pull Option C (`On-Demand SQLite Resolution`) into Phase 3 to target `<= 150ms` at 5,000 files.
   - **Option 3**: Drop the synthetic 5k-file ms gate and optimize strictly for real repos (`engram`, reference real repos, `<= 50ms` on 1-file body edits).

---

## 4. Owner Decisions Locked

| Decision | Locked Choice |
|---|---|
| Staging & Gate | `B0 -> B1 -> B2` in one Design Spec, with B0 as Phase 0 (`scoped hints + pre-BEGIN source_rev + clean v1.2.1 benchmark`) and an explicit Post-B1 Profiling Gate before B2 implementation. |
| B2 Compatibility & Schema | Keep `SCHEMA_VERSION = 12` for `B0 + B1`; bump to `SCHEMA_VERSION = 13` when `B2` ships (fail-closed `exit 5` for old v12 binaries + covering `dst_name` indexes for `heal_gaps`). |
| 5,000-File Target vs Option C | `<= 50ms` p50 at `~500` files (1-file body edit) and `<= 250ms` p50 at `5,000` files; Option C (`On-Demand SQLite Resolution`) stays deferred to a follow-up spec unless post-B2 profiling shows `load_carried > 30%` of wall time. |
| `source_rev` Strategy | Compute `source_rev` strictly before `BEGIN`, read `.git/HEAD` + ref directly (fallback `git rev-parse HEAD`), run `git status --porcelain` concurrently with parse/extract (or infer `-dirty` on incremental delta when `HEAD` matches previous `meta.source_rev`). |
