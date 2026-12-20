//! rusqlite layer: schema lifecycle, meta manifest, build lock (flock), the
//! caller-owned build transaction, and the atomic-replacement build policy:
//! `eg build` extracts into `.engram/index.db.new`, then rename(2)s it onto
//! `index.db`. Readers see the old or the new DB, never a missing one.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};

use crate::error::{is_sqlite_corruption, EgError, Result};
use crate::extract::{Confidence, EdgeKind, NewSymbol, SCHEMA_VERSION};

/// Compile-time grammar identity, derived from the Cargo.lock-pinned grammar
/// crate versions by build.rs (R6d A8: a hand-maintained string had already
/// drifted from the lock). The identity gates the fast path.
pub const GRAMMAR_VERSION: &str = env!("ENGRAM_GRAMMAR_VERSION");
/// Extraction revision: older indexes must be re-extracted when capture or
/// resolution rules change. This does not change the table shape.
pub const SIGNATURE_VERSION: &str = "7";
/// Per-symbol metric-rule version (Amendment 19); a mismatch disables the fast path.
pub const METRICS_VERSION: &str = "2";

fn unsafe_lock(path: &Path) -> EgError {
    EgError::Internal(format!("refusing unsafe build lock: {}", path.display()))
}

/// Create or validate a directory, refusing symlinks. `recursive` is for global store.
pub(crate) fn ensure_dir_validated(path: &Path, label: &str, recursive: bool) -> Result<()> {
    reject_symlink(path, label)?;
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_dir() => Err(EgError::Internal(format!(
            "{label} exists but is not a directory: {}",
            path.display()
        ))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let created = if recursive {
                fs::create_dir_all(path)
            } else {
                fs::create_dir(path)
            };
            if let Err(create_err) = created {
                if create_err.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(create_err.into());
                }
            }
            reject_symlink(path, label)?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

/// Create or validate `.engram/`, refusing a symlinked directory.
pub fn ensure_eg_dir(root: &Path) -> Result<PathBuf> {
    let dir = eg_dir(root);
    ensure_dir_validated(&dir, ".engram directory", false)?;
    Ok(dir)
}

fn unexpected_gitignore(marker: &Path) -> EgError {
    EgError::Internal(format!(
        "unexpected .engram/.gitignore content: {}",
        marker.display()
    ))
}

/// Write tool-owned `.engram/.gitignore` (`*`) on first build. Fail-closed on symlinks/non-regular files.
pub fn ensure_eg_gitignore(root: &Path) -> Result<()> {
    let dir = ensure_eg_dir(root)?;
    let marker = dir.join(".gitignore");
    reject_symlink(&marker, ".engram/.gitignore")?;
    match fs::symlink_metadata(&marker) {
        Ok(_) => {
            // An existing marker must still be the tool's own: `read_bounded`
            // rejects non-regular files before any open and caps the read.
            let bytes = crate::walk::read_bounded(&marker)?;
            if bytes != b"*\n" {
                return Err(unexpected_gitignore(&marker));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            publish_gitignore_marker(&dir, &marker)
        }
        Err(e) => Err(e.into()),
    }
}

/// Publish a missing marker atomically: private temp file, then hard-link.
/// A concurrent loser validates the complete marker; no reader can observe a
/// half-written marker. Fail-closed on symlinks, non-regular files, and
/// wrong content.
fn publish_gitignore_marker(dir: &Path, marker: &Path) -> Result<()> {
    let tmp = dir.join(format!(".gitignore.{}.tmp", std::process::id()));
    let write = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut file| file.write_all(b"*\n"));
    if let Err(e) = write {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    let linked = fs::hard_link(&tmp, marker);
    match linked {
        Ok(()) => {
            let _ = fs::remove_file(&tmp);
            Ok(())
        }
        Err(link_err) if link_err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&tmp);
            let bytes = crate::walk::read_bounded(marker)?;
            if bytes == b"*\n" {
                Ok(())
            } else {
                Err(unexpected_gitignore(marker))
            }
        }
        // Filesystems without hard links (rare for a local .engram):
        // fall back to the atomic rename, which replaces the target.
        Err(link_err) if link_err.kind() == std::io::ErrorKind::Unsupported => {
            let renamed = fs::rename(&tmp, marker);
            let _ = fs::remove_file(&tmp);
            renamed.map_err(EgError::from)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e.into())
        }
    }
}

