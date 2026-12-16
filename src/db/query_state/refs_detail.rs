use super::refs::{has_known_file_ext, split_line_suffix, validate_contained_file};
use super::*;

fn check_disk_ref_inner(
    root: &Path,
    canon_root: Option<&Path>,
    r: &str,
) -> Option<(u64, i64, bool)> {
    let (_, meta) = validate_contained_file(root, canon_root, split_line_suffix(r))?;
    let mtime_secs = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some((meta.len(), mtime_secs, meta.is_dir()))
}

pub(crate) fn check_ref_status(index_conn: &Connection, r: &str, anchor: i64) -> RefStatus {
    resolve_ref_detail(Some(index_conn), None, r, anchor).status
}

pub fn resolve_ref_detail(
    index_conn: Option<&Connection>,
    root: Option<&Path>,
    r: &str,
    anchor: i64,
) -> ResolvedRef {
    resolve_ref_detail_with_canon(index_conn, root, None, r, anchor)
}

fn disk_ref_resolved(
    root: Option<&Path>,
    canon_root: Option<&Path>,
    r_path: &str,
    anchor: i64,
) -> Option<ResolvedRef> {
    let (size, mtime_secs, is_dir) =
        root.and_then(|repo| check_disk_ref_inner(repo, canon_root, r_path))?;
    let (kind, detail) = if is_dir {
        ("path", format!("{r_path}/"))
    } else {
        ("file", format!("{r_path} ({size} bytes)"))
    };
    Some(ResolvedRef {
        status: if mtime_secs > anchor {
            RefStatus::Modified
        } else {
            RefStatus::Valid
        },
        kind,
        detail,
        mtime_secs: Some(mtime_secs),
    })
}

pub fn resolve_ref_detail_with_canon(
    index_conn: Option<&Connection>,
    root: Option<&Path>,
    canon_root: Option<&Path>,
    r: &str,
    anchor: i64,
) -> ResolvedRef {
    let from_mtime = |kind: &'static str, detail: String, mtime_secs: i64| ResolvedRef {
        status: if mtime_secs > anchor {
            RefStatus::Modified
        } else {
            RefStatus::Valid
        },
        kind,
        detail,
        mtime_secs: Some(mtime_secs),
    };
    let r_path = split_line_suffix(r);
    let Some(iconn) = index_conn else {
        return disk_ref_resolved(root, canon_root, r_path, anchor).unwrap_or(ResolvedRef {
            status: RefStatus::Unverified,
            kind: "path",
            detail: String::new(),
            mtime_secs: None,
        });
    };
    let query_file = |sql: &str, param: &str| -> Option<(String, i64, i64)> {
        iconn
            .prepare_cached(sql)
            .ok()?
            .query_row(rusqlite::params![param], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .ok()
    };
    let file_like_eligible = r_path.contains('/') || has_known_file_ext(r_path);
    let file_hit = query_file("SELECT path, size, mtime FROM files WHERE path = ?1 LIMIT 1", r_path)
        .or_else(|| {
            file_like_eligible.then(|| {
                query_file(
                    "SELECT path, size, mtime FROM files WHERE path LIKE ?1 ESCAPE '\\' ORDER BY mtime DESC, path ASC LIMIT 1",
                    &format!("%/{}", like_escape(r_path)),
                )
            })?
        });
    if let Some((path, size, mtime_nanos)) = file_hit {
        return from_mtime(
            "file",
            format!("{path} ({size} bytes)"),
            mtime_nanos / 1_000_000_000,
        );
    }
    if let Some((fp, ls, le, mtime_nanos)) = lookup_symbol_ref(iconn, r) {
        return from_mtime(
            "symbol",
            format!("{fp}:{ls}-{le}"),
            mtime_nanos / 1_000_000_000,
        );
    }
    disk_ref_resolved(root, canon_root, r_path, anchor).unwrap_or(ResolvedRef {
        status: RefStatus::Broken,
        kind: "path",
        detail: String::new(),
        mtime_secs: None,
    })
}

pub(crate) fn lookup_symbol_ref(iconn: &Connection, r: &str) -> Option<(String, i64, i64, i64)> {
    let query_sym = |sql: &str, param: &str| -> Option<(String, i64, i64, i64)> {
        iconn
            .prepare_cached(sql)
            .ok()?
            .query_row(rusqlite::params![param], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .ok()
    };
    const EXACT_SQL: &str =
        "SELECT f.path, s.line_start, s.line_end, f.mtime FROM symbols s JOIN files f ON s.file_id = f.id
         WHERE s.qualname = ?1 OR s.name = ?1 ORDER BY f.mtime DESC, s.qualname, s.file_path LIMIT 1";
    const SUFFIX_SQL: &str =
        "SELECT f.path, s.line_start, s.line_end, f.mtime FROM symbols s JOIN files f ON s.file_id = f.id
         WHERE s.qualname LIKE ?1 ESCAPE '\\' ORDER BY f.mtime DESC, s.qualname, s.file_path LIMIT 1";
    if let Some(hit) = query_sym(EXACT_SQL, r) {
        return Some(hit);
    }
    let norm = r.replace("::", ".");
    if norm != r {
        if let Some(hit) = query_sym(EXACT_SQL, &norm) {
            return Some(hit);
        }
    }
    if norm.contains('.') {
        return query_sym(SUFFIX_SQL, &format!("%.{}", like_escape(&norm)));
    }
    None
}
