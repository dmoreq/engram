# Incremental Build Speedup (`eg build`)

- **Status**: Approved (Gate 2 Cycle 2 Reconciled — Owner Decisions Locked)
- **Date**: 2026-11-28
- **Predecessor**: [2026-11-28_concepts-brief_incremental-build-speedup.md](./2026-11-28_concepts-brief_incremental-build-speedup.md)
- **Gate 2 Review**: [2026-11-28_goldfish-review_incremental-build-speedup.md](../reports/2026-11-28_goldfish-review_incremental-build-speedup.md)
- **Governing Contracts**: [code-index.md](../architecture/code-index.md), [memory-store.md](../architecture/memory-store.md)

---

## Context & Problem Statement

| Aspect | Detail |
| :--- | :--- |
| **User / Agent** | Coding agents and developers running `eg build` after single-file or small-batch edits across 300–5,000+ file repositories. |
| **Current Baseline** | `engram` (`291` files, `4.42 MiB` DB) measures `p50 = 235.5ms / p95 = 480.4ms` across mixed `v1.2.0` incremental runs (`n=6`). Hub-file edits drag up to `180/291` (`61.9%`, measured on `src/error.rs`) and `312/428` (`72.9%`, measured on a 428-file reference Python corpus) into `dirty_closure`. Every incremental CLI build also spawns **4** `git` subprocesses: two file-enumeration calls (`git ls-files -z -- :(icase).engram` and `git ls-files -co --exclude-standard -z`, which remain for security and ignore-aware file discovery) plus `git status --porcelain` (`22.34ms`) and `git rev-parse HEAD` (`9.93ms`). |
| **Pain** | Even a 1-line body edit inside a hub file triggers transitive caller re-parsing, full-DB reconstruction (`files` through `symbols_fts`), and `~32ms` of `git status` + `git rev-parse` overhead inside the SQLite write lock. |
| **Invariant** | `eg build` must produce **100% logical parity** with `eg build --force` on every symbol, edge, `unresolved_calls` row, export, star re-export, and FTS5 entry, while keeping `SCHEMA_VERSION = 12` compatibility and all `AGENTS.md` §1 security invariants. |
| **Metrics & Exams** | 100% logical parity with `eg build --force` across a 200-step seeded multi-language differential fuzzer (`seed = 0x5EED_B1B2`); `propagated_files = 0` on hub body-only edits; Phase B1 `>= 50%` hub `p95` reduction on `engram` (measured against a same-machine `v1.2.1` baseline via `bench/build_bench.py`); Phase B2 `<= 50ms` `p50` (`500` files) and `<= 250ms` `p50` (`5,000` files) on `bench/build_bench.py`; all `AGENTS.md` §7 gates green. |

### Root Bottlenecks

1. **Transitive `dirty_closure` explosion (`src/db/query_state.rs`, `src/build/plan.rs`)**: `insert_symbols` assigns fresh SQLite `rowid`s to re-extracted files, breaking old `edges.dst_id` references. To prevent dangling edges, `dirty_closure` runs an unbounded reverse BFS across `edges`, pulling callers of callers into `fresh` (up to `61.9%` on `engram`, `72.9%` on the 428-file reference Python corpus).
2. **Whole-DB reconstruction (`src/build/write.rs`, `src/db/inserts/carry.rs`)**: Every non-noop build creates `.engram/index.db.new` from scratch, attaches the old DB, copies all unchanged rows, rebuilds 13 secondary indexes + FTS5 segments, and atomically swaps `.new` -> `index.db`.
3. **Subprocess & transaction overhead**: `git status --porcelain` (`22.34ms` at 291 files; `80–150ms` at 5,000 files) and `git rev-parse HEAD` (`9.93ms`) run inside the SQLite write lock (`src/build/write.rs`), and `write_meta_universe` + `load_carried` scale linearly with unchanged files.

### Terminology Glossary

| Term | Definition |
| :--- | :--- |
| **`hub file`** | A high fan-in source file (e.g., `>= 20` inbound callers/importers) whose edits historically trigger large `dirty_closure` fan-outs. |
| **`fresh` vs `carried`** | `fresh` (`delta_files`): files extracted/re-extracted in this build; `carried`: unchanged files whose prior DB rows are retained. |
| **`CarryRow`** | Lightweight struct (`rel`, `old_mtime`, `size`, `current_mtime`) representing an unchanged file whose content hash matched on disk after a timestamp change (`mtime_updates`). |
| **`dirty_closure`** | Existing reverse-BFS query (`src/db/query_state.rs`) that expands changed files to all transitive inbound callers. |
| **`heal_gaps`** | Existing query (`src/db/query_state.rs`) finding carried files with `unresolved_calls` or `AMBIGUOUS` edges whose target name matches newly added or renamed symbols. |
| **`load_carried`** | Loader (`src/db/inserts.rs`) reading unchanged symbols, inheritance, `class_fields`, `module_exports`, and `module_stars` from the prior DB for cross-file resolution. |
| **`MRO`** | Method Resolution Order across inheritance chains (`edges` where `kind = 'inherits'`). |
| **`barrel`** | A re-exporting index module (such as `__init__.py` or `index.ts`) that re-exports symbols or star-exports from child modules. |
| **`delta_files`** | The minimal set of files requiring re-extraction (`changed_paths ∪ propagated_files ∪ gap_healed_files`). |
| **`ResolvedInterface`** | Per-file resolved public contract (`symbols`, `inherits`, `class_fields`, `module_exports`, `module_stars`). |
| **`Stable Symbol ID`** | Preserving existing `files.id` and `symbols.id` across edits so carried inbound `edges.dst_id` remain valid without re-extracting callers. |
| **`CoW reflink`** | Copy-on-write clone triggered by `std::fs::copy` on APFS/Btrfs/XFS, duplicating `index.db` to `index.db.new` in near-`O(1)` time without touching the live read-only file. |
| **`McpIndexStamp` / `build.lock`** | `McpIndexStamp` (`src/db/open.rs`) tracks `(path, dev, ino, mtime_ns, len)` for `eg mcp` connection caching; `build.lock` (`src/db.rs`) is the advisory `flock` file held by `eg build`. |
| **`incremental_memory_hints`** | Build-time stderr warnings (`src/build/plan.rs`) surfacing active `guarding notes` (gotcha/decision memories) from `src/memory/guard.rs`, sanitized via `crate::query::sanitize`. |
| **`usage.log` / `eg audit`** | `usage.log` (`.engram/usage.log` & global) records per-command JSONL latency/savings telemetry; `eg audit` validates operational health and latency budgets against that log. |
| **`SQL_CHUNK`** | SQLite bind-parameter chunk size (`500`, `src/db/sql.rs`) keeping bound `IN (...)` lists safely under SQLite's 999-variable limit. |

