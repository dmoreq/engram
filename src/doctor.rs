//! `eg doctor`: 3 AM diagnosability — integrity, versions, parse coverage,
//! stale ratio, orphan `.engram/` files, lock leftovers, DB size vs target (CUJ3).

use std::path::Path;

use rusqlite::Connection;

use crate::db;
use crate::error::Result;

pub fn invalidate(root: &Path) -> Result<Vec<String>> {
    // Refuse tracked `.engram` state before mutating anything: the reset must
    // not delete committed files, exactly like the build path's provenance
    // gate.
    db::reject_tracked_eg_dir(root)?;
    // Serialize with builds through the same `.engram/build.lock` flock a build
    // holds, so an invalidate cannot start while a build is running.
    let lock = db::BuildLock::acquire(root)?;
    let dir = db::eg_dir(root);
    db::reject_symlink(&dir, ".engram directory")?;
    if dir.exists() {
        // Companion-design disposition (memory retrieval design, Risks):
        // memory.db is primary data, not a rebuildable index, so the reset
        // keeps every memory.db* file (the store plus any crash-recovery
        // sidecar — deleting a live -journal would corrupt the store) and
        // removes the derived index, journals, and orphans.
        if clear_eg_dir(&dir, |name| name.starts_with("memory.db"))? {
            return Ok(vec![format!(
                "eg: reset {} (kept primary memory.db)",
                dir.display()
            )]);
        }
        // Nothing primary survived: the whole-directory contract holds. Drop
        // the guard first, then remove the lock file and the empty directory
        // so the lock is never unlinked while still held.
        drop(lock);
        let _ = std::fs::remove_file(dir.join("build.lock"));
        return Ok(vec![match std::fs::remove_dir(&dir) {
            Ok(()) => format!("eg: removed {}", dir.display()),
            Err(_) => format!("eg: reset {}", dir.display()),
        }]);
    }
    Ok(vec![format!("eg: no {} present", dir.display())])
}

/// Remove every entry of `.engram/` the `keep` predicate does not protect, and
/// report whether any entry was kept. `build.lock` is always skipped: never
/// unlink the lock the caller holds while the directory survives, or a
/// concurrent build would open a fresh inode and acquire it immediately,
/// defeating the serialization the caller's guard exists to provide.
fn clear_eg_dir(dir: &Path, keep: impl Fn(&str) -> bool) -> Result<bool> {
    let mut kept_any = false;
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if keep(&name) {
            kept_any = true;
            continue;
        }
        // Never unlink the lock the caller holds while the directory
        // survives: a concurrent build would open a fresh inode and acquire
        // it immediately, defeating the serialization the caller's guard
        // exists to provide.
        if name == "build.lock" {
            continue;
        }
        let path = entry.path();
        // Match on the link itself: a symlink is unlinked, never followed into
        // a directory tree outside the confinement root.
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path)?,
            Ok(_) => std::fs::remove_file(&path)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(kept_any)
}

pub fn report(root: &Path) -> Result<Vec<String>> {
    let conn = db::open_for_query(root)?;
    let snap = snapshot_from_conn(&conn, root)?;
    let mut out = vec![format!("eg: doctor report for {}", root.display())];

    out.push(format!("  integrity: {}", snap.integrity));
    out.push(format!("  schema version: {}", snap.schema_version));
    for (label, value) in [
        ("eg version", &snap.engram_version),
        ("grammar version", &snap.grammar_version),
        ("built at", &snap.built_at),
        ("source rev", &snap.source_rev),
    ] {
        out.push(format!(
            "  {label}: {}",
            value.clone().unwrap_or_else(|| "<missing>".into())
        ));
    }
    out.push(format!(
        "  parse coverage: {}/{} files with errors ({:.1}%)",
        snap.parse_errors,
        snap.files,
        snap.parse_error_rate * 100.0
    ));
    // Working-tree state moved off the build path: probe it here, lazily, and
    // omit the line when git cannot answer (a non-repository root).
    if let Some(dirty) = db::source_dirty(root) {
        out.push(format!(
            "  working tree: {}",
            if dirty { "dirty" } else { "clean" }
        ));
    }
    out.push(format!(
        "  stale ratio: {:.1}% of indexed files changed on disk",
        snap.stale_ratio * 100.0
    ));

    report_orphans(root, &mut out);

    let local_log = crate::journal::usage_log_path(root);
    let _ = crate::journal::prune_stale_entries_all(&local_log);
    if let Ok(global_log) = db::global_usage_log_path() {
        let _ = crate::journal::prune_stale_entries_all(&global_log);
    }

    out.push(format!(
        "  db size: {} bytes (target < 52428800)",
        snap.db_bytes
    ));

    out.push(memory_report_line(root));

    Ok(out)
}

