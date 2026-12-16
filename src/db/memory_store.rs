//! Durable memory store paths and open gates: structure manifest checks,
//! version gating, corruption mapping, and local/global connection helpers.

use super::*;

/// Compiled memory schema version; gates `.engram/memory.db` (strict v5).
pub const MEMORY_SCHEMA_VERSION: i32 = 5;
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
    if let rusqlite::Error::SqliteFailure(ffi, _) = &e {
        if is_sqlite_corruption(&e) {
            return EgError::CorruptMemory(format!(
                "memory.db failed integrity check — {MEMORY_RESTORE_HINT}"
            ));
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

pub(crate) fn check_memory_version(conn: &Connection) -> Result<()> {
    let have: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(map_memory_err)?;
    if have != MEMORY_SCHEMA_VERSION {
        return Err(EgError::MemorySchema {
            detail: format!(
                "memory.db schema v{have} does not match expected v{MEMORY_SCHEMA_VERSION} — {MEMORY_RESTORE_HINT}"
            ),
        });
    }
    Ok(())
}

fn memory_pragmas(conn: &Connection, read_only: bool) -> Result<()> {
    conn.busy_timeout(std::time::Duration::from_millis(MEMORY_BUSY_TIMEOUT_MS))
        .map_err(map_memory_err)?;
    conn.execute_batch("PRAGMA temp_store = MEMORY; PRAGMA cache_size = -16384;")
        .map_err(map_memory_err)?;
    if !read_only {
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap_or_default();
        if !mode.eq_ignore_ascii_case("wal") {
            conn.execute_batch("PRAGMA journal_mode = WAL;")
                .map_err(map_memory_err)?;
        }
        conn.execute_batch("PRAGMA synchronous = NORMAL;")
            .map_err(map_memory_err)?;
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
fn no_global_memory_error(path: &Path) -> EgError {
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

#[cfg(test)]
pub fn open_global_memory_store() -> Result<Connection> {
    open_memory(StoreLocation::Global, StoreMode::Store)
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

fn open_memory_conn_path(
    path: &Path,
    create: bool,
    missing_err: impl FnOnce() -> EgError,
) -> Result<Connection> {
    let existed = path.exists();
    if !existed && !create {
        return Err(missing_err());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )
    .map_err(map_memory_err)?;
    memory_pragmas(&conn, false)?;
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(map_memory_err)?;
    if version == 0 {
        create_memory_schema(&conn)?;
    }
    check_memory_version(&conn)?;
    // Owner-only mode: notes are private primary data.
    let _ = crate::db::harden_mode(path, 0o600);
    Ok(conn)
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
    if !path.exists() {
        return Err(missing_err());
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(map_memory_err)?;
    memory_pragmas(&conn, true)?;
    check_memory_version(&conn)?;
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
                    scope: "durable",
                    session: "",
                    body: "initial seeded body for concurrent read write test",
                    source: "cli",
                    expires_at: 0,
                    created_at: None,
                    supersedes: None,
                    touch: false,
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
                        scope: "durable",
                        session: "",
                        body: &body,
                        source: "cli",
                        expires_at: 0,
                        created_at: None,
                        supersedes: None,
                        touch: false,
                    },
                    unix_now(),
                )
                .unwrap();
            }
        });

        let root_r = root.clone();
        let reader = std::thread::spawn(move || {
            let win = crate::memory::TimeWindow::default();
            for _ in 0..60 {
                let conn = open_memory(StoreLocation::Local(&root_r), StoreMode::Query).unwrap();
                let hits =
                    memory_fts_candidates(&conn, "concurrent", &win, unix_now(), 20).unwrap();
                assert!(!hits.is_empty());
            }
        });

        writer.join().unwrap();
        reader.join().unwrap();
        super::test_support::remove_tree(&root);
    }
}
