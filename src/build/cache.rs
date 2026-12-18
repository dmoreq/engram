//! Process-local in-memory `FileExtraction` cache for incremental builds.
//! Keyed by `(canonical_root, rel_path)` and invalidated by `(size, mtime)`,
//! `Cargo.toml` stamp changes, `force = true`, or repo switches.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::db::FilesRow;
use crate::extract::FileExtraction;
use crate::walk::WalkedFile;

const MAX_CACHED_FILES: usize = 20_000;

struct CachedFile {
    size: u64,
    mtime: i64,
    row: FilesRow,
    fx: FileExtraction,
}

struct RepoExtractCache {
    root: PathBuf,
    cargo_stamp: Option<(u64, i64)>,
    entries: HashMap<String, CachedFile>,
}

static EXTRACT_CACHE: OnceLock<Mutex<Option<RepoExtractCache>>> = OnceLock::new();

fn cargo_manifest_stamp(root: &Path) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(root.join("Cargo.toml")).ok()?;
    let mtime = crate::db::metadata_mtime(&meta).unwrap_or(0);
    Some((meta.len(), mtime))
}

/// Re-stamp the merged-vector file index on a cached extraction when file
/// additions, deletions, or renames shift `file_idx`.
pub(super) fn restamp_file_idx(fx: &mut FileExtraction, new_idx: usize) {
    fx.file_idx = new_idx;
    for sym in &mut fx.symbols {
        sym.file_idx = new_idx;
    }
}

pub(super) fn split_cached(
    root: &Path,
    files: &[WalkedFile],
    force: bool,
) -> (Vec<Option<(FilesRow, FileExtraction)>>, Vec<usize>) {
    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let cache = EXTRACT_CACHE.get_or_init(|| Mutex::new(None));
    if force {
        if let Ok(mut guard) = cache.lock() {
            if guard.as_ref().is_some_and(|c| c.root == canon_root) {
                *guard = None;
            }
        }
        return (vec![None; files.len()], (0..files.len()).collect());
    }

    let stamp = cargo_manifest_stamp(&canon_root);
    let mut slots = vec![None; files.len()];
    let mut misses = Vec::new();
    let Ok(guard) = cache.lock() else {
        return (slots, (0..files.len()).collect());
    };
    let Some(repo_cache) = guard.as_ref() else {
        return (slots, (0..files.len()).collect());
    };
    if repo_cache.root != canon_root || repo_cache.cargo_stamp != stamp {
        return (slots, (0..files.len()).collect());
    }

    for (idx, wf) in files.iter().enumerate() {
        if wf.mtime != 0 {
            if let Some(entry) = repo_cache.entries.get(&wf.rel) {
                if entry.size == wf.size && entry.mtime == wf.mtime {
                    let mut row = entry.row.clone();
                    row.unresolved = 0;
                    row.churn = 0;
                    let mut fx = entry.fx.clone();
                    restamp_file_idx(&mut fx, idx);
                    slots[idx] = Some((row, fx));
                    continue;
                }
            }
        }
        misses.push(idx);
    }
    (slots, misses)
}