---

## Goals & Non-Goals

### Goals
- **G1 (Phase B0 — `SCHEMA_VERSION = 12`)**: Eliminate `git status --porcelain` and `git rev-parse HEAD` from `eg build`'s critical path via a direct `.git/HEAD` reader (moving working-tree dirty probing lazily to `eg doctor`); scope `incremental_memory_hints` strictly to `changed_paths` in repo-local memory; fix `carried_errors` double-counting in `parse_gate`; harden all index opens (`open_for_query`, `try_open_index`, `probe_old`) with `trusted_schema = OFF` + `SQLITE_DBCONFIG_DEFENSIVE`; ship `bench/build_bench.py`.
- **G2 (Phase B1 — `SCHEMA_VERSION = 12`)**: Preserve Stable File IDs and Symbol IDs; compute per-file `ResolvedInterface` diffs so verified body-only hub edits produce `propagated_files = 0` while interface edits propagate via bounded fixed-point across multi-hop MRO, `class_fields`, `module_stars`, and `ImportTarget::ModuleRoot` with 100% `--force` parity; achieve `>= 50%` hub-file `p95` reduction on `engram`; stratify `eg audit` build telemetry by `noop | delta | full`.
- **G3 (Phase B2 — `SCHEMA_VERSION = 12`, Gated by Post-B1 Profiling)**: Replace full-DB reconstruction on small deltas (`delta_files.len() * 4 <= total_files`) with **Cloned `.new` (CoW `fs::copy`) + SQL Delta (`journal_mode=OFF; synchronous=OFF`) + `fsync` + atomic `rename`**, targeting `<= 50ms` `p50` at `500` files and `<= 250ms` `p50` at `5,000` files on 1-file body edits.

### Non-Goals
- **NG1**: Modifying `SCHEMA_VERSION` (stays `12` across Phase B0, Phase B1, and Phase B2) or adding new `heal_gaps` columns/indexes (`dst_leaf` deferred unless Post-B1 profiling shows `heal_gaps > 15%` on interface edits).
- **NG2**: Replacing `load_carried` with On-Demand SQLite Symbol Resolution (deferred to a follow-up spec unless Post-B2 profiling shows `load_carried > 30%` of wall time).
- **NG3**: Background file watchers, indexing daemons, Git hooks, or out-of-band index invalidation (`AGENTS.md` §1).
- **NG4**: Speculative env-var kill-switches (`ENGRAM_NO_INTERFACE_DIFF`, `ENGRAM_MCP_NO_CACHE`) or unread `meta` counters (`last_full_build_at`, `busy_fallback_count`, `consecutive_delta_builds`); `eg build --force` is the single escape hatch.

---

## Architecture & Key Design Decisions

### Alternatives Evaluated (Owner Decisions Locked)

| Option | Mechanism | Outcome | Why Winner Won / Losers Lost |
| :--- | :--- | :--- | :--- |
| **Phase B1: Stable IDs + Interface-Diff Fixed-Point** | Preserve `files.id`/`symbols.id` via `match_stable_ids`; run Stage 1 resolution on `changed_paths` to compare `ResolvedInterface`; propagate only when `old_interface != new_interface` (or `ModuleRoot` / parse error / cardinality mismatch) across MRO, `class_fields`, `module_stars`, and 1-hop callers. | **Chosen** | Body-only hub edits yield `propagated_files = 0` with 100% `--force` parity. Losers: 1-hop propagation fails multi-hop MRO/`class_fields`; signature-hash-only misses `return_type`/barrel propagation. |
| **Phase B2: Cloned `.new` CoW `fs::copy` + SQL Delta** | Run hard security + `sqlite_master` allowlist checks; `fs::copy` `index.db` to `index.db.new` (CoW reflink); apply delta transaction (`journal_mode=OFF; synchronous=OFF`); `fsync` + atomic `rename`. | **Chosen** | Eliminates `SQLITE_BUSY`, hot-journal recovery, `-journal` sidecars, `SCHEMA_VERSION` bump, and live-DB corruption risk while keeping `McpIndexStamp` inode-swap semantics intact. Losers: In-place `DELETE` journal adds `SQLITE_BUSY` + recovery + schema-bump complexity; deferring B2 leaves `O(N)` index rebuilds unaddressed at 5k files. |
| **`source_rev`: Direct `.git/HEAD` in `eg build` + Lazy Dirty in `eg doctor`** | Read `.git/HEAD` + ref directly (`< 1ms`, via `resolve_git_dirs`); drop `git status --porcelain` from `eg build`; compute dirty status lazily in `eg doctor`. | **Chosen** | Removes `22–150ms` `git status` floor from `eg build` and preserves 100% `--force` parity. Loser: keeping `git status` blocks `< 50ms`/`< 250ms` targets. |
| **`heal_gaps`: Keep `SCHEMA_VERSION = 12`** | Reuse existing `unresolved_calls_kind(kind, dst_name)` (`schema/indexes.sql`); defer `dst_leaf` / `edges(dst_name, confidence)`. | **Chosen** | Zero DB bloat or v12->v13 rebuild migration; body edits trigger `heal_gaps` for `0ms`. Losers: `dst_leaf` or extra index requires `SCHEMA_VERSION = 13`. |
| **Ops Knobs: Single `--force` Escape Hatch** | Drop speculative env vars and unread `meta` counters; rely on `eg build --force` and `usage.log` `build` telemetry (`noop \| delta \| full`). | **Chosen** | Minimal test surface and zero config drift. Loser: env-var kill-switches add untested branches and maintenance debt. |