#[cfg(unix)]
pub(crate) fn link_count(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.nlink()
}
#[cfg(not(unix))]
pub(crate) fn link_count(_: &fs::Metadata) -> u64 {
    1
}

/// Exclusive flock over `.engram/build.lock` for the whole build: one POSIX
/// flock identity for builds and (via the same acquire) `doctor --invalidate`.
pub struct BuildLock {
    file: File,
}

impl BuildLock {
    pub fn acquire(root: &Path) -> Result<BuildLock> {
        Self::acquire_with_timeout(root, Duration::ZERO)
    }

    /// Acquire `.engram/build.lock`, polling up to `timeout` on contention.
    pub fn acquire_with_timeout(root: &Path, timeout: Duration) -> Result<BuildLock> {
        let dir = ensure_eg_dir(root)?;
        let lock_path = dir.join("build.lock");
        let deadline = std::time::Instant::now() + timeout;
        let mut file = open_lock_file(&lock_path)?;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    if std::time::Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    // A holder between set_len(0) and writeln! leaves the file
                    // briefly empty; one bounded retry avoids reporting pid 0.
                    let pid = match read_lock_pid(&lock_path) {
                        Some(pid) => pid,
                        None => {
                            std::thread::sleep(Duration::from_millis(5));
                            read_lock_pid(&lock_path).unwrap_or(0)
                        }
                    };
                    return Err(EgError::Locked(pid));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
        // Orphan sidecar cleanup AFTER the lock is held: deleting index.db.new
        // under a running build would destroy its in-progress work.
        let new = db_new_path(root);
        if new.exists() {
            let _ = fs::remove_file(&new);
        }
        file.seek(SeekFrom::Start(0))?;
        file.set_len(0)?;
        writeln!(file, "{} {}", std::process::id(), env!("CARGO_PKG_VERSION"))?;
        Ok(BuildLock { file })
    }
}

/// Open (or create) the lock file, rejecting symlinks and hard links.
fn open_lock_file(lock_path: &Path) -> Result<fs::File> {
    reject_symlink(lock_path, "build lock")?;
    let file = match fs::symlink_metadata(lock_path) {
        // != 1 also rejects nlink == 0 (an unlinked inode): two processes could
        // otherwise each flock a different unlinked inode and both "hold" the
        // build lock.
        Ok(meta) if !meta.is_file() || link_count(&meta) != 1 => {
            return Err(unsafe_lock(lock_path));
        }
        Ok(_) => fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(lock_path)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            match fs::OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .open(lock_path)
            {
                Ok(file) => file,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(lock_path)?,
                Err(e) => return Err(e.into()),
            }
        }
        Err(e) => return Err(e.into()),
    };
    reject_symlink(lock_path, "build lock")?;
    let meta = file.metadata()?;
    if !meta.is_file() || link_count(&meta) != 1 {
        return Err(unsafe_lock(lock_path));
    }
    Ok(file)
}

impl Drop for BuildLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Fresh DB at `.engram/index.db.new` with tables, FTS, and user_version
/// stamped; secondary indexes are created after the bulk insert so each index
/// is sorted once instead of maintained per row.
pub fn create_fresh(root: &Path) -> Result<Connection> {
    reject_tracked_eg_dir(root)?;
    ensure_eg_gitignore(root)?;
    let path = db_new_path(root);
    let _ = fs::remove_file(&path);
    reject_symlink(&path, "index.db.new")?;
    let conn = Connection::open(&path)?;
    // Build-only pragmas (A2): `.new` is disposable until publish_new_index
    // renames it, so this connection drops the rollback journal and per-commit
    // fsyncs; publish_new_index fsyncs the finished file before the rename.
    conn.execute_batch(
        "PRAGMA journal_mode = OFF;
         PRAGMA synchronous = OFF;
         PRAGMA locking_mode = EXCLUSIVE;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32768;",
    )?;
    conn.execute_batch(include_str!("../schema/index.sql"))?;
    // The version contract lives here alone: schema.sql declares no PRAGMA,
    // and this pragma_update stamps the compiled SCHEMA_VERSION.
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(conn)
}

