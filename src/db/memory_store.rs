//! Durable memory store paths and open gates: structure manifest checks,
//! version gating, corruption mapping, and local/global connection helpers.

use super::*;

/// Compiled memory schema version; gates `.engram/memory.db` (strict v7).
pub const MEMORY_SCHEMA_VERSION: i32 = 7;
const MEMORY_BUSY_TIMEOUT_MS: u64 = 5000;
const MEMORY_RESTORE_HINT: &str =
    "restore from an eg mem export backup or remove .engram/memory.db";

/// Resolve which repository root owns `.engram/memory.db`: a linked git
/// worktree shares the main repository's memory store unless the worktree
/// already carries an isolated `.engram/memory.db` of its own.
pub fn memory_store_root(root: &Path) -> PathBuf {
    if eg_dir(root).join("memory.db").exists() {
        return root.to_path_buf();
    }
    crate::repo::worktree_main_root(root).unwrap_or_else(|| root.to_path_buf())
}

pub fn memory_db_path(root: &Path) -> PathBuf {
    eg_dir(&memory_store_root(root)).join("memory.db")
}

/// Map a rusqlite failure to the memory error contract: corruption -> exit 3,
/// busy after the timeout -> exit 4, everything else internal (exit 6).
pub(crate) fn map_memory_err(e: rusqlite::Error) -> EgError {
    map_memory_err_at(None, e)
}

pub(crate) fn map_memory_err_at(path: Option<&Path>, e: rusqlite::Error) -> EgError {
    if let rusqlite::Error::SqliteFailure(ffi, _) = &e {
        if is_sqlite_corruption(&e) {
            return EgError::CorruptMemory {
                detail: format!("memory.db failed integrity check — {MEMORY_RESTORE_HINT}"),
                path: path.map(Path::to_path_buf),
            };
        }
        // Both lock errors are the documented "retry" outcome (exit 4):
        // SQLITE_BUSY means another writer holds the lock, SQLITE_LOCKED
        // means the connection hit an internal lock conflict. Mapping only
        // BUSY leaked the second shape as an internal error (exit 6).
        if matches!(
            ffi.code,
            rusqlite::ffi::ErrorCode::DatabaseBusy | rusqlite::ffi::ErrorCode::DatabaseLocked
        ) {
            return EgError::MemoryLocked;
        }
    }
    EgError::Internal(format!("memory database error: {e}"))
}

pub(crate) fn check_memory_version(conn: &Connection, path: &Path) -> Result<()> {
    let have: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| map_memory_err_at(Some(path), e))?;
    if have != MEMORY_SCHEMA_VERSION {
        return Err(EgError::MemorySchema {
            detail: format!(
                "memory.db schema v{have} does not match expected v{MEMORY_SCHEMA_VERSION} — {MEMORY_RESTORE_HINT}"
            ),
            have,
            want: MEMORY_SCHEMA_VERSION,
            path: Some(path.to_path_buf()),
        });
    }
    Ok(())
}

fn memory_pragmas(conn: &Connection, path: &Path, read_only: bool) -> Result<()> {
    conn.busy_timeout(std::time::Duration::from_millis(MEMORY_BUSY_TIMEOUT_MS))
        .map_err(|e| map_memory_err_at(Some(path), e))?;
    conn.execute_batch("PRAGMA temp_store = MEMORY; PRAGMA cache_size = -16384;")
        .map_err(|e| map_memory_err_at(Some(path), e))?;
    if !read_only {
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap_or_default();
        if !mode.eq_ignore_ascii_case("wal") {
            conn.execute_batch("PRAGMA journal_mode = WAL;")
                .map_err(|e| map_memory_err_at(Some(path), e))?;
        }
        conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")
            .map_err(|e| map_memory_err_at(Some(path), e))?;
    }
    Ok(())
}
fn resolve_default_home_eg_dir() -> Result<PathBuf> {
    Ok(PathBuf::from(home_dir()?).join(".engram"))
}

/// Directory for the cross-project global memory store.
/// Reads `$ENGRAM_GLOBAL_DIR`, else `$HOME/.engram` or `%USERPROFILE%/.engram`.
/// Refuses symlinks.
pub fn global_eg_dir() -> Result<PathBuf> {
    let path = match env_non_empty(&["ENGRAM_GLOBAL_DIR"]) {
        Some(val) => PathBuf::from(val),
        None => resolve_default_home_eg_dir()?,
    };
    reject_symlink(&path, "global .engram directory")?;
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.is_dir() {
            return Err(EgError::Internal(format!(
                "global .engram exists but is not a directory: {}",
                path.display()
            )));
        }
    }
    Ok(path)
}