### Critical User Journeys (CUJs)

1. **Body-only hub edit**: Developer/agent edits a function body in a high-fan-in module and runs `eg build`. `ResolvedInterface` is unchanged (`propagated_files = 0`), stable IDs are preserved, and only the edited file's edges/FTS5 rows update (`mode = "delta"` in Phase B2).
2. **Interface edit (return type, base class, `class_field`, or barrel re-export)**: `ResolvedInterface` differs; bounded fixed-point propagation re-extracts affected subclasses, field holders, barrel importers, and 1-hop callers so `callers`/`callees`/`impact` match `eg build --force` 100%.
3. **Concurrent `eg mcp` / `eg dashboard` / `eg audit` reader during Phase B2**: Readers open `index.db` `SQLITE_OPEN_READ_ONLY`. Phase B2 writes exclusively to `index.db.new` and atomically swaps via `rename`. Zero `SQLITE_BUSY` errors or orphan `-journal` files occur; `McpIndexStamp` detects the `(dev, ino)` swap (and `mtime_ns`/`len` on non-Unix) and reopens cleanly.
4. **Trust violation vs fallback**: Hard trust violations (tracked `.engram/`, symlinked `.engram/`, `index.db`, or `index.db.new`) abort `eg build` immediately without writing `.new`. Safe eligibility failures (missing `index.db`, empty repo, `user_version != 12`, `delta_files * 4 > total_files`, wrong directory UID/world-writable `0o002`, `nlink != 1`, `sqlite_master` mismatch, `fs::copy` error, or orphan carried-edge deletion) unlink any non-symlink `.new` and fall back to a fresh `.new` full build (`mode = "full"`).
5. **Repo-local memory hints**: `eg build` displays at most 5 repo-local guarding notes matching `changed_paths` (sanitized via `crate::query::sanitize`), suppressing global notes and propagated files.

### Phased Architecture (`Phase B0 -> Phase B1 -> Post-B1 Gate -> Phase B2`)

```
[Walk + Stat Classify] -> [changed_paths (disk)]
        │
        ├─ Phase B0: Direct .git/HEAD SHA (<1ms); scoped local hints; SQLite hardening
        │
        ├─ Phase B1: Stage 1 Resolve(changed_paths + old carried)
        │              ├─ No interface/ModuleRoot/parse/cardinality change -> Stage 1 reused
        │              └─ Change detected -> Bounded Fixed-Point + heal_gaps -> Stage 2 Resolve
        │
        ├─ Post-B1 Gate (bench/build_bench.py: engram + 500 + 5,000 corpora, p50)
        │              └─ Go to B2 if 500-file > 50ms OR 5k-file > 250ms OR db_ms > 30%
        │
        └─ Phase B2: Eligible (!force && delta_files*4 <= total_files && pre-clone checks pass)
                       ├─ Yes -> fs::copy(index.db -> .new) -> SQL Delta -> fsync -> rename
                       └─ No  -> Fresh .new full build (mode = "full") -> fsync -> rename
```

### Security & Trust Boundaries

- **Hard-Abort Checks (exit non-zero, never write `.new`)**: `reject_tracked_eg_dir`, `reject_symlink` on `.engram/`, `index.db`, and `index.db.new`.
- **Safe Full-Rebuild Fallback Triggers (Phase B2 pre-clone gate)**:
  - Unix: `.engram/` `MetadataExt::uid() != BuildLock::uid()`, `.engram/` `mode & 0o002 != 0` (compatible with `umask 0002`), or `index.db` `nlink != 1`.
  - RO `index.db` inspection (`trusted_schema = OFF`, `SQLITE_DBCONFIG_DEFENSIVE = 1`): `user_version != 12`, any trigger or view, or any mismatch against the exact `sqlite_master` allowlist (14 tables, 15 indexes).
- **Direct `.git/HEAD` Reader (Phase B0)**: Resolves `(git_dir, common_dir)` via `crate::repo::resolve_git_dirs`, enforces symlink rejection, bounded reads (`<= 4 KiB`), and canonical path containment inside `.git/` before reading ref files.
- **Write Confinement (`AGENTS.md` §1)**: All RW opens (`SQLITE_OPEN_READ_WRITE`), `fs::copy`, `fsync`, and `rename` stay strictly inside top-level `src/db.rs` (with `src/db/delta.rs` receiving an already-opened `&Connection`).

### Telemetry & Audit Contract

- **`usage.log` (`BuildJournalStats`)**: Records optional `build: { mode, delta_files, propagated_files, carried_files, walk_ms, parse_ms, resolve_ms, db_ms }` where `mode` is `"noop" | "delta" | "full"`.
  - `"noop"`: `delta_files == 0 && deleted_paths == 0 && mtime_updates == 0`.
  - `"delta"`: Phase B2 CoW-cloned SQL delta executes (including `mtime_updates`-only runs in B2).
  - `"full"`: All non-noop Phase B0/B1 builds and any B2 full-rebuild fallback.
- **`eg audit` Stratification**: `src/audit/collect/parse.rs` parses `"build"` (`Entry.build_mode`), keeping `e.tool == "build"` intact for `is_priced("build")` and token savings; `src/audit/checks/runtime.rs` evaluates latency budgets per `mode` when `n >= 20` for that mode (skipping modes with `n < 20`).

---

## Risks and Limits

