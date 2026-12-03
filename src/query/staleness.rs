//! Result-set staleness: the shared changed-since-build header wording and
//! the (mtime, size) stat short-circuit with FNV-1a re-hash on mismatch.

use super::*;

pub(crate) const HASH_BUDGET: u64 = 16 * 1024 * 1024;

pub(super) type FileMeta = (i64, i64, i64);

pub(super) fn fetch_file_meta(
    conn: &Connection,
    paths: &[&str],
) -> Result<Vec<(String, FileMeta)>> {
    let mut out = Vec::new();
    crate::db::for_each_chunk(conn, paths, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT path, mtime, size, content_hash FROM files WHERE path IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ),
            ))
        })?;
        for row in rows {
            out.push(row?);
        }
        Ok(())
    })?;
    Ok(out)
}

/// Count result files changed since the build and render the standard header.
/// Every query surface uses the same wording and the same stat short-circuit.
pub(super) fn staleness_header(
    ctx: &QueryCtx<'_>,
    files: &BTreeSet<String>,
) -> (Option<String>, bool) {
    if files.is_empty() {
        return (None, false);
    }
    let paths: Vec<&str> = files.iter().map(String::as_str).collect();
    let mut changed = 0usize;
    let mut remaining_bytes = HASH_BUDGET;
    if let Ok(rows) = fetch_file_meta(ctx.conn, &paths) {
        for (path, stored) in rows {
            if file_meta_changed_budgeted(ctx.root, &path, stored, &mut remaining_bytes) {
                changed += 1;
            }
        }
    }
    let stale = changed > 0;
    let header = stale.then(|| {
        format!(
            "eg: {changed} of {} result files changed since build — run eg build",
            files.len()
        )
    });
    (header, stale)
}

/// Staleness: (mtime, size) stat short-circuit; FNV-1a re-hash on mismatch.
pub(crate) fn file_changed(ctx: &QueryCtx<'_>, rel: &str) -> bool {
    let row = ctx.conn.query_row(
        "SELECT mtime, size, content_hash FROM files WHERE path = ?1",
        [rel],
        crate::db::ints3,
    );
    let Ok(stored) = row else {
        return false;
    };
    file_meta_changed(ctx.root, rel, stored)
}

/// Fine-grained freshness state for a single indexed file check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileFreshness {
    Fresh,
    Changed,
    Deleted,
    NewFile,
    UnsafePath,
    StatError,
    HashBudget,
    /// Mtime differed, budget allowed re-hash; caller should hash `abs` against `stored_hash`.
    NeedsHash,
}

/// Compare on-disk metadata against stored `(mtime, size, content_hash)`.
/// When `stored` is `None`, missing on disk is `Fresh` and present on disk is `NewFile`.
pub(crate) fn check_file_meta_budgeted(
    root: &Path,
    rel: &str,
    stored: Option<(i64, i64, i64)>,
    remaining_bytes: &mut u64,
) -> FileFreshness {
    // Index rows are attacker-authored in a cloned repository. Never join an
    // absolute, parent-traversing, or backslash path onto the root, and never
    // follow a symlink out of the repository.
    if !safe_index_path(rel) {
        return FileFreshness::UnsafePath;
    }
    let abs = root.join(rel);
    let meta = match std::fs::symlink_metadata(&abs) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return if stored.is_some() {
                FileFreshness::Deleted
            } else {
                FileFreshness::Fresh
            };
        }
        Err(_) => return FileFreshness::StatError,
    };
    if !meta.is_file() || meta.file_type().is_symlink() {
        return FileFreshness::UnsafePath;
    }
    let Some((stored_mtime, stored_size, _)) = stored else {
        return FileFreshness::NewFile;
    };
    check_stat_budgeted(
        meta.len(),
        crate::db::metadata_mtime(&meta),
        stored_mtime,
        stored_size,
        remaining_bytes,
    )
}

/// Check pre-stat'd `(actual_size, actual_mtime)` against `(stored_mtime, stored_size)`.
pub(crate) fn check_stat_budgeted(
    actual_size: u64,
    actual_mtime: Option<i64>,
    stored_mtime: i64,
    stored_size: i64,
    remaining_bytes: &mut u64,
) -> FileFreshness {
    if actual_size != stored_size as u64 {
        return FileFreshness::Changed;
    }
    let Some(mtime) = actual_mtime else {
        return FileFreshness::StatError;
    };
    if mtime == stored_mtime {
        return FileFreshness::Fresh;
    }
    let size_u64 = stored_size as u64;
    if *remaining_bytes < size_u64 {
        return FileFreshness::HashBudget;
    }
    *remaining_bytes -= size_u64;
    FileFreshness::NeedsHash
}

