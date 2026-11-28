# Execution Plan: Incremental Build Speedup (`eg build`)

- **Status**: Ready for Execution
- **Date**: 2026-11-28
- **Design Spec**: [2026-11-28_incremental-build-speedup.md](./2026-11-28_incremental-build-speedup.md)
- **Concepts Brief**: [2026-11-28_concepts-brief_incremental-build-speedup.md](./2026-11-28_concepts-brief_incremental-build-speedup.md)
- **Gate 2 Review**: [2026-11-28_goldfish-review_incremental-build-speedup.md](../reports/2026-11-28_goldfish-review_incremental-build-speedup.md)

---

## 1. Handoff Bootstrap & Non-Negotiable Rules

Read these files before making the first edit:
1. [`AGENTS.md`](../../AGENTS.md)
2. [`docs/designs/2026-11-28_incremental-build-speedup.md`](./2026-11-28_incremental-build-speedup.md)
3. [`docs/architecture/code-index.md`](../architecture/code-index.md)

### Repository Invariants
- **`SCHEMA_VERSION = 12`**: Keep `SCHEMA_VERSION` unchanged across all phases (`B0`, `B1`, `B2`). Do not add columns or indexes to `schema/index.sql` or `schema/indexes.sql`.
- **Zero `unsafe` & Zero New Crates**: MSRV `1.90` (`edition = "2021"`). Do not add dependencies to `Cargo.toml` or use `unsafe` anywhere in `src/` or `tests/`.
- **500-LOC Hard Cap**: `tests/scripts/hygiene_check.sh` rejects any `.rs` file exceeding `500` lines. Split submodules cleanly as specified below.
- **Write Confinement**: All RW SQLite opens (`SQLITE_OPEN_READ_WRITE`), `fs::copy`, `fsync`, and `rename` stay strictly in top-level `src/db.rs` (excluding `src/db/memory_store.rs` for `memory.db`).
- **Zero Private Leakage & Zero Emojis**: No workstation paths, internal repository names, or emojis anywhere in source, tests, or docs.
- **Execution Discipline**: Implement one phase at a time (`Phase B0` -> `Phase B1` -> `Post-B1 Profiling Gate` -> `Phase B2` only if triggered by the gate). Verify all phase tests and linters before advancing.

---

## 2. Phase B0 — Quick Wins, Hardening & Benchmark Harness

### B0.1 Direct `.git/HEAD` Reader & Lazy `eg doctor` Dirty Probe
- **`src/repo.rs`**:
  - Add `pub fn resolve_git_dirs(root: &Path) -> Option<(PathBuf, PathBuf)>` returning `(git_dir, common_dir)` for ordinary `.git/` directories and linked worktrees.
  - Reuse `resolve_git_dirs` inside `worktree_main_root(root)`.
  - Return `None` for submodule `.git` files (`.git/modules/...`) so callers fall back to `git rev-parse HEAD`.