/// Fsync the finished `.new` index and atomically publish it onto `index.db`.
/// The build connection must already be closed (SQLite flushes its pager on
/// close). A crash before the rename leaves only a disposable `.new`; the next
/// build's lock holder removes it, and the previous `index.db` stays readable.
pub fn publish_new_index(root: &Path) -> Result<()> {
    let new = db_new_path(root);
    // Write permission is required for FlushFileBuffers on Windows
    // (ERROR_ACCESS_DENIED on a read-only handle); POSIX is unaffected and
    // the published index stays immutable after the rename.
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&new)?
        .sync_all()?;
    fs::rename(&new, db_path(root))?;
    // Remove any stale SQLite sidecars left behind by a crashed RW session
    // (such as upsert_symbol_embeddings) so they never replay onto the new DB.
    let published = db_path(root);
    for suffix in ["-journal", "-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", published.display()));
        if fs::symlink_metadata(&sidecar).is_ok_and(|m| !m.file_type().is_symlink()) {
            let _ = fs::remove_file(&sidecar);
        }
    }
    // Best-effort directory fsync: makes the rename durable. If it fails, a
    // crash can revert to the previous index, never expose a missing one.
    if let Ok(dir) = File::open(eg_dir(root)) {
        let _ = dir.sync_all();
    }
    Ok(())
}

mod types;
pub use types::{UpsertEmbeddingsOutcome, VerifiedEmbeddingRow};

fn open_embeddings_rw(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    open::harden_connection(&conn)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

/// Lazily persist symbol embeddings into an existing `.engram/index.db` under
/// `BuildLock` and snapshot verification (`BUILT_AT`).
pub fn upsert_symbol_embeddings(
    root: &Path,
    expected_built_at: Option<&str>,
    rows: &[VerifiedEmbeddingRow],
) -> Result<UpsertEmbeddingsOutcome> {
    if rows.is_empty() {
        return Ok(UpsertEmbeddingsOutcome::Written(0));
    }
    reject_tracked_eg_dir(root)?;
    reject_symlink(&eg_dir(root), ".engram directory")?;
    let path = db_path(root);
    reject_symlink(&path, "index.db")?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
        reject_symlink(&sidecar, "index sidecar")?;
    }
    let _lock = match BuildLock::acquire(root) {
        Ok(lock) => lock,
        Err(EgError::Locked(_)) => return Ok(UpsertEmbeddingsOutcome::LockBusy),
        Err(err) => return Err(err),
    };
    let mut conn = open_embeddings_rw(&path)?;
    check_schema_version(&conn)?;
    if let Some(expected) = expected_built_at {
        if meta_get(&conn, meta_keys::BUILT_AT).as_deref() != Some(expected) {
            return Ok(UpsertEmbeddingsOutcome::StaleSnapshot);
        }
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let valid_rows = inserts::filter_matching_symbol_rows(&tx, rows)?;
    let count = valid_rows.len();
    inserts::insert_symbol_embeddings(&tx, &valid_rows)?;
    tx.commit()?;
    if count > 0 {
        evict_mcp_cache(Some(root));
    }
    Ok(UpsertEmbeddingsOutcome::Written(count))
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::fs;
    use std::path::{Path, PathBuf};
    pub(crate) fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eg-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    pub(crate) fn write_file(path: impl AsRef<Path>, bytes: &[u8]) -> std::io::Result<()> {
        fs::write(path, bytes)
    }
    pub(crate) fn unlink_file(path: impl AsRef<Path>) -> std::io::Result<()> {
        fs::remove_file(path)
    }
    pub(crate) fn stripped_git() -> std::process::Command {
        crate::repo::clean_git_command(None, &[])
    }
    pub(crate) fn make_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
        fs::create_dir_all(path)
    }
    #[cfg(unix)]
    pub(crate) fn make_symlink(
        target: impl AsRef<Path>,
        link: impl AsRef<Path>,
    ) -> std::io::Result<()> {
        std::os::unix::fs::symlink(target, link)
    }
    pub(crate) fn remove_tree(path: impl AsRef<Path>) {
        let _ = fs::remove_dir_all(path);
    }
}