pub(crate) fn env_non_empty(keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
}
pub fn global_dir_overridden() -> bool {
    env_non_empty(&["ENGRAM_GLOBAL_DIR"]).is_some()
}
fn home_dir() -> Result<String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map_err(|_| {
            EgError::Internal(
                "could not determine home directory (HOME/USERPROFILE unset)".to_string(),
            )
        })
}
pub fn global_memory_db_path() -> Result<PathBuf> {
    Ok(global_eg_dir()?.join("memory.db"))
}
pub fn global_usage_log_path() -> Result<PathBuf> {
    Ok(global_eg_dir()?.join("usage.log"))
}
fn global_memory_store_path() -> Result<PathBuf> {
    let path = global_memory_db_path()?;
    reject_symlink(&path, "global memory.db")?;
    Ok(path)
}
pub(crate) fn no_global_memory_error(path: &Path) -> EgError {
    EgError::NoMemory(format!(
        "no {} — write with eg mem write --global",
        path.display()
    ))
}

/// Open the memory store for writing, creating `.engram/memory.db` when
/// absent. An existing store must match `MEMORY_SCHEMA_VERSION` strictly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreLocation<'a> {
    Local(&'a Path),
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreMode {
    Query,
    Mutation,
    Store,
}

/// Unified memory store connection gate: handles local (repo-level) and global
/// stores across Query, Mutation, and Store modes.
pub fn open_memory(loc: StoreLocation<'_>, mode: StoreMode) -> Result<Connection> {
    match loc {
        StoreLocation::Local(root) => match mode {
            StoreMode::Query => {
                let (store_root, path) = memory_store_path(root)?;
                open_memory_query_path(&path, || no_memory_error(&store_root))
            }
            StoreMode::Mutation => {
                let (store_root, path) = memory_store_path(root)?;
                open_memory_conn_path(&path, false, || no_memory_error(&store_root))
            }
            StoreMode::Store => {
                let (store_root, path) = memory_store_path(root)?;
                if !path.exists() {
                    ensure_eg_gitignore(&store_root)?;
                }
                open_memory_conn_path(&path, true, || no_memory_error(&store_root))
            }
        },
        StoreLocation::Global => match mode {
            StoreMode::Query => {
                let path = global_memory_store_path()?;
                open_memory_query_path(&path, || no_global_memory_error(&path))
            }
            StoreMode::Mutation => {
                let path = global_memory_store_path()?;
                open_memory_conn_path(&path, false, || no_global_memory_error(&path))
            }
            StoreMode::Store => {
                let dir = global_eg_dir()?;
                crate::db::ensure_global_dir(&dir)?;
                let path = global_memory_store_path()?;
                open_memory_conn_path(&path, true, || no_global_memory_error(&path))
            }
        },
    }
}

#[cfg(test)]
pub fn open_memory_store(root: &Path) -> Result<Connection> {
    open_memory(StoreLocation::Local(root), StoreMode::Store)
}

fn memory_store_path(root: &Path) -> Result<(PathBuf, PathBuf)> {
    let store_root = memory_store_root(root);
    reject_symlink(&eg_dir(&store_root), ".engram directory")?;
    let path = eg_dir(&store_root).join("memory.db");
    reject_symlink(&path, "memory.db")?;
    // Only an existing store can carry planted notes, and the provenance probe
    // costs a `git` spawn: an absent store is created fresh by the write path.
    if path.exists() {
        crate::db::reject_tracked_eg_dir(&store_root)?;
    }
    Ok((store_root, path))
}

pub fn no_memory_error(root: &Path) -> EgError {
    EgError::NoMemory(format!(
        "no .engram/memory.db under {} — write with eg mem write",
        root.display()
    ))
}

fn check_memory_sidecars(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = std::path::PathBuf::from(format!("{}{suffix}", path.display()));
        crate::db::reject_symlink(&sidecar, "memory sidecar")?;
    }
    Ok(())
}

fn check_existing_memory_size(path: &Path) -> Result<()> {
    let meta =
        fs::symlink_metadata(path).map_err(|e| EgError::Internal(format!("io error: {e}")))?;
    if !meta.is_file() || meta.len() < 100 {
        return Err(EgError::CorruptMemory {
            path: Some(path.to_path_buf()),
            detail: "memory.db failed integrity check".to_string(),
        });
    }
    Ok(())
}

fn open_memory_conn_path(
    path: &Path,
    create: bool,
    missing_err: impl FnOnce() -> EgError,
) -> Result<Connection> {
    crate::db::security::reject_symlink(path, "memory.db")?;
    check_memory_sidecars(path)?;
    let existed = path.exists();
    if !existed && !create {
        return Err(missing_err());
    }
    if existed {
        check_existing_memory_size(path)?;
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|e| map_memory_err_at(Some(path), e))?;
        crate::db::open::harden_connection(&conn)?;
        memory_pragmas(&conn, path, false)?;
        let version: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| map_memory_err_at(Some(path), e))?;
        if version == 0 {
            return Err(EgError::CorruptMemory {
                path: Some(path.to_path_buf()),
                detail: "memory.db failed integrity check".to_string(),
            });
        }
        check_memory_version(&conn, path)?;
        let _ = crate::db::harden_mode(path, 0o600);
        return Ok(conn);
    }
    // Atomic initialization: build schema + stamp user_version into a sibling
    // temp DB before renaming into place so concurrent readers never observe
    // user_version == 0 on a live memory.db.
    init_fresh_memory_db(path)?;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| map_memory_err_at(Some(path), e))?;
    crate::db::open::harden_connection(&conn)?;
    memory_pragmas(&conn, path, false)?;
    check_memory_version(&conn, path)?;
    Ok(conn)
}