pub(super) fn update_cached(
    root: &Path,
    files: &[WalkedFile],
    miss_indices: &[usize],
    rows: &[FilesRow],
    extractions: &[FileExtraction],
) {
    let cache = EXTRACT_CACHE.get_or_init(|| Mutex::new(None));
    let Ok(mut guard) = cache.lock() else {
        return;
    };
    if files.len() > MAX_CACHED_FILES {
        *guard = None;
        return;
    }

    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let cargo_stamp = cargo_manifest_stamp(&canon_root);
    if let Some(repo_cache) = guard.as_mut() {
        if repo_cache.root == canon_root && repo_cache.cargo_stamp == cargo_stamp {
            let live: HashSet<&str> = files.iter().map(|f| f.rel.as_str()).collect();
            repo_cache
                .entries
                .retain(|rel, _| live.contains(rel.as_str()));
            for &idx in miss_indices {
                let wf = &files[idx];
                if wf.mtime == 0 {
                    repo_cache.entries.remove(&wf.rel);
                    continue;
                }
                repo_cache.entries.insert(
                    wf.rel.clone(),
                    CachedFile {
                        size: wf.size,
                        mtime: wf.mtime,
                        row: rows[idx].clone(),
                        fx: extractions[idx].clone(),
                    },
                );
            }
            return;
        }
    }

    let mut entries = HashMap::with_capacity(files.len());
    for ((wf, row), fx) in files.iter().zip(rows).zip(extractions) {
        if wf.mtime == 0 {
            continue;
        }
        entries.insert(
            wf.rel.clone(),
            CachedFile {
                size: wf.size,
                mtime: wf.mtime,
                row: row.clone(),
                fx: fx.clone(),
            },
        );
    }
    *guard = Some(RepoExtractCache {
        root: canon_root,
        cargo_stamp,
        entries,
    });
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    type IndexSnapshot = (
        Vec<(String, String, i64, String)>,
        Vec<(String, String, String)>,
        String,
    );

    fn snapshot_index(root: &std::path::Path) -> IndexSnapshot {
        let conn = crate::db::open_for_query(root).unwrap();
        let mut sym_stmt = conn
            .prepare(
                "SELECT qualname, file_path, line_start, printf('%.12f', pagerank)
                 FROM symbols
                 ORDER BY qualname, file_path, line_start",
            )
            .unwrap();
        let syms = sym_stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();

        let mut edge_stmt = conn
            .prepare(
                "SELECT src.qualname, COALESCE(dst.qualname, e.dst_name), e.kind
                 FROM edges e
                 JOIN symbols src ON src.id = e.src_id
                 LEFT JOIN symbols dst ON dst.id = e.dst_id
                 ORDER BY src.qualname, COALESCE(dst.qualname, e.dst_name), e.kind, e.site_line",
            )
            .unwrap();
        let edges = edge_stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();

        let qctx = crate::query::QueryCtx { conn: &conn, root };
        let arch =
            crate::query::arch::run_arch(&qctx, crate::query::arch::ArchOpts::default()).unwrap();
        (syms, edges, arch.lines.join("\n"))
    }

    fn bump_mtime_and_write(path: std::path::PathBuf, body: &[u8]) {
        crate::db::test_support::write_file(path, body).unwrap();
    }

    #[test]
    fn extract_cache_hits_and_matches_force_across_file_idx_shift() {
        let root = crate::db::test_support::temp_root("extract-cache-shift");
        bump_mtime_and_write(
            root.join("b_mid.py"),
            b"from c_tail import helper\ndef run():\n    return helper()\n",
        );
        bump_mtime_and_write(root.join("c_tail.py"), b"def helper():\n    return 42\n");
        bump_mtime_and_write(root.join("d_gone.py"), b"def obsolete():\n    return 0\n");

        crate::build::run_build(Some(&root), false, 0.05).unwrap();

        // Add a file sorting before b_mid.py, remove d_gone.py, and modify b_mid.py
        // so cached c_tail.py shifts file_idx cleanly on incremental rebuild.
        crate::db::test_support::unlink_file(root.join("d_gone.py")).unwrap();
        bump_mtime_and_write(root.join("a_head.py"), b"def head():\n    return 1\n");
        bump_mtime_and_write(
            root.join("b_mid.py"),
            b"from a_head import head\nfrom c_tail import helper\ndef run():\n    return head() + helper()\n",
        );

        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let cached_snap = snapshot_index(&root);

        crate::build::run_build(Some(&root), true, 0.05).unwrap();
        let forced_snap = snapshot_index(&root);

        assert_eq!(cached_snap.0, forced_snap.0);
        assert_eq!(cached_snap.1, forced_snap.1);
        assert_eq!(cached_snap.2, forced_snap.2);
    }

    #[test]
    fn run_build_quiet_skips_reuse_hints() {
        let root = crate::db::test_support::temp_root("quiet-build-hints");
        let body = b"def alpha(x):\n    y = x + 1\n    z = y * 2\n    return z\n";
        crate::db::test_support::write_file(root.join("a.py"), body).unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();

        crate::db::test_support::write_file(
            root.join("b.py"),
            b"def beta(x):\n    y = x + 1\n    z = y * 2\n    return z\n",
        )
        .unwrap();
        let (_out, quiet_err, _n) =
            crate::build::run_build_quiet(Some(&root), false, 0.05).unwrap();
        assert!(
            quiet_err.is_empty(),
            "expected no reuse hints in quiet mode, got: {quiet_err}"
        );

        let _ = Connection::open(crate::db::db_path(&root)).unwrap();
    }
}