/// Read `abs` under the 1 MiB walk cap and compare FNV-1a against `stored_hash`.
pub(crate) fn hash_file_matches(abs: &Path, stored_hash: i64) -> Option<bool> {
    let bytes = crate::walk::read_bounded(abs).ok()?;
    Some(fnv1a64(&bytes) as i64 == stored_hash)
}

/// Compare on-disk metadata/content against stored `(mtime, size, content_hash)`.
pub(crate) fn file_meta_changed(root: &Path, rel: &str, stored: (i64, i64, i64)) -> bool {
    let mut unlimited = u64::MAX;
    file_meta_changed_budgeted(root, rel, stored, &mut unlimited)
}

pub(super) fn file_meta_changed_budgeted(
    root: &Path,
    rel: &str,
    stored: (i64, i64, i64),
    remaining_bytes: &mut u64,
) -> bool {
    match check_file_meta_budgeted(root, rel, Some(stored), remaining_bytes) {
        FileFreshness::Fresh => false,
        FileFreshness::NeedsHash => {
            let abs = root.join(rel);
            !hash_file_matches(&abs, stored.2).unwrap_or(false)
        }
        _ => true,
    }
}

/// A repo-relative indexed path may contain only normal components. This
/// mirrors the write-path containment rule and rejects Windows separators on
/// every platform so an index built elsewhere cannot escape the root.
pub(crate) fn safe_index_path(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\\') {
        return false;
    }
    let path = std::path::Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    path.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::safe_index_path;

    #[test]
    fn index_paths_must_stay_relative_and_contained() {
        assert!(safe_index_path("src/main.rs"));
        assert!(safe_index_path("a/b/c.ts"));
        assert!(!safe_index_path(""));
        assert!(!safe_index_path("/etc/passwd"));
        assert!(!safe_index_path("../outside"));
        assert!(!safe_index_path("a/../../outside"));
        assert!(!safe_index_path("a\\b"));
    }

    #[test]
    fn staleness_header_batches_file_checks() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let conn = super::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, size INTEGER, mtime INTEGER, content_hash INTEGER);",
        )
        .unwrap();
        for (id, rel) in [(1, "Cargo.toml"), (2, "src/query/staleness.rs")] {
            let abs = root.join(rel);
            let meta = std::fs::symlink_metadata(&abs).unwrap();
            let mtime = super::db::metadata_mtime(&meta).unwrap();
            let size = meta.len() as i64;
            let hash = super::fnv1a64(&std::fs::read(&abs).unwrap()) as i64;
            conn.execute(
                "INSERT INTO files VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![id, rel, size, mtime, hash],
            )
            .unwrap();
        }

        let ctx = super::QueryCtx { conn: &conn, root };
        let set = super::BTreeSet::from([
            "Cargo.toml".to_string(),
            "src/query/staleness.rs".to_string(),
        ]);
        let (header, stale) = super::staleness_header(&ctx, &set);
        assert!(!stale);
        assert!(header.is_none());

        conn.execute(
            "UPDATE files SET size = size + 1 WHERE path = 'src/query/staleness.rs'",
            [],
        )
        .unwrap();
        let (header, stale) = super::staleness_header(&ctx, &set);
        assert!(stale);
        assert!(header.unwrap().contains("1 of 2 result files changed"));
    }

    #[test]
    fn hash_budget_stops_rehashing_after_exhaustion() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let abs = root.join("Cargo.toml");
        let meta = std::fs::symlink_metadata(&abs).unwrap();
        let size = meta.len() as i64;
        let hash = super::fnv1a64(&std::fs::read(&abs).unwrap()) as i64;
        let mut budget = 0u64;
        // Dirty mtime with 0 remaining budget returns true conservatively
        // without reading/hashing even though content hash matches.
        assert!(super::file_meta_changed_budgeted(
            root,
            "Cargo.toml",
            (0, size, hash),
            &mut budget
        ));
        assert_eq!(budget, 0);
    }
}