- **`src/db/meta.rs`**:
  - Delete unused `source_rev_with_dirty` (prevents `clippy -D warnings` `dead_code` failure).
  - Replace `source_rev(root: &Path) -> String` with `read_head_sha(root)`:
    - Call `resolve_git_dirs(root)`. If `Some((git_dir, common_dir))`:
      - Stat `<git_dir>/HEAD` with `symlink_metadata` (reject symlinks) and read `<= 4096` bytes.
      - If trimmed content is a 40-char or 64-char hex SHA, return it directly.
      - If `ref: <rel>`, reject `..`, leading `/`, or `\`. Resolve `refs/bisect/*` and `refs/worktree/*` under `git_dir`; resolve all other `refs/*` via `common_dir.join(rel)` canonicalized inside `common_dir.join("refs")`, reading `<= 128` bytes.
    - Fall back to `git_cmd(root, &["rev-parse", "HEAD"])` on `packed-refs`, unborn/unexpected formats, or `resolve_git_dirs == None`.
    - Return `"unknown"` on any git failure (missing `git`, I/O error, non-zero exit).
  - Change `pub fn source_dirty(root: &Path) -> Option<bool>` (`None` when `git status --porcelain` fails, e.g. non-git directory).
- **`src/build.rs` & `src/build/write.rs`**:
  - Add `source_rev: String` to `BuildPrep` and compute `crate::db::source_rev(&root)` in `prepare_build` before any SQLite transaction.
  - Pass `&prep.source_rev` into `write_meta_identity` (`src/build/write.rs#L206`) instead of calling `source_rev(root)` inside `BEGIN..COMMIT`.
- **`src/doctor.rs`**:
  - Call `crate::db::source_dirty(root)` lazily; append `"  working tree: dirty"` or `"  working tree: clean"` only when `Some(b)` (omit line on `None`).

### B0.2 Scoped Repo-Local Memory Hints
- **`src/build.rs` (`Classified`) & `src/build/plan.rs`**:
  - Add `changed_paths: HashSet<String>` to `Classified` recording only disk-modified/added non-deleted files (excluding propagated and gap-healed files).
- **`src/memory/guard/local.rs` (Create) & `src/memory/guard.rs` (Modify)**:
  - Extract infallible `pub fn find_local_guarding_notes(root: &Path, paths: &[&str], symbols: &[&str]) -> Vec<GuardedNote>` into `src/memory/guard/local.rs` (keeps `src/memory/guard.rs <= 500` LOC).
  - Query only the repo-local `.engram/memory.db` for the same active guarding kinds as `find_guarding_notes`; return `Vec::new()` on `EgError::NoMemory` or missing store.
  - Re-export `find_local_guarding_notes` in `src/memory/guard.rs`.
- **`src/build/plan.rs` (`incremental_memory_hints`) & `tests/cli/memory_enhancements.rs`**:
  - Query `find_local_guarding_notes(&prep.root, &changed_slice, &[])` (non-deleted `changed_paths` only).
  - Sanitize every rendered hint line through `crate::query::sanitize` (`src/query.rs#L40-L65`).
  - Cap output at `5` hints; if `guards.len() > 5`, append `"  (+{n} more repo-local hints omitted)"`.
  - Update `tests/cli/memory_enhancements.rs#L263-L270` for the `5`-hint cap and omission line.

### B0.3 Fix `carried_errors` Accounting
- **`src/db/query_state.rs`**:
  - Add `pub id: i64` and `pub parse_status: String` to `FileStat` (`old_files` selects `id, path, mtime, size, content_hash, parse_status`).
  - Add helper or derive `old_error_paths: HashSet<String>` in `prepare_build` (`files` where `parse_status != 'ok'`).
- **`src/build/extract.rs` & `src/build.rs`**:
  - Remove `*carried_errors -= crate::db::old_error_count(c, &healed)?;` from `absorb_batch` (`src/build/extract.rs#L19`).
  - Remove mutable `carried_errors` subtraction across batches; compute `let carried_errors = prep.cls.carried.iter().filter(|rel| prep.old_error_paths.contains(rel.as_str())).count();` directly before `no_op_line` and `parse_gate`.

### B0.4 Harden All Read-Only Index Opens
- **`src/db/open.rs` & `src/db/query_state.rs`**:
  - Execute `PRAGMA trusted_schema = OFF;` and `conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)` in:
    - `open_for_query` (`?`)
    - `try_open_index` (`.map_err(|_| IndexOpenError::Corrupt)?`)
    - `probe_old` (`Option` early return on failure).

### B0.5 Reproducible Benchmark Harness (`bench/build_bench.py`)
- Create stdlib-only Python 3.10+ `bench/build_bench.py` accepting `--bin` (default `target/release/eg`), `--corpus` (`engram`, `synthetic-500`, `synthetic-5000`), `--runs 15`, `--warmup 3`.
- Copy `engram` into a temporary directory before mutating files (never mutate the live repo).
- Generate deterministic fixed-seed (`seed = 42`) `500`-file and `5,000`-file Python/TS/Rust corpora with `>= 25` fan-in hub modules.
- Measure wall time and parse `usage.log` JSON timings (`walk_ms`, `parse_ms`, `resolve_ms`, `db_ms` once added in B1) across 1-file body edits and hub interface edits; report `p50` and `p95`.
- Before moving to Phase B1, record the same-machine `v1.2.1` baseline `engram` hub `p95` for the G2 comparison.

### B0.6 Phase B0 Verification Gate
Add and run these named tests:
- `read_head_sha_worktree_detached_packed_non_git`
- `doctor_working_tree_omitted_on_non_git`
- `scoped_local_hints_cap_5_sanitized`
- `parse_gate_does_not_double_count_healed_errors`
- `probe_old_sets_defensive_and_trusted_schema_off`

Run and require exit `0`:
```sh
cargo test --locked --lib
cargo test --locked --test cli memory_enhancements
cargo clippy --all-targets -- -D warnings
bash tests/scripts/hygiene_check.sh
bash tests/scripts/write_path_check.sh
```

---

## 3. Phase B1 — Stable Symbol IDs & Interface-Diff Propagation

### B1.1 `FileExtraction.rel`, `Clone`, & Deterministic `file_by_module`
- **`src/extract.rs`**:
  - Add `pub rel: String` to `FileExtraction` (`#L233-L270`) and populate `rel: rel.to_string()` inside `FileExtraction::for_file(file_idx, rel, lang)` (`#L276`).
  - Derive `#[derive(Clone)]` on `FileExtraction` and its 8 nested structs: `FileBindings`, `Assignment`, `SelfField`, `ParamType`, `ArrowParam`, `CallSite`, `Callee`, `ImportEdgeCandidate`.
  - Add `pub(crate) fn has_module_root_exports(&self) -> bool` returning true if `self.bindings` contains any `ImportTarget::ModuleRoot`.
- **`src/extract/vocab.rs`**:
  - Derive `#[derive(Clone)]` on `CarriedIndex` and `CarriedSymbol`.
- **`src/extract/resolve.rs`** (keep `<= 490` LOC):
  - Add `rel: String` to `FileCtx` (`#L13-L27`).
  - Keep `resolve()`'s public signature unchanged (`tests/fixtures/*.rs` compatibility).
  - Keep surrogate DB ID preservation completely out of `src/extract/resolve.rs`.
  - In `merge_fresh`, make `file_by_module` deterministically select the lexicographically smallest `FileCtx.rel` on module-path collision.

### B1.2 `src/build/diff.rs` — Interface Diff, Stable IDs & Bounded Fixed-Point
Create `src/build/diff.rs` with:
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedInterface {
    pub symbols: Vec<(String, String, String)>,        // sorted multiset: (qualname, kind, return_type)
    pub inherits: Vec<(String, String)>,               // sorted multiset: (src_qualname, dst_qualname)
    pub class_fields: Vec<(String, String, String)>,   // sorted multiset: (class_qualname, field, target_qualname)
    pub module_exports: Vec<(String, String, String)>, // sorted multiset: (module_qualname, exported_name, target_qualname)
    pub module_stars: Vec<(String, String)>,           // sorted multiset: (module_qualname, star_module)
}

pub struct PreservedIdMap {
    pub files: HashMap<String, i64>,   // rel -> old files.id
    pub symbols: Vec<Option<i64>>,     // 1:1 aligned with Resolution.symbols
}
```
Rules:
- `ResolvedInterface` **excludes** `signature`, `is_test`, `line_start`, `line_end`.
- `inherits` uses the exact `load_carried_inherits` predicate (`kind = 'inherits' AND dst_id IS NOT NULL AND confidence = 'EXTRACTED' AND NOT (src.kind = 'class' AND dst.kind IN ('trait', 'interface'))`).
- `old_interface.module_exports` joins `symbols` on `target_sym_id`.
- `match_stable_ids`:
  - `files`: map each `rel` to `old_map.get(rel).map(|s| s.id)`.
  - `symbols`: group `olddb.symbols` and `Resolution.symbols` by `(file_path, qualname, kind)`. Unique `(1:1)` matches preserve `old_id`. Duplicate groups `(N:N)` match positionally by ascending `line_start` only when `old_group.len() == fresh_group.len()`; otherwise emit `None` and mark that file as cardinality-mismatched.
- **Bounded Fixed-Point Expansion (`MAX_PROPAGATION_ROUNDS = 8`)**:
  - Structural propagation frontier `S` (transitive closure):
    - `inherits` subclasses (`edges` where `kind = 'inherits'`)
    - `class_fields.target_qualname` holders (multi-hop `x.b.c.run()`)
    - `module_stars` barrel chains
    - `module_exports` importers
  - **1-hop inbound `edges` fan-in**: query all `edges` (all kinds: `calls`, `imports`, `inherits`, `type_ref`) whose `dst_id` belongs to a symbol in `S`. These 1-hop callers enter `delta_files` and do **not** re-enter `S` unless re-extracting them shows `old_interface != new_interface` or a `match_stable_ids` cardinality mismatch.
  - Exceeding `MAX_PROPAGATION_ROUNDS = 8` aborts incremental planning and triggers `run_full_rebuild_locked`.

### B1.3 Ordered `run_build` Pipeline (`src/build.rs`, `src/build/plan.rs`, `src/build/extract.rs`, `src/db/query_state.rs`)
Execute in this exact order:
1. Acquire `BuildLock` (`src/db.rs`), compute `source_rev = read_head_sha(&root)` before `BEGIN`, walk and stat-classify into `changed_paths`, `deleted_paths`, and `carried`; load `old_map` (`FileStat`) and `old_error_paths` from `olddb`.
2. Extract `changed_paths` via `extract_units`.
3. **Stage 1 Resolve**: clone `changed_extractions` + `CarriedIndex` (excluding `changed_paths ∪ deleted_paths`), run `resolve()`, and build `new_interface` per edited file.
4. Seed structural propagation set `S` with: `deleted_paths`, newly added paths, files with `old_parse_status != "ok"` or `new_parse_status != "ok"`, files with `has_module_root_exports() == true`, files with `old_interface != new_interface`, and files failing `match_stable_ids` cardinality.
5. Run Bounded Fixed-Point (`MAX_PROPAGATION_ROUNDS = 8`) over `S` + 1-hop inbound `edges` fan-in; run `heal_gaps` for newly added/renamed symbols, extract healed files via `extract_units`, and feed healed files through Stage 1 interface-diff (replacing `extract_healed`'s `dirty_closure` loop in `src/build/extract.rs#L46-L58`). Remove now-unused `dirty_closure` from `src/db/query_state.rs` (and its re-export in `src/db.rs`).
6. Run `match_stable_ids` across the full `delta_files` set (`changed_paths ∪ propagated_files ∪ gap_healed_files`); if any propagated/healed file fails cardinality, expand its 1-hop inbound callers within `MAX_PROPAGATION_ROUNDS`.
7. Compute `carried_errors` from `old_error_paths ∩ carried` and run `parse_gate(&prep, &fe, carried_errors)`.
8. **Stage 2 Resolve**: if `propagated_files` and `gap_healed_files` are both empty, reuse Stage 1's `Resolution` directly; otherwise run `resolve()` once on all `delta_files` extractions + final `CarriedIndex`.
9. Persist via `write_index`; if `WriteOutcome::NeedsFullRebuild` is returned, roll back/drop `conn`, unlink `.new`, and call non-recursive `run_full_rebuild_locked(root, &lock, ...)` over all `prep.stats.files` with `carried` empty.

### B1.4 Temp-Table Carry-Forward, Explicit IDs & FTS5 Fix
- **`src/db/inserts/carry.rs` & `src/build/write.rs`**:
  - Call `ATTACH DATABASE '<old>' AS olddb` **before** `BEGIN`, and **do not** run `DETACH DATABASE olddb` inside `BEGIN..COMMIT` (close `conn` after `COMMIT` as current `carry.rs` does).
  - Split `carry_forward_unchanged` into:
    1. `carry_forward_prefix(new: &Connection, unchanged: &[CarryRow]) -> Result<()>`: creates `TEMP TABLE _carried_files (id INTEGER PRIMARY KEY)` and `TEMP TABLE _carried_syms (id INTEGER PRIMARY KEY)`, copies carried `files`, `symbols`, `class_fields`, `unresolved_calls`, `module_stars`, and `symbols_fts` FIRST, recording carried IDs in `_carried_files` / `_carried_syms`.
    2. `insert_files_with_ids` & `insert_symbols_with_ids` (`src/db/inserts.rs`): query `max_old_file_id` and `max_old_sym_id` from `olddb` before inserting; insert preserved rows with their `old_id` and `None` rows with monotonically allocated IDs `> max_old_*_id`.
    3. `carry_forward_edges_and_exports(new: &Connection) -> Result<CarryDropCounts>`: copies `olddb.edges` filtered by `src_id IN (SELECT id FROM temp._carried_syms) AND (dst_id IS NULL OR dst_id IN (SELECT id FROM main.symbols))` and `olddb.module_exports` filtered by `file_id IN (SELECT id FROM temp._carried_files) AND target_sym_id IN (SELECT id FROM main.symbols)`. Computes anti-join drop counts:
       ```sql
       SELECT COUNT(*) FROM olddb.edges e
       WHERE e.src_id IN (SELECT id FROM temp._carried_syms)
         AND e.dst_id IS NOT NULL
         AND e.dst_id NOT IN (SELECT id FROM main.symbols);
       ```
       (and analogous anti-join on `olddb.module_exports`). If `dropped_edges > 0 || dropped_exports > 0`, return `WriteOutcome::NeedsFullRebuild`.
- **`src/db/inserts.rs`**:
  - In `populate_symbols_fts` (`#L403-L429`), replace `WHERE id > max_carried_id` with `WHERE NOT EXISTS (SELECT 1 FROM symbols_fts WHERE rowid = symbols.id)` so edited symbols with preserved `old_id <= max_carried_id` always receive FTS5 entries.
  - Make `write_fts_text` `pub(crate)`.
- **`load_carried` Temp-Table Exclusion (`src/db/inserts/carry.rs`, `src/db/tests.rs`)**:
  - Update `load_carried(old: &Connection, carried_rels: &HashSet<String>, old_map: &HashMap<String, FileStat>)`:
    - When `carried_rels.len() * 2 > old_map.len()`, execute `CREATE TEMP TABLE IF NOT EXISTS _excluded_files (path TEXT PRIMARY KEY); DELETE FROM temp._excluded_files;`, insert `old_map.keys() \ carried_rels`, and filter `s.file_path NOT IN (SELECT path FROM temp._excluded_files)` (for `symbols`) and `f.path NOT IN (SELECT path FROM temp._excluded_files)` (for the 4 joined loaders).
    - When `<=`, retain existing `for_each_chunk` (`SQL_CHUNK = 500`) `IN (...)` queries.
  - Update `src/db/tests.rs#L134` so `load_carried_chunks_large_path_sets` continues exercising the `<=` chunked path, and add a dedicated test for the temp-table `>` path.

### B1.5 Build Telemetry & Audit Stratification
- **`src/journal/tests.rs` (Create), `src/journal/build_stats.rs` (Create), `src/journal.rs` (Modify)**:
  - Move unit tests from `src/journal.rs` to `src/journal/tests.rs` (keeping `src/journal.rs <= 460` LOC).
  - Define `BuildJournalStats { mode: &'static str, delta_files: usize, propagated_files: usize, carried_files: usize, walk_ms: f64, parse_ms: f64, resolve_ms: f64, db_ms: f64 }` (`mode` is `"noop"` or `"full"` in Phase B1; `"delta"` activates in Phase B2). Add `set_build_stats(&mut self, stats: BuildJournalStats)` and omit `"build"` from JSON when `None`.
- **`src/audit/collect.rs`, `src/audit/collect/parse.rs`, `src/audit/collect/tests.rs`, `src/audit/checks/runtime.rs`**:
  - Add `pub build_mode: Option<String>` to `Entry`, keeping `e.tool == "build"` intact (`is_priced("build")` and token savings remain unchanged). Update `Entry` literals in `src/audit/collect/tests.rs`.
  - In `src/audit/collect/parse.rs`, parse `"build".mode` accepting only `"noop" | "delta" | "full"` (mapping missing/unknown to `None`).
  - In `src/audit/checks/runtime.rs`, stratify `"build"` latencies by `build_mode`: `noop => (250.0, 1000.0)`, `delta => (1000.0, 4000.0)`, `full => (5000.0, 15000.0)`, legacy `None => (5000.0, 15000.0)`, evaluating each bucket when `n >= 20`.

### B1.6 Phase B1 Tests & Verification Gate
- Register `mod build_incremental_parity;` in `tests/cli/main.rs` and create `tests/cli/build_incremental_parity.rs` reusing `tests/cli/common.rs`.
- Implement `assert_logical_parity(db_inc, db_force)` comparing normalized tuples (mapping surrogate `files.id` and `symbols.id` via `(file_path, qualname, kind, line_start)`) across all 8 regular tables, `symbols_fts` content tokens, and deterministic `meta` counts (`file_count`, `symbol_count`, `edge_count`, `parse_error_count`, `unresolved_callee_count`).
- Add and run:
  - `b1_body_signature_line_edit_zero_propagation`
  - `b1_multihop_mro_class_fields_module_stars_moduleroot_parity`
  - `b1_match_stable_ids_duplicate_nn_and_mismatch`
  - `b1_fts5_updates_preserved_symbol_id_le_max_carried`
  - `b1_load_carried_chunked_and_temp_table_paths`
  - `b1_dropped_edges_triggers_run_full_rebuild_locked`
  - `b1_audit_stratified_and_legacy_buckets`
  - `b1_seeded_200_step_multilang_fuzzer_0x5EED_B1B2` (mutations: body edit, signature edit, return-type edit, rename, add/delete symbol, add/delete file, MRO/`class_fields`/barrel edit, syntax error introduce/fix)

Run and require exit `0`:
```sh
cargo test --locked --lib
cargo test --locked --test fixtures
cargo test --locked --test cli build_incremental_parity
cargo clippy --all-targets -- -D warnings
bash tests/scripts/hygiene_check.sh
```

---

## 4. Post-B1 Profiling Gate (Mandatory Stop-or-Go Checkpoint)

Run:
```sh
cargo build --release --locked && \
python3 bench/build_bench.py --bin target/release/eg \
  --corpus engram --corpus synthetic-500 --corpus synthetic-5000 \
  --runs 15 --warmup 3
```
1. **Verify G2**: `engram` hub-edit `p95` is reduced by `>= 50%` vs the `v1.2.1` baseline recorded in `B0.5`.
2. **Decision**:
   - **Proceed to Phase B2** if 1-file body-edit `p50 > 50ms` (`500` files) OR `p50 > 250ms` (`5,000` files) OR `db_ms > 30%` of wall time on either `500`-file or `5,000`-file body-edit benchmark.
   - **Stop after Phase B1** if all three bounds pass (`<= 50ms`, `<= 250ms`, `<= 30%`). Record results and skip Section 5.

---

## 5. Phase B2 — Cloned `.new` CoW `fs::copy` + SQL Delta (Conditional)

### B2.1 Pre-Clone Security Gate, `BuildLock::uid`, & Atomic Swap (`src/db.rs`, `src/db/security.rs`)
- In `src/db.rs` (keep `<= 475` LOC):
  - Add `pub fn uid(&self) -> Result<u32>` on `BuildLock` (`#[cfg(unix)]` via `self.file.metadata()?.uid()`).
  - Pass `&BuildLock` from `run_build` into `write_index`.
- In `src/db/security.rs`:
  - Add RO `validate_delta_source_db(conn: &Connection) -> bool` checking `user_version == 12`, zero triggers/views, and exact `sqlite_master` allowlist:
    - **14 `type='table'` entries**: `meta`, `files`, `symbols`, `class_fields`, `edges`, `unresolved_calls`, `module_exports`, `module_stars`, `symbols_fts`, `symbols_fts_config`, `symbols_fts_content`, `symbols_fts_data`, `symbols_fts_docsize`, `symbols_fts_idx`.
    - **15 `type='index'` entries**: `edges_dst_cover`, `edges_src`, `symbols_is_test`, `symbols_file`, `symbols_file_path`, `symbols_qualname`, `unresolved_calls_file_kind_line`, `unresolved_calls_kind`, `symbols_name`, `class_fields_file`, `class_fields_class`, `module_exports_file`, `module_stars_file`, `sqlite_autoindex_files_1`, `sqlite_autoindex_meta_1`.
- Pre-clone gate in `src/db.rs`:
  - **Hard-abort checks** (already enforced before lock): `reject_tracked_eg_dir`, `reject_symlink` on `.engram/`, `index.db`, and `index.db.new`.
  - **Safe full-rebuild fallback triggers** (unlink `.new` and fall back to fresh `.new` full build if any fails): `!force && delta_files.len() * 4 <= total_files && total_files > 0 && index_db.exists()`, Unix `.engram/` `uid() == lock.uid()`, `.engram/` `mode & 0o002 == 0`, `index.db` `nlink == 1`, `validate_delta_source_db(&ro_conn)`, or `std::fs::copy` failure.
- On pass:
  1. `std::fs::copy(&index_db, &index_db_new)`
  2. Open `.new` with `OpenFlags::SQLITE_OPEN_READ_WRITE` (no `CREATE`)
  3. Set `PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON; PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA temp_store = MEMORY;` + `SQLITE_DBCONFIG_DEFENSIVE = 1`
  4. Call `crate::db::delta::apply_delta(&conn, &payload)`
  5. If `DeltaOutcome::NeedsFullRebuild`, drop `conn`, unlink `.new`, and trigger `run_full_rebuild_locked`
  6. Otherwise drop `conn`, `fsync(&index_db_new)`, atomic `rename(&index_db_new, &index_db)` (with bounded 50ms retry on Windows `ERROR_ACCESS_DENIED`), and `fsync(.engram/)`.

### B2.2 Pure SQL Delta Writer (`src/db/delta.rs`, `src/build/write.rs`, `schema/index.sql`)
Create `src/db/delta.rs` defining `DeltaPayload` and `pub fn apply_delta(conn: &Connection, payload: &DeltaPayload) -> Result<DeltaOutcome>` (`DeltaOutcome::Committed(MetaTotals) | DeltaOutcome::NeedsFullRebuild`):
1. `BEGIN IMMEDIATE`.
2. Populate `TEMP TABLE _delta_file_ids (id INTEGER PRIMARY KEY)` (`delta_files ∪ deleted_files`) and `TEMP TABLE _removed_sym_ids (id INTEGER PRIMARY KEY)` (`old_syms` of `_delta_file_ids` minus `preserved_sym_ids`).
3. Orphan check: if any carried `edges.dst_id` (outside `_delta_file_ids`) or carried `module_exports.target_sym_id` (outside `_delta_file_ids`) references `_removed_sym_ids`, rollback and return `DeltaOutcome::NeedsFullRebuild`.
4. Delete child rows for `_delta_file_ids` (`edges` via `src_id`, `unresolved_calls`, `module_exports`, `module_stars`, `class_fields`).
5. Diff standalone content-storing `symbols_fts`: delete `WHERE rowid IN (SELECT id FROM temp._removed_sym_ids)` plus modified preserved symbol IDs; insert new/changed FTS5 rows via `crate::db::inserts::write_fts_text`.
6. Delete removed `symbols` (`temp._removed_sym_ids`) and removed `files`.
7. Upsert `files` and `symbols` via `INSERT INTO ... VALUES (...) ON CONFLICT(id) DO UPDATE SET ...` (**never** `INSERT OR REPLACE`).
8. Insert fresh child rows, apply `mtime_updates` in chunks of `<= 500`, run `write_meta_counts` + `write_meta_universe`, and `COMMIT`.
9. Update `BuildJournalStats.mode = "delta"` in `src/build/write.rs` / `src/build.rs`. Update comments only at `schema/index.sql#L63` and `src/db.rs#L5-L9`.

### B2.3 Extend Write-Path Check (`tests/scripts/write_path_check.sh`)
- Add a **separate** SQLite-open regex (`SQLITE_OPEN_READ_WRITE|SQLITE_OPEN_CREATE|Connection::open\(`) allowing only top-level `src/db.rs` and audited `rel == "db/memory_store.rs"`.
- Scope `*_tests.rs`, `*/tests.rs`, `#[cfg(test)]`, and string-literal exclusions **strictly** to the new SQLite-open regex (do not relax the existing `fs::write|...` regex).
- Add negative-control probes verifying unauthorized `Connection::open(` fails `write_path_check.sh`.