| Risk / Limit | Impact | Mitigation / Boundary |
| :--- | :--- | :--- |
| **Non-CoW Filesystems (ext4/NTFS)** | `std::fs::copy` performs a full file copy instead of a `O(1)` CoW reflink. | Falls back cleanly to full `.new` rebuild if delta exceeds threshold; Post-B1 gate verifies real gains on target macOS APFS / Linux Btrfs/XFS hosts. |
| **Carried `export * as ns` Barrels** | `SCHEMA_VERSION = 12` has no `module_roots` table, so unedited carried barrels follow existing v12 resolver behavior (`src/extract/resolve/bindings.rs#L383-L390`). | Edited files containing `ImportTarget::ModuleRoot` unconditionally propagate in Stage 1. |
| **`heal_gaps` Suffix `GLOB`** | `gap_files_for_new_names` uses `GLOB '*.' || ?1` over `unresolved_calls` and `AMBIGUOUS` edges when adding/renaming symbols (`0ms` on body edits). | Reuses `unresolved_calls_kind(kind, dst_name)`; deferred `dst_leaf` column is documented and only triggered if Post-B1 profiling shows `heal_gaps > 15%`. |
| **Windows Rename Contention** | `rename(&index_db_new, &index_db)` can hit `ERROR_ACCESS_DENIED` while an external reader holds a file handle. | Bounded 50ms retry loop around `rename` in `src/db.rs`, then surface `EgError::Io`. |
| **Carried-Edge `dst_id` Deletion** | Deleting or dropping a symbol in a delta file can leave a carried edge or export pointing to a removed symbol ID. | Pre-delete check in `src/db/delta.rs` aborts the delta transaction, removes `.new`, and calls `run_full_rebuild_locked`. |
| **`load_carried` Memory/CPU at 5k+ Files** | Reading all unchanged symbols into memory stays `O(carried)`. | Temp-table `_excluded_files` removes `SQL_CHUNK` overflow; On-Demand SQLite Resolution remains cleanly decoupled for a future spec if Post-B2 shows `load_carried > 30%`. |

---

## Detailed Implementation Plan

### Phase B0 — Quick Wins, Hardening & Benchmark Harness (`SCHEMA_VERSION = 12`)