/// Read-only index facts shared by `eg doctor` and `eg audit`. No pruning,
/// no writes, no cache: the caller owns the connection lifetime.
pub struct IndexSnapshot {
    pub integrity: String,
    pub schema_version: i32,
    pub engram_version: Option<String>,
    pub grammar_version: Option<String>,
    pub built_at: Option<String>,
    pub source_rev: Option<String>,
    pub files: i64,
    pub symbols: i64,
    pub parse_errors: i64,
    pub parse_error_rate: f64,
    pub stale_ratio: f64,
    pub db_bytes: u64,
}

pub fn snapshot(root: &Path) -> Result<IndexSnapshot> {
    let conn = db::open_for_query(root)?;
    snapshot_from_conn(&conn, root)
}

pub(crate) fn snapshot_from_conn(conn: &Connection, root: &Path) -> Result<IndexSnapshot> {
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    let schema_version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let meta = |key: &str| db::meta_get(conn, key);
    let (files, symbols, parse_errors): (i64, i64, i64) = conn.query_row(
        "SELECT COUNT(*), (SELECT COUNT(*) FROM symbols), COALESCE(SUM(parse_status != 'ok'), 0) FROM files",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let parse_error_rate = if files > 0 {
        parse_errors as f64 / files as f64
    } else {
        0.0
    };
    Ok(IndexSnapshot {
        integrity,
        schema_version,
        engram_version: meta(db::meta_keys::ENGRAM_VERSION),
        grammar_version: meta(db::meta_keys::GRAMMAR_VERSION),
        built_at: meta(db::meta_keys::BUILT_AT),
        source_rev: meta(db::meta_keys::SOURCE_REV),
        files,
        symbols,
        parse_errors,
        parse_error_rate,
        stale_ratio: stale_ratio(conn, root)?,
        db_bytes: db::file_size(&db::db_path(root)),
    })
}

/// One read-only line about the project-memory store: presence, integrity,
/// current note count, size. Best-effort by contract — a missing, skewed, or
/// corrupt store is reported as a line, never an abort of the index report.
fn memory_report_line(root: &Path) -> String {
    let path = db::memory_db_path(root);
    if !path.exists() {
        return "  memory: absent (eg mem write creates it)".to_string();
    }
    let size = db::file_size(&path);
    // Fold the open and integrity-check failures into one Err arm so the
    // UNREADABLE line has a single construction site.
    let line = db::open_memory_query(root).and_then(|conn| -> Result<String> {
        let integrity: String =
            conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))?;
        if integrity != "ok" {
            return Ok(format!(
                "  memory: integrity_check: {integrity} ({size} bytes)"
            ));
        }
        let notes: i64 = db::durable_note_count(&conn).unwrap_or(0);
        let expired: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM memories WHERE expires_at > 0 AND expires_at <= ?1",
                [db::unix_now()],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let base = format!("  memory: integrity ok, {notes} notes, {size} bytes");
        if expired > 0 {
            return Ok(format!(
                "{base}; {expired} expired notes pending gc (run eg mem gc)"
            ));
        }
        Ok(base)
    });
    match line {
        Ok(line) => line,
        Err(e) => format!("  memory: UNREADABLE ({e}) ({size} bytes)"),
    }
}

fn stale_ratio(conn: &Connection, root: &Path) -> Result<f64> {
    Ok(stale_ratio_bounded(conn, root, None)?.unwrap_or(0.0))
}

/// Compute the fraction of indexed files that changed on disk using a single
/// `files` scan. Returns `Ok(None)` when `max_files` is exceeded.
pub(crate) fn stale_ratio_bounded(
    conn: &Connection,
    root: &Path,
    max_files: Option<usize>,
) -> Result<Option<f64>> {
    let mut stmt = conn.prepare("SELECT path, mtime, size, content_hash FROM files")?;
    let rows = stmt
        .query_map(rusqlite::params![], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(Some(0.0));
    }
    if max_files.is_some_and(|cap| rows.len() > cap) {
        return Ok(None);
    }
    let changed = rows
        .iter()
        .filter(|(rel, stored_mtime, stored_size, stored_hash)| {
            row_changed(root, rel, *stored_mtime, *stored_size, *stored_hash)
        })
        .count();
    Ok(Some(changed as f64 / rows.len() as f64))
}

