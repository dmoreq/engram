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
    let lock = db::BuildLock::acquire_with_timeout(root, std::time::Duration::from_secs(2))?;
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

    out.push(format!(
        "  db size: {} bytes (target < 52428800)",
        snap.db_bytes
    ));

    out.push(memory_report_line(root, &conn));
    out.push(judge_report_line(root, &conn));

    Ok(out)
}

/// Read-only index facts for `eg doctor`. No pruning,
/// no writes, no cache: the caller owns the connection lifetime.
pub struct IndexSnapshot {
    pub integrity: String,
    pub schema_version: i32,
    pub engram_version: Option<String>,
    pub grammar_version: Option<String>,
    pub built_at: Option<String>,
    pub source_rev: Option<String>,
    pub files: i64,
    pub parse_errors: i64,
    pub parse_error_rate: f64,
    pub stale_ratio: f64,
    pub db_bytes: u64,
}

pub(crate) fn snapshot_from_conn(conn: &Connection, root: &Path) -> Result<IndexSnapshot> {
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    let schema_version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let meta = |key: &str| db::meta_get(conn, key);
    let (files, parse_errors): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(parse_status != 'ok'), 0) FROM files",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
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
        parse_errors,
        parse_error_rate,
        stale_ratio: stale_ratio_bounded(conn, root, None)?.unwrap_or(0.0),
        db_bytes: db::file_size(&db::db_path(root)),
    })
}

pub(crate) struct MemoryRefHealth {
    pub broken: usize,
    pub modified: usize,
    pub stale_keys: Vec<String>,
}

const STALE_KEYS_CAP: usize = 5;

pub(crate) fn memory_ref_health(
    mem_conn: &Connection,
    index_conn: &Connection,
    root: &Path,
) -> Option<MemoryRefHealth> {
    let filter = db::MemFilter {
        kind: None,
        now: db::unix_now(),
    };
    let rows = db::memory_current_rows_with_refs(mem_conn, &filter, None, true).ok()?;
    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    let refs_map = db::memory_refs_for_ids(mem_conn, &ids).unwrap_or_default();
    let canon_root = std::fs::canonicalize(root).ok();
    let (mut broken, mut modified) = (0usize, 0usize);
    let mut broken_keys = Vec::new();
    let mut modified_keys = Vec::new();
    for row in &rows {
        let stored = refs_map.get(&row.id).map(Vec::as_slice).unwrap_or(&[]);
        let parsed: Vec<db::MemoryRefRecord>;
        let records = if stored.is_empty() {
            parsed = row
                .refs
                .split_whitespace()
                .map(|r| db::MemoryRefRecord {
                    ref_raw: r.to_string(),
                    file_path: String::new(),
                    symbol_name: String::new(),
                    anchor_hash: 0,
                })
                .collect();
            parsed.as_slice()
        } else {
            stored
        };
        let mut has_modified = false;
        let mut is_broken = false;
        for rec in records {
            let status = db::resolve_ref_v6(
                Some(index_conn),
                Some(root),
                canon_root.as_deref(),
                rec,
                false,
            );
            match status {
                db::RefStatus::Broken => {
                    is_broken = true;
                    break;
                }
                db::RefStatus::Modified => has_modified = true,
                db::RefStatus::Valid | db::RefStatus::Unverified => {}
            }
        }
        if is_broken {
            broken += 1;
            broken_keys.push(row.key.clone());
        } else if has_modified {
            modified += 1;
            modified_keys.push(row.key.clone());
        }
    }
    broken_keys.sort();
    modified_keys.sort();
    let mut stale_keys = broken_keys;
    stale_keys.extend(modified_keys);
    stale_keys.truncate(STALE_KEYS_CAP);
    Some(MemoryRefHealth {
        broken,
        modified,
        stale_keys,
    })
}

fn count_stale_refs(mem_conn: &Connection, index_conn: &Connection, root: &Path) -> (usize, usize) {
    memory_ref_health(mem_conn, index_conn, root).map_or((0, 0), |h| (h.broken, h.modified))
}

/// One read-only line about the project-memory store: presence, integrity,
/// current note count, size, expired and stale-ref counts. Best-effort by
/// contract — a missing, skewed, or corrupt store is reported as a line, never
/// an abort of the index report.
fn memory_report_line(root: &Path, index_conn: &Connection) -> String {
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
        let (broken, modified) = count_stale_refs(&conn, index_conn, root);
        let stale = broken + modified;
        let mut out = format!("  memory: integrity ok, {notes} notes, {size} bytes");
        if stale > 0 {
            out.push_str(&format!(
                "; {stale} stale refs ({broken} broken, {modified} modified)"
            ));
        }
        Ok(out)
    });
    match line {
        Ok(line) => line,
        Err(e) => format!("  memory: UNREADABLE ({e}) ({size} bytes)"),
    }
}