1. **Direct `.git/HEAD` Reader (`src/repo.rs`, `src/db/meta.rs`, `src/doctor.rs`)**:
   - In `src/repo.rs`, add `pub fn resolve_git_dirs(root: &Path) -> Option<(PathBuf, PathBuf)>` returning `(git_dir, common_dir)` for ordinary `.git/` directories and linked worktrees (reused by `worktree_main_root`). Submodule `.git` files (`.git/modules/...`) return `None` and fall back to `git rev-parse HEAD`.
   - In `src/db/meta.rs`, delete unused `source_rev_with_dirty` and replace `source_rev(root)` with `read_head_sha(root)`:
     - Read `<git_dir>/HEAD` via `symlink_metadata` (reject symlinks, read `<= 4096` bytes).
     - If 40-char or 64-char hex, return directly. If `ref: <rel>`, reject `..`, leading `/`, or `\`; resolve `refs/bisect/*` and `refs/worktree/*` under `git_dir`, and all other `refs/*` via `common_dir.join(rel)` canonicalized inside `common_dir.join("refs")`, reading `<= 128` bytes.
     - On `packed-refs`, unborn/unexpected formats, or `resolve_git_dirs == None`, fall back to `git_cmd(root, &["rev-parse", "HEAD"])`; on any git failure (missing binary, I/O error, non-zero exit), return `"unknown"`.
   - Compute `source_rev` in `BuildPrep` (`src/build.rs`) before `BEGIN`, passing `&prep.source_rev` into `write_meta_identity` (`src/build/write.rs`).
   - Change `source_dirty(root)` (`src/db/meta.rs`) to return `Option<bool>` (`None` when `git status --porcelain` fails, e.g. non-git dir). In `src/doctor.rs`, append `"  working tree: dirty"` / `"  working tree: clean"` only when `Some(b)`.
2. **Scoped Repo-Local Memory Hints (`src/memory/guard.rs`, `src/memory/guard/local.rs`, `src/build/plan.rs`, `src/build.rs`)**:
   - Record disk-only `changed_paths: HashSet<String>` on `Classified` (`src/build/plan.rs`, excluding deleted/propagated/healed files).
   - Extract `pub fn find_local_guarding_notes(root: &Path, paths: &[&str], symbols: &[&str]) -> Vec<GuardedNote>` into `src/memory/guard/local.rs` (keeping `src/memory/guard.rs <= 500` LOC). Open only the repo-local `.engram/memory.db`; return `Vec::new()` on `EgError::NoMemory` or missing store, querying the same active guarding kinds as `find_guarding_notes`.
   - In `src/build/plan.rs::incremental_memory_hints`, pass `changed_paths` (non-deleted files on disk), sanitize each line via `crate::query::sanitize`, cap at `5` hints, and append `  (+{n} more repo-local hints omitted)` when truncated. Update `tests/cli/memory_enhancements.rs` assertions for the `5`-hint cap and omission format.
3. **`carried_errors` Fix (`src/build/extract.rs`, `src/build.rs`, `src/db/query_state.rs`)**:
   - Remove `*carried_errors -= crate::db::old_error_count(c, &healed)?;` from `absorb_batch` (`src/build/extract.rs#L19`).
   - Load `old_error_paths: HashSet<String>` once in `prepare_build` (`src/db/query_state.rs`, from `files WHERE parse_status != 'ok'`), and compute `carried_errors = prep.cls.carried.iter().filter(|c| prep.old_error_paths.contains(&c.rel)).count()` directly before `parse_gate` (`src/build.rs#L157`).
4. **SQLite Open Hardening (`src/db/open.rs`, `src/db/query_state.rs`)**:
   - Execute `PRAGMA trusted_schema = OFF;` and `conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)` in `open_for_query` (`?`), `try_open_index` (`.map_err(|_| IndexOpenError::Corrupt)?`), and `probe_old` (`Option` early return).
5. **Reproducible Benchmark Harness (`bench/build_bench.py`)**:
   - Create stdlib-only Python 3.10+ `bench/build_bench.py` (`--bin target/release/eg`, `--runs 15`, `--warmup 3`). Prerequisite: `cargo build --release --locked`.
   - Copies `engram` to a temp dir before mutating files, generates deterministic fixed-seed (`seed = 42`) `500`-file and `5,000`-file Python/TS/Rust corpora (with `>= 25` fan-in hub modules), and parses `usage.log` sub-ms `build` JSON (`walk_ms`, `parse_ms`, `resolve_ms`, `db_ms`) alongside wall time.

### Phase B1 — Stable Symbol IDs & Interface-Diff Propagation (`SCHEMA_VERSION = 12`)

6. **`FileExtraction.rel` & `Clone` (`src/extract.rs`, `src/extract/vocab.rs`, `src/extract/resolve.rs`)**:
   - Add `pub rel: String` to `FileExtraction` (`src/extract.rs#L233-L270`), populated as `rel: rel.to_string()` inside `FileExtraction::for_file` (`src/extract.rs#L276`), and add `rel: String` to `FileCtx` (`src/extract/resolve.rs#L13-L27`).
   - Derive `#[derive(Clone)]` on `FileExtraction` and its 8 nested structs (`FileBindings`, `Assignment`, `SelfField`, `ParamType`, `ArrowParam`, `CallSite`, `Callee`, `ImportEdgeCandidate`) in `src/extract.rs`, plus `CarriedIndex` and `CarriedSymbol` in `src/extract/vocab.rs`.
   - Add `pub(crate) fn has_module_root_exports(&self) -> bool` on `FileExtraction` (checks `self.bindings` for `ImportTarget::ModuleRoot`).
   - Keep `resolve()`'s signature unchanged (`tests/fixtures/*.rs` compatibility), keep DB surrogate-ID preservation solely in `src/build/diff.rs` and `src/build/write.rs`, and make `file_by_module` deterministically pick the lexicographically smallest `FileCtx.rel` on module-path collision.
7. **`src/build/diff.rs`, `src/build.rs`, `src/build/plan.rs`, `src/build/extract.rs` — Ordered Pipeline & Bounded Fixed-Point**:
   - Define in `src/build/diff.rs`:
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
   - `ResolvedInterface` excludes `signature`, `is_test`, `line_start`, `line_end`. `inherits` uses the exact `load_carried_inherits` filter (`kind = 'inherits' AND dst_id IS NOT NULL AND confidence = 'EXTRACTED' AND NOT (src.kind = 'class' AND dst.kind IN ('trait', 'interface'))`). `old_interface.module_exports` joins `symbols` on `target_sym_id`.
   - Ordered `run_build` pipeline (`src/build.rs`):
     1. Acquire `BuildLock`, compute `source_rev = read_head_sha(root)` before `BEGIN`, walk + stat-classify into `changed_paths`, `deleted_paths`, and `carried`; load `FileStat` (`id`, `mtime`, `size`, `content_hash`, `parse_status`) into `old_map` and `old_error_paths` from `olddb`.
     2. Extract `changed_paths` via `extract_units`.
     3. **Stage 1 Resolve**: clone `changed_extractions` + `CarriedIndex` (excluding `changed_paths ∪ deleted_paths`), run `resolve()`, and build `new_interface` per edited file.
     4. Seed structural propagation set `S` with: `deleted_paths`, newly added paths, files with `old_parse_status != "ok"` or `new_parse_status != "ok"`, files with `has_module_root_exports() == true`, files with `old_interface != new_interface`, and files failing `match_stable_ids` cardinality.
     5. **Bounded Fixed-Point (`MAX_PROPAGATION_ROUNDS = 8`)**: expand `S` transitively over `olddb` (`inherits` subclasses, `class_fields.target_qualname` holders, `module_stars` barrels, `module_exports` importers), then take **1-hop inbound `edges` fan-in** (all `edges.kind`: `calls`, `imports`, `inherits`, `type_ref`) targeting symbols in `S` (1-hop callers enter `delta_files` and do not re-enter `S` unless their own `ResolvedInterface` changes or `match_stable_ids` fails). Run `heal_gaps` for new/renamed symbols, extract healed files, and check them through Stage 1 interface-diff (replacing `extract_healed`'s `dirty_closure` loop in `src/build/extract.rs`). Exceeding `MAX_PROPAGATION_ROUNDS = 8` falls back to `run_full_rebuild_locked`. Remove now-unused `dirty_closure` (`src/db/query_state.rs`).
     6. Run `match_stable_ids` across all `delta_files`: `PreservedIdMap.files` maps `rel -> old_map[rel].id`; `PreservedIdMap.symbols` matches `(file_path, qualname, kind)` against `olddb.symbols` (`1:1` preserves `old_id`; `N:N` duplicate groups match positionally by ascending `line_start` when `old_group.len() == fresh_group.len()`, else assign `None`). If any propagated/healed file fails cardinality, expand its 1-hop inbound callers within `MAX_PROPAGATION_ROUNDS`.
     7. Compute `carried_errors` from `old_error_paths ∩ carried` and run `parse_gate`.
     8. **Stage 2 Resolve**: reuse Stage 1 `Resolution` if `propagated_files` and `gap_healed_files` are empty; else run `resolve()` once on all `delta_files` extractions + final `CarriedIndex`.
     9. Persist via B1 or B2; on `WriteOutcome::NeedsFullRebuild`, roll back/close `conn`, unlink `.new`, and call non-recursive `run_full_rebuild_locked(root, &lock, ...)` over all `prep.stats.files` with `carried` empty.
8. **Temp-Table Carry-Forward, Explicit IDs & FTS5 Fix (`src/db/inserts/carry.rs`, `src/db/inserts.rs`, `src/build/write.rs`, `src/db/tests.rs`)**:
   - Call `ATTACH DATABASE '<old>' AS olddb` **before** `BEGIN`, and omit `DETACH DATABASE olddb` inside the transaction (relying on `conn.close()` after `COMMIT`, as current `carry.rs` does).
   - Split carry-forward into:
     - `carry_forward_prefix(new, unchanged)`: creates `TEMP TABLE _carried_files (id INTEGER PRIMARY KEY)` and `TEMP TABLE _carried_syms (id INTEGER PRIMARY KEY)`, copies carried `files`, `symbols`, `class_fields`, `unresolved_calls`, `module_stars`, and `symbols_fts` FIRST.
     - `insert_files_with_ids` and `insert_symbols_with_ids` (`src/db/inserts.rs`): read `max_old_file_id` and `max_old_sym_id` from `olddb` before writes, insert preserved rows with their `old_id` and `None` rows with monotonically allocated IDs `> max_old_*_id`.
     - `carry_forward_edges_and_exports(new) -> Result<CarryDropCounts>`: copies `olddb.edges` filtered by `src_id IN (SELECT id FROM temp._carried_syms) AND (dst_id IS NULL OR dst_id IN (SELECT id FROM main.symbols))` and `olddb.module_exports` filtered by `file_id IN (SELECT id FROM temp._carried_files) AND target_sym_id IN (SELECT id FROM main.symbols)`. Checks `dropped_edges = SELECT COUNT(*) FROM olddb.edges e WHERE e.src_id IN (SELECT id FROM temp._carried_syms) AND e.dst_id IS NOT NULL AND e.dst_id NOT IN (SELECT id FROM main.symbols)` (and analogous `dropped_exports` anti-join); if `> 0`, returns `WriteOutcome::NeedsFullRebuild`.
   - In `populate_symbols_fts` (`src/db/inserts.rs#L403-L429`), replace `WHERE id > max_carried_id` with `WHERE NOT EXISTS (SELECT 1 FROM symbols_fts WHERE rowid = symbols.id)` so edited symbols with preserved `old_id <= max_carried_id` receive FTS5 entries. Make `write_fts_text` `pub(crate)`.
   - In `src/db/inserts/carry.rs` (keeping `src/db/inserts.rs <= 500` LOC), update `load_carried(old: &Connection, carried_rels: &HashSet<String>, old_map: &HashMap<String, FileStat>)`: when `carried_rels.len() * 2 > old_map.len()`, run `CREATE TEMP TABLE IF NOT EXISTS _excluded_files (path TEXT PRIMARY KEY); DELETE FROM temp._excluded_files;`, insert `old_map.keys() \ carried_rels`, and filter `NOT IN (SELECT path FROM temp._excluded_files)`; in the `<=` branch, retain existing `for_each_chunk` (`SQL_CHUNK = 500`) `IN (...)` queries. Update `src/db/tests.rs#L134` and keep `load_carried_chunks_large_path_sets` testing the `<=` path alongside a new temp-table test.
9. **Build Telemetry & Audit Stratification (`src/journal/build_stats.rs`, `src/journal/tests.rs`, `src/journal.rs`, `src/audit/collect.rs`, `src/audit/collect/parse.rs`, `src/audit/collect/tests.rs`, `src/audit/checks/runtime.rs`)**:
   - Move `src/journal.rs` unit tests to `src/journal/tests.rs` (keeping `src/journal.rs <= 460` LOC). Create `src/journal/build_stats.rs` defining `BuildJournalStats { mode: &'static str, delta_files: usize, propagated_files: usize, carried_files: usize, walk_ms: f64, parse_ms: f64, resolve_ms: f64, db_ms: f64 }` and `set_build_stats(&mut self, stats: BuildJournalStats)` called from `run_build` (`"build"` omitted when `None`).
   - Add `build_mode: Option<String>` to `Entry` (`src/audit/collect.rs`, updating `src/audit/collect/tests.rs`), parse `"build".mode` in `src/audit/collect/parse.rs` (accepting only `"noop" | "delta" | "full"`, mapping missing/unknown to `None`), and keep `e.tool == "build"` intact.
   - In `src/audit/checks/runtime.rs`, stratify `"build"` latencies by `build_mode`: `noop => (250.0, 1000.0)`, `delta => (1000.0, 4000.0)`, `full => (5000.0, 15000.0)`, legacy `None => (5000.0, 15000.0)`, evaluating each bucket when `n >= 20`.

### Post-B1 Profiling Gate

- Run `cargo build --release --locked && python3 bench/build_bench.py --bin target/release/eg --corpus engram --corpus synthetic-500 --corpus synthetic-5000 --runs 15 --warmup 3`.
- Verify Phase B1 G2 target: `engram` hub `p95` reduced by `>= 50%` vs same-machine `v1.2.1` baseline.
- **Proceed to Phase B2** if 1-file body-edit `p50 > 50ms` (`500` files) OR `p50 > 250ms` (`5,000` files) OR `db_ms > 30%` of wall time on either `500`-file or `5,000`-file body-edit benchmark.
- **Stop after Phase B1** if all three bounds are already met (`<= 50ms`, `<= 250ms`, `<= 30%`).

### Phase B2 — Cloned `.new` CoW `fs::copy` + SQL Delta (`SCHEMA_VERSION = 12`, Gated)

10. **Pre-Clone Security Gate & Cloned `.new` Execution (`src/db.rs`, `src/db/security.rs`, `src/db/delta.rs`, `schema/index.sql`)**:
    - Add `BuildLock::uid(&self) -> Result<u32>` (`#[cfg(unix)]`) in `src/db.rs` and pass `&BuildLock` into `write_index`.
    - Offload the RO `sqlite_master` 14-table / 15-index validator into `src/db/security.rs` (keeping `src/db.rs <= 475` LOC).
    - Pre-clone gate in `src/db.rs`: eligible when `!force && delta_files.len() * 4 <= total_files && total_files > 0 && index_db.exists()`:
      - Hard-abort checks (`reject_tracked_eg_dir`, `reject_symlink` on `.engram/`, `index.db`, `index.db.new`).
      - Safe fallback checks (unlink `.new` and run fresh full build if any fails): Unix `.engram/` `uid() == lock.uid()`, `.engram/` `mode & 0o002 == 0`, `index.db` `nlink == 1`, `user_version == 12`, zero triggers/views, exact `sqlite_master` allowlist (**14** tables: `meta`, `files`, `symbols`, `class_fields`, `edges`, `unresolved_calls`, `module_exports`, `module_stars`, `symbols_fts`, `symbols_fts_config`, `symbols_fts_content`, `symbols_fts_data`, `symbols_fts_docsize`, `symbols_fts_idx`; **15** indexes: `edges_dst_cover`, `edges_src`, `symbols_is_test`, `symbols_file`, `symbols_file_path`, `symbols_qualname`, `unresolved_calls_file_kind_line`, `unresolved_calls_kind`, `symbols_name`, `class_fields_file`, `class_fields_class`, `module_exports_file`, `module_stars_file`, `sqlite_autoindex_files_1`, `sqlite_autoindex_meta_1`).
    - On pass: `std::fs::copy(&index_db, &index_db_new)` (on error, unlink `.new` and fall back to fresh `.new` full build), open `.new` with `SQLITE_OPEN_READ_WRITE` (no `CREATE`), set `PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON; PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA temp_store = MEMORY;` + `SQLITE_DBCONFIG_DEFENSIVE = 1`.
    - Call `crate::db::delta::apply_delta(&conn, &DeltaPayload)` (`src/db/delta.rs`) returning `Result<DeltaOutcome>` (`Committed(MetaTotals) | NeedsFullRebuild`):
      - `BEGIN IMMEDIATE`.
      - Populate `TEMP TABLE _delta_file_ids` and `TEMP TABLE _removed_sym_ids` (`old_syms` of `delta_files ∪ deleted_files` minus `preserved_sym_ids`).
      - Check orphan references: `SELECT EXISTS(SELECT 1 FROM edges e WHERE e.dst_id IN (SELECT id FROM temp._removed_sym_ids) AND e.src_id NOT IN (SELECT id FROM symbols WHERE file_id IN (SELECT id FROM temp._delta_file_ids)))` OR analogous `module_exports.target_sym_id` check -> if true, rollback and return `DeltaOutcome::NeedsFullRebuild` (caller drops conn, unlinks `.new`, calls `run_full_rebuild_locked`).
      - Delete child rows for `temp._delta_file_ids` (`edges` via `src_id`, `unresolved_calls`, `module_exports`, `module_stars`, `class_fields`).
      - Diff standalone content-storing `symbols_fts`: delete `WHERE rowid IN (SELECT id FROM temp._removed_sym_ids)` and changed preserved IDs; insert new/changed entries via `crate::db::inserts::write_fts_text`.
      - Delete removed `symbols` (`temp._removed_sym_ids`) and removed `files`; upsert `files` and `symbols` via `INSERT ... ON CONFLICT(id) DO UPDATE SET ...` (**never** `INSERT OR REPLACE` under `foreign_keys = ON`); insert fresh child rows; apply `mtime_updates` in chunks of `<= 500`; call `write_meta_counts` + `write_meta_universe`; `COMMIT`.
    - Drop connection, `fsync(&index_db_new)`, atomic `rename(&index_db_new, &index_db)` (bounded 50ms retry on Windows `ERROR_ACCESS_DENIED`), `fsync(.engram/)`.
    - Update comment at `schema/index.sql#L63` and `src/db.rs#L5-L9` to reflect Phase B2 delta support.
11. **Write-Path Gate (`tests/scripts/write_path_check.sh`)**:
    - Add a **separate** SQLite-open regex (`SQLITE_OPEN_READ_WRITE|SQLITE_OPEN_CREATE|Connection::open\(`) with `rel == "db/memory_store.rs"` audited exception (since `memory_store.rs` writes the separate `memory.db`), excluding `*_tests.rs`, `*/tests.rs`, `#[cfg(test)]` blocks, and string literals strictly on this new SQLite-open regex (leaving the existing `fs::write|...` regex's `walk.rs`-only strip untouched). Add negative-control probes verifying unauthorized `Connection::open(` fails `write_path_check.sh`.