#[cfg(test)]
pub(crate) use test_support::temp_root;

/// Archive a corrupt or older-schema `memory.db` to `memory.db.bak.<epoch>`
/// (preserving `-wal`/`-shm` sidecars) and initialize a fresh store.
pub fn archive_and_reinit_memory_db(path: &Path) -> Result<PathBuf> {
    reject_symlink(path, "memory.db")?;
    let parent = path
        .parent()
        .ok_or_else(|| EgError::Internal("memory.db has no parent".into()))?;
    reject_symlink(parent, "memory directory")?;
    let epoch = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let base = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("memory.db");
    let mut backup = parent.join(format!("{base}.bak.{epoch}"));
    for seq in 1u32.. {
        if !backup.exists() {
            break;
        }
        backup = parent.join(format!("{base}.bak.{epoch}.{seq}"));
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
        if fs::symlink_metadata(&sidecar).is_ok() {
            reject_symlink(&sidecar, "memory sidecar")?;
        }
    }
    fs::rename(path, &backup)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
        if fs::symlink_metadata(&sidecar).is_ok() {
            reject_symlink(&sidecar, "memory sidecar")?;
            let sidecar_bak = PathBuf::from(format!("{}{suffix}", backup.display()));
            if fs::rename(&sidecar, &sidecar_bak).is_err() {
                let _ = fs::remove_file(&sidecar);
            }
        }
    }
    memory_store::init_fresh_memory_db(path)?;
    Ok(backup)
}

/// Atomically publish a freshly initialized temporary `memory.db` into `path`
/// only when no competing creator beat us to it. Lives in top-level `db.rs` to
/// keep filesystem rename/remove primitives strictly confined.
pub(crate) fn publish_init_memory_db(tmp: &Path, path: &Path) -> Result<()> {
    match fs::hard_link(tmp, path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Clean up a temporary `memory.db` init file and any SQLite sidecars.
pub(crate) fn cleanup_init_memory_db(tmp: &Path) {
    let _ = fs::remove_file(tmp);
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(PathBuf::from(format!("{}{suffix}", tmp.display())));
    }
}

mod git_index;
mod inserts;
mod inserts_batch;
#[cfg(feature = "judge")]
mod memory_embed;
mod memory_query;
mod memory_store;
#[cfg(test)]
mod memory_tests;
mod memory_write;
mod meta;
mod open;
mod paths;
mod query_state;
mod security;
mod sql;

pub(crate) use git_index::{index_file_path, read_dirc_entries, DircEntry};
pub use inserts::SymbolEmbeddingRow;
pub(crate) use inserts::*;
pub use inserts_batch::insert_symbols;
#[cfg(feature = "judge")]
pub(crate) use memory_embed::*;
pub(crate) use memory_query::*;
pub(crate) use memory_store::{map_memory_err, *};
pub(crate) use memory_write::*;
pub(crate) use meta::*;
pub use open::{
    check_schema_version, evict_mcp_cache, open_cached_for_mcp, open_for_query, try_open_index,
    CachedConnection, IndexOpenError,
};
pub(crate) use open::{
    current_index_stamp, evict_mcp_mem_cache, mcp_cache_epoch, open_cached_global_memory,
    open_cached_local_memory, open_readonly_hardened, CachedMemConnection, McpIndexStamp,
};
pub(crate) use paths::file_size;
pub use paths::{db_new_path, db_path, eg_dir};
pub(crate) use query_state::*;
pub(crate) use security::*;
pub(crate) use sql::*;

#[cfg(test)]
mod embedding_tests;