/// Bounded index health snapshot for `eg session --json`.
pub(crate) struct IndexHealth {
    pub symbols: usize,
    pub stale_files: Option<usize>,
}

/// Count indexed symbols and, when `files` does not exceed `max_files`,
/// count files whose on-disk mtime/size/hash differs from the index.
pub(crate) fn index_health_bounded(
    conn: &Connection,
    root: &Path,
    max_files: usize,
) -> Result<IndexHealth> {
    let symbols: usize = conn
        .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get::<_, i64>(0))?
        .max(0) as usize;
    let stale_files = stale_counts_bounded(conn, root, Some(max_files))?.map(|(c, _)| c);
    Ok(IndexHealth {
        symbols,
        stale_files,
    })
}

/// Compute the fraction of indexed files that changed on disk using a single
/// `files` scan. Returns `Ok(None)` when `max_files` is exceeded.
pub(crate) fn stale_ratio_bounded(
    conn: &Connection,
    root: &Path,
    max_files: Option<usize>,
) -> Result<Option<f64>> {
    Ok(
        stale_counts_bounded(conn, root, max_files)?.map(|(changed, total)| {
            if total == 0 {
                0.0
            } else {
                changed as f64 / total as f64
            }
        }),
    )
}

/// Compute the count of indexed files changed on disk plus up to `sample_cap`
/// relative paths. Returns `Ok(None)` when `max_files` is exceeded.
pub(crate) fn stale_files_with_samples(
    conn: &Connection,
    root: &Path,
    max_files: usize,
    sample_cap: usize,
) -> Result<Option<(usize, Vec<String>)>> {
    stale_scan(conn, root, Some(max_files), sample_cap)
        .map(|opt| opt.map(|(changed, _total, samples)| (changed, samples)))
}

fn stale_counts_bounded(
    conn: &Connection,
    root: &Path,
    max_files: Option<usize>,
) -> Result<Option<(usize, usize)>> {
    stale_scan(conn, root, max_files, 0)
        .map(|opt| opt.map(|(changed, total, _samples)| (changed, total)))
}

fn stale_scan(
    conn: &Connection,
    root: &Path,
    max_files: Option<usize>,
    sample_cap: usize,
) -> Result<Option<(usize, usize, Vec<String>)>> {
    if let Some(cap) = max_files {
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))?;
        if count as usize > cap {
            return Ok(None);
        }
        if count == 0 {
            return Ok(Some((0, 0, Vec::new())));
        }
    }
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
        return Ok(Some((0, 0, Vec::new())));
    }
    if max_files.is_some_and(|cap| rows.len() > cap) {
        return Ok(None);
    }
    let mut changed = 0usize;
    let mut samples = Vec::new();
    for (rel, stored_mtime, stored_size, stored_hash) in &rows {
        if row_changed(root, rel, *stored_mtime, *stored_size, *stored_hash) {
            changed += 1;
            if samples.len() < sample_cap {
                samples.push(rel.clone());
            }
        }
    }
    Ok(Some((changed, rows.len(), samples)))
}

fn row_changed(
    root: &Path,
    rel: &str,
    stored_mtime: i64,
    stored_size: i64,
    stored_hash: i64,
) -> bool {
    crate::query::file_meta_changed(root, rel, (stored_mtime, stored_size, stored_hash))
}

/// Probe `.engram/build.lock` without acquiring it: `eg doctor` uses this to detect an active build.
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

fn is_orphan_sidecar_name(name: &str) -> bool {
    (name.ends_with("-journal") || name.ends_with("-wal") || name.ends_with("-shm"))
        && !name.starts_with("memory.db-")
}

/// Count leftover build artifacts (`index.db.new`) and orphan SQLite sidecars.
pub(crate) fn count_orphans(root: &Path) -> usize {
    let dir = db::eg_dir(root);
    let building = build_lock_held(root);
    let mut count = usize::from(!building && db::db_new_path(root).exists());
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if is_orphan_sidecar_name(&name) && !(building && name.starts_with("index.db.new")) {
            count += 1;
        }
    }
    count
}

fn report_orphans(root: &Path, out: &mut Vec<String>) {
    let dir = db::eg_dir(root);
    let new = db::db_new_path(root);
    let building = build_lock_held(root);
    if !building && new.exists() {
        out.push(format!(
            "  orphan: {} (leftover build — rerun eg build or delete)",
            new.display()
        ));
    }
    let lock = dir.join("build.lock");
    // A leftover lock file after a completed build is normal: the advisory
    // flock is released on drop. Only a lock another process still holds is
    // actionable, so probe it instead of testing path existence.
    if building {
        out.push(format!(
            "  lock file: {} held by a running build",
            lock.display()
        ));
    }
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if is_orphan_sidecar_name(&name) && !(building && name.starts_with("index.db.new")) {
            out.push(format!("  orphan sidecar: {}", entry.path().display()));
        }
    }
}

mod judge;
use judge::judge_report_line;