### File Ledger (All Phases — 500-LOC Hard Cap Enforced)

| File | Action | Purpose / LOC Cap |
| :--- | :--- | :--- |
| `src/repo.rs` | Modify | B0: Add `resolve_git_dirs` returning `(git_dir, common_dir)`. |
| `src/db/meta.rs` | Modify | B0: Direct `.git/HEAD` reader (`read_head_sha`), `source_dirty -> Option<bool>`, drop `source_rev_with_dirty`. |
| `src/doctor.rs` | Modify | B0: Append lazy `working tree: dirty \| clean` when `Some(b)`. |
| `src/memory/guard/local.rs` | Create | B0: Infallible `find_local_guarding_notes` helper (keeps `guard.rs <= 500` LOC). |
| `src/memory/guard.rs` | Modify | B0: Re-export `find_local_guarding_notes`. |
| `src/build.rs` | Modify | B0/B1/B2: Pre-`BEGIN` `source_rev`, ordered B1 pipeline, `carried_errors` `parse_gate`, `&BuildLock` plumbing, `run_full_rebuild_locked`. |
| `src/build/plan.rs` | Modify | B0/B1: `changed_paths` tracking, scoped sanitized hints, Stage 1/2 orchestration (`<= 480` LOC). |
| `src/build/extract.rs` | Modify | B0/B1: Remove `*carried_errors` subtraction (B0); replace `extract_healed` `dirty_closure` loop with interface propagation (B1). |
| `src/db/open.rs` | Modify | B0: `PRAGMA trusted_schema = OFF` + `SQLITE_DBCONFIG_DEFENSIVE = 1` in `open_for_query` & `try_open_index`. |
| `src/db/query_state.rs` | Modify | B0/B1: `FileStat.id` + `old_error_paths`, `probe_old` hardening, remove `dirty_closure`. |
| `bench/build_bench.py` | Create | B0: Reproducible `engram`, `500`-file, and `5,000`-file `p50`/`p95` benchmark harness. |
| `src/extract.rs` | Modify | B1: `FileExtraction.rel` in `for_file`, `#[derive(Clone)]` on `FileExtraction` + 8 nested structs, `has_module_root_exports()`. |
| `src/extract/vocab.rs` | Modify | B1: Derive `Clone` on `CarriedIndex` and `CarriedSymbol`. |
| `src/extract/resolve.rs` | Modify | B1: `FileCtx.rel` + deterministic `file_by_module`; preserve `resolve()` signature (`<= 490` LOC). |
| `src/build/diff.rs` | Create | B1: `ResolvedInterface`, `PreservedIdMap`, `match_stable_ids`, bounded fixed-point propagation (`MAX_PROPAGATION_ROUNDS = 8`). |
| `src/build/write.rs` | Modify | B0/B1/B2: Accept `&prep.source_rev`, split carry-forward + explicit IDs, B2 delta dispatch. |
| `src/db/inserts/carry.rs` | Modify | B1: `carry_forward_prefix` (`_carried_files`/`_carried_syms`), `carry_forward_edges_and_exports`, `_excluded_files` temp-table `load_carried`. |
| `src/db/inserts.rs` | Modify | B1: `insert_files_with_ids`, `insert_symbols_with_ids`, `populate_symbols_fts` `WHERE NOT EXISTS` fix, `pub(crate) write_fts_text`. |
| `src/db/tests.rs` | Modify | B1: Update `load_carried` call (`L134`) + add temp-table test. |
| `src/journal/build_stats.rs` | Create | B1: `BuildJournalStats` (`mode = noop \| delta \| full`, `walk_ms`..`db_ms`). |
| `src/journal/tests.rs` | Create | B1: Extracted unit tests from `src/journal.rs` (keeps `journal.rs <= 460` LOC). |
| `src/journal.rs` | Modify | B1: Wire `BuildJournalStats` + `set_build_stats`. |
| `src/audit/collect.rs` | Modify | B1: Add `Entry.build_mode` and per-mode latency collection. |
| `src/audit/collect/parse.rs` | Modify | B1: Parse and validate `"build".mode`. |
| `src/audit/collect/tests.rs` | Modify | B1: Update `Entry` test literals for `build_mode`. |
| `src/audit/checks/runtime.rs` | Modify | B1: Stratified `noop \| delta \| full` budgets (`min N = 20`). |
| `src/db.rs` | Modify | B2: `BuildLock::uid()`, `fs::copy`, RW `.new` open, `fsync`/`rename` (`<= 475` LOC). |
| `src/db/security.rs` | Modify | B2: RO `sqlite_master` 14-table / 15-index allowlist validator. |
| `src/db/delta.rs` | Create | B2: Pure SQL delta writer (`apply_delta`, `ON CONFLICT(id) DO UPDATE`, FTS5 diff). |
| `schema/index.sql` | Modify | B2: Update comment at L63; keep `SCHEMA_VERSION = 12`. |
| `tests/scripts/write_path_check.sh` | Modify | B2: Separate SQLite-open regex (`src/db.rs` + `src/db/memory_store.rs`) + negative-control probes. |
| `tests/cli/memory_enhancements.rs` | Modify | B0: Update assertions for 5-hint repo-local cap and omission format. |
| `tests/cli/main.rs` | Modify | B1: Register `mod build_incremental_parity;`. |
| `tests/cli/build_incremental_parity.rs` | Create | B0/B1/B2: Parity suite, 200-step seeded fuzzer (`0x5EED_B1B2`), edge-case tests. |
| `tests/mcp/build_telemetry.rs` | Create/Modify | B2: Verify MCP cached handle invalidates after CoW-cloned atomic swap (`tests/mcp/common.rs` `Server`/`rpc`). |