fn row_changed(
    root: &Path,
    rel: &str,
    stored_mtime: i64,
    stored_size: i64,
    stored_hash: i64,
) -> bool {
    let safe = !rel.is_empty()
        && !rel.contains('\\')
        && !Path::new(rel).is_absolute()
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !safe {
        return true;
    }
    let abs = root.join(rel);
    let Ok(meta) = std::fs::symlink_metadata(&abs) else {
        return true;
    };
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() != stored_size as u64 {
        return true;
    }
    let Some(mtime) = db::metadata_mtime(&meta) else {
        return true;
    };
    if mtime != stored_mtime {
        let Ok(bytes) = crate::walk::read_bounded(&abs) else {
            return true;
        };
        return crate::hash::fnv1a64(&bytes) as i64 != stored_hash;
    }
    false
}

/// Probe `.engram/build.lock` without acquiring it: read-only observers
/// (`eg doctor`, `eg audit`) use this to detect an active build.
pub(crate) fn build_lock_held(root: &Path) -> bool {
    let lock = db::eg_dir(root).join("build.lock");
    if !std::fs::symlink_metadata(&lock).is_ok_and(|m| m.is_file()) {
        return false;
    }
    match std::fs::File::open(&lock) {
        Ok(file) => matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
        Err(_) => false,
    }
}

fn report_orphans(root: &Path, out: &mut Vec<String>) {
    let dir = db::eg_dir(root);
    let new = db::db_new_path(root);
    if new.exists() {
        out.push(format!(
            "  orphan: {} (leftover build — rerun eg build or delete)",
            new.display()
        ));
    }
    let lock = dir.join("build.lock");
    // A leftover lock file after a completed build is normal: the advisory
    // flock is released on drop. Only a lock another process still holds is
    // actionable, so probe it instead of testing path existence.
    if build_lock_held(root) {
        out.push(format!(
            "  lock file: {} held by a running build",
            lock.display()
        ));
    }
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with("-journal") || name.ends_with("-wal") || name.ends_with("-shm") {
            out.push(format!("  orphan sidecar: {}", entry.path().display()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalidate_keeps_the_lock_it_holds() {
        let root = crate::db::temp_root("doctor");
        std::fs::create_dir_all(root.join(".engram")).unwrap();
        std::fs::write(root.join(".engram/index.db"), b"x").unwrap();
        std::fs::write(root.join(".engram/build.lock"), b"").unwrap();
        std::fs::write(root.join(".engram/memory.db"), b"x").unwrap();
        let out = invalidate(&root).unwrap();
        assert!(
            root.join(".engram/build.lock").exists(),
            "lock was unlinked"
        );
        assert!(!root.join(".engram/index.db").exists());
        assert!(root.join(".engram/memory.db").exists());
        assert!(out[0].contains("kept primary memory.db"), "{out:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn doctor_working_tree_omitted_on_non_git() {
        let root = crate::db::temp_root("doctor-non-git");
        crate::db::test_support::write_file(root.join("a.py"), b"def a():\n    return 1\n")
            .unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();

        let lines = report(&root).unwrap();
        assert!(
            !lines.iter().any(|l| l.contains("working tree:")),
            "a non-repository root has no working tree to report: {lines:?}"
        );
        let _ = std::fs::remove_dir_all(&root);

        // Positive control: a real repository reports its state.
        let repo = crate::db::temp_root("doctor-git");
        crate::db::test_support::stripped_git()
            .arg("-C")
            .arg(&repo)
            .args(["init", "-q"])
            .status()
            .unwrap();
        crate::db::test_support::write_file(repo.join("a.py"), b"def a():\n    return 1\n")
            .unwrap();
        crate::build::run_build(Some(&repo), false, 0.05).unwrap();
        let dirty = report(&repo).unwrap();
        assert!(
            dirty.iter().any(|l| l == "  working tree: dirty"),
            "an untracked file makes the tree dirty: {dirty:?}"
        );
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[cfg(unix)]
    #[test]
    fn invalidate_unlinks_symlink_without_traversing_it() {
        let root = crate::db::temp_root("doctor-symlink");
        let outside = root.join("outside");
        std::fs::create_dir_all(root.join(".engram")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, root.join(".engram/leak")).unwrap();

        invalidate(&root).unwrap();

        assert!(
            outside.join("keep.txt").exists(),
            "a symlinked entry must be unlinked, never traversed"
        );
        assert!(
            !root.join(".engram").exists(),
            "the reset drops the confinement directory"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