/// Initialize a brand-new `memory.db` at `MEMORY_SCHEMA_VERSION` atomically.
pub(super) fn init_fresh_memory_db(path: &Path) -> Result<()> {
    crate::db::security::reject_symlink(path, "memory.db")?;
    check_memory_sidecars(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| EgError::Internal("memory.db has no parent".into()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("memory.db");
    let tmp = parent.join(format!(
        ".{name}.init.{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let res = (|| -> Result<()> {
        let conn = Connection::open_with_flags(
            &tmp,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
        .map_err(|e| map_memory_err_at(Some(path), e))?;
        crate::db::open::harden_connection(&conn)?;
        memory_pragmas(&conn, &tmp, false)?;
        create_memory_schema(&conn)?;
        check_memory_version(&conn, &tmp)?;
        // Switch back from WAL cleanly so no dangling temp -wal/-shm survive rename.
        let _ = conn.execute_batch("PRAGMA journal_mode = DELETE;");
        drop(conn);
        let _ = crate::db::harden_mode(&tmp, 0o600);
        // Only publish if no competing creator already placed a valid DB there.
        crate::db::publish_init_memory_db(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() || tmp.exists() {
        crate::db::cleanup_init_memory_db(&tmp);
    }
    res
}

/// Create the memory schema under SQLite's write lock.
fn create_memory_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(map_memory_err)?;
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(map_memory_err)?;
    if version == 0 {
        match conn.execute_batch(include_str!("../../schema/memory.sql")) {
            Ok(()) => {
                conn.pragma_update(None, "user_version", MEMORY_SCHEMA_VERSION)
                    .map_err(map_memory_err)?;
                conn.execute_batch("COMMIT").map_err(map_memory_err)?;
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                if !is_already_exists(&e) {
                    return Err(map_memory_err(e));
                }
            }
        }
    } else {
        conn.execute_batch("COMMIT").map_err(map_memory_err)?;
    }
    Ok(())
}

fn open_memory_query_path(
    path: &Path,
    missing_err: impl FnOnce() -> EgError,
) -> Result<Connection> {
    crate::db::security::reject_symlink(path, "memory.db")?;
    check_memory_sidecars(path)?;
    if !path.exists() {
        return Err(missing_err());
    }
    check_existing_memory_size(path)?;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| map_memory_err_at(Some(path), e))?;
    crate::db::open::harden_connection(&conn)?;
    memory_pragmas(&conn, path, true)?;
    check_memory_version(&conn, path)?;
    Ok(conn)
}

/// Open the memory store read-only for the read commands. Missing -> exit 1
/// (no-memory), corrupt -> exit 3, skew -> exit 5 — the shared gate chain.
pub fn open_memory_query(root: &Path) -> Result<Connection> {
    open_memory(StoreLocation::Local(root), StoreMode::Query)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_mode_concurrent_with_writer_does_not_lock() {
        let root = temp_root("mem-concurrent-rw");
        {
            let mut conn = open_memory_store(&root).unwrap();
            let now = unix_now();
            memory_write(
                &mut conn,
                &MemNoteInput {
                    key: "seed-note",
                    kind: "fact",
                    tags: "concurrency",
                    refs: "",
                    ref_records: &[],
                    session: "",
                    body: "initial seeded body for concurrent read write test",
                    source: "cli",
                    created_at: None,
                    updated_at: None,
                    initial_rev: None,
                },
                now,
            )
            .unwrap();
        }

        let root_w = root.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..40 {
                let mut conn =
                    open_memory(StoreLocation::Local(&root_w), StoreMode::Store).unwrap();
                let key = format!("w-{i}");
                let body = format!("concurrent write payload number {i}");
                memory_write(
                    &mut conn,
                    &MemNoteInput {
                        key: &key,
                        kind: "fact",
                        tags: "concurrency",
                        refs: "",
                        ref_records: &[],
                        session: "",
                        body: &body,
                        source: "cli",
                        created_at: None,
                        updated_at: None,
                        initial_rev: None,
                    },
                    unix_now(),
                )
                .unwrap();
            }
        });

        let root_r = root.clone();
        let reader = std::thread::spawn(move || {
            for _ in 0..60 {
                let conn = open_memory(StoreLocation::Local(&root_r), StoreMode::Query).unwrap();
                let hits = memory_fts_candidates(&conn, "concurrent", None, 20).unwrap();
                assert!(!hits.is_empty());
            }
        });

        writer.join().unwrap();
        reader.join().unwrap();
        super::test_support::remove_tree(&root);
    }
}