### Test Plan & Verification Commands

- **Canonical Logical-Parity Projection**: `assert_logical_parity(db_inc, db_force)` normalizes surrogate `files.id` / `symbols.id` via `(file_path, qualname, kind, line_start)` and compares sorted tuples across `files` (excluding `id`, `mtime`), `symbols` (excluding `id`, `file_id`), `class_fields`, `edges` (mapped to `(src_qualname, dst_qualname, dst_name, kind, confidence, site_line)`), `unresolved_calls`, `module_exports`, `module_stars`, `symbols_fts` content tokens, and deterministic `meta` counts (`file_count`, `symbol_count`, `edge_count`, `parse_error_count`, `unresolved_callee_count`).
- **Named Tests by Phase**:
  - **Phase B0 (`cargo test --locked --lib && cargo test --locked --test cli memory_enhancements`)**: `read_head_sha_worktree_detached_packed_non_git`, `doctor_working_tree_omitted_on_non_git`, `scoped_local_hints_cap_5_sanitized`, `parse_gate_does_not_double_count_healed_errors`, `probe_old_sets_defensive_and_trusted_schema_off`.
  - **Phase B1 (`cargo test --locked --lib && cargo test --locked --test fixtures && cargo test --locked --test cli build_incremental_parity`)**: `b1_body_signature_line_edit_zero_propagation`, `b1_multihop_mro_class_fields_module_stars_moduleroot_parity`, `b1_match_stable_ids_duplicate_nn_and_mismatch`, `b1_fts5_updates_preserved_symbol_id_le_max_carried`, `b1_load_carried_chunked_and_temp_table_paths`, `b1_dropped_edges_triggers_run_full_rebuild_locked`, `b1_audit_stratified_and_legacy_buckets`, `b1_seeded_200_step_multilang_fuzzer_0x5EED_B1B2` (mutations: body edit, signature edit, return-type edit, rename, add/delete symbol, add/delete file, MRO/`class_fields`/barrel edit, syntax error introduce/fix).
  - **Phase B2 (`cargo test --locked --test cli build_incremental_parity && cargo test --locked --test mcp`)**: `b2_world_writable_nlink_trigger_extra_table_fallback_full`, `b2_apply_delta_orphan_dst_id_triggers_full_rebuild`, `b2_mtime_updates_over_500_chunked`, `b2_delta_threshold_over_quarter_falls_back_full`, `b2_mcp_cached_handle_invalidates_on_cow_atomic_swap`.
- **Pre-Merge Gate (`AGENTS.md` §7 — all must exit `0` with zero warnings)**:
  ```sh
  cargo fmt --all -- --check
  cargo clippy --all-targets -- -D warnings
  cargo test --locked
  bash tests/scripts/allowlist_check.sh Cargo.lock
  bash tests/scripts/write_path_check.sh
  bash tests/scripts/hygiene_check.sh
  ```