### B2.4 Phase B2 Tests & Final Pre-Merge Gate
Add and run:
- `b2_world_writable_nlink_trigger_extra_table_fallback_full` (`tests/cli/build_incremental_parity.rs`)
- `b2_apply_delta_orphan_dst_id_triggers_full_rebuild` (`tests/cli/build_incremental_parity.rs`)
- `b2_mtime_updates_over_500_chunked` (`tests/cli/build_incremental_parity.rs`)
- `b2_delta_threshold_over_quarter_falls_back_full` (`tests/cli/build_incremental_parity.rs`)
- `b2_mcp_cached_handle_invalidates_on_cow_atomic_swap` (`tests/mcp/build_telemetry.rs`, using `tests/mcp/common.rs` `Server`/`rpc`)

Run the full `AGENTS.md` §7 gate and final benchmark:
```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
python3 bench/build_bench.py --bin target/release/eg \
  --corpus engram --corpus synthetic-500 --corpus synthetic-5000 \
  --runs 15 --warmup 3
```
Required benchmark targets: `<= 50ms` `p50` at `500` files and `<= 250ms` `p50` at `5,000` files on 1-file body edits.

---

## 6. Critical Guardrails (Do Not Violate)

| Guardrail | Reason |
| :--- | :--- |
| Never run `DETACH DATABASE olddb` inside `BEGIN..COMMIT` | SQLite fails with `database olddb is locked` once `olddb` is read in a write tx. |
| Never use `INSERT OR REPLACE` under `PRAGMA foreign_keys = ON` | Implicit `DELETE` fails with `FOREIGN KEY constraint failed` on carried `edges.dst_id`. |
| Never keep `WHERE id > max_carried_id` in `populate_symbols_fts` | Preserved symbol IDs `<= max_carried_id` in edited files would miss FTS5 updates. |
| Never check `.engram/` with `mode & 0o022 == 0` | Standard Linux `umask 0002` creates `0o775`, silently disabling B2; check `mode & 0o002 == 0`. |
| Never add `unsafe` or `libc`/`nix` for `geteuid()` | Compare `.engram/` `uid()` against `BuildLock::uid()`. |
| Never call `run_build(..., force = true)` from inside `run_build` | `BuildLock` is already held and exits `4`; call `run_full_rebuild_locked`. |
| Never let any `.rs` file exceed `500` LOC | `hygiene_check.sh` fails; extract `guard/local.rs`, `journal/tests.rs`, `db/security.rs`. |
| Never apply test-file exclusions to `write_path_check.sh`'s `fs::write` regex | Weakens filesystem confinement; scope exclusions strictly to the SQLite-open regex. |
| Never skip recomputing `carried_errors` before `parse_gate` | Double-counts healed/propagated parse errors and triggers false exit-7 aborts. |
| Never include workstation paths or internal repo names | Fails `hygiene_check.sh` (`AGENTS.md` §6). |

---

## 7. Definition of Done & Handoff Prompt

- [ ] Phase B0 implemented, tested, and verified.
- [ ] Phase B1 implemented, 200-step fuzzer parity verified, and `>= 50%` `engram` hub `p95` reduction measured.
- [ ] Post-B1 Profiling Gate evaluated; Phase B2 implemented if triggered and `<= 50ms` / `<= 250ms` verified.
- [ ] All 6 `AGENTS.md` §7 commands pass with exit `0` and zero warnings.

### Suggested Prompt for Implementing Agent

```text
Implement docs/designs/2026-11-28_execution-plan_incremental-build-speedup.md in strict phase order (Phase B0 -> Phase B1 -> Post-B1 Profiling Gate -> Phase B2 if triggered). Read AGENTS.md and docs/designs/2026-11-28_incremental-build-speedup.md first. Verify all phase tests and linters after each phase, and stop at the Post-B1 Profiling Gate to report benchmark numbers before starting Phase B2.
```
