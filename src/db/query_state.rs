//! Incremental-build state queries: previous-index probing, schema
//! compatibility, carried-symbol loading, and gap detection for changed names.

use super::*;

/// Fast path gate: usable previous index under the same schema & grammar versions.
pub fn probe_old(root: &Path) -> Result<Option<Connection>> {
    reject_symlink(&eg_dir(root), ".engram directory")?;
    let old_path = db_path(root);
    reject_symlink(&old_path, "index.db")?;
    if !old_path.exists() {
        return Ok(None);
    }
    // Hardened before the schema probe: the version query is the first
    // statement against repository-controlled bytes. An unhardenable
    // connection is no fast-path source (fresh full build instead).
    let Ok(old) = crate::db::open_readonly_hardened(&old_path) else {
        return Ok(None);
    };
    Ok(schema_compatible(&old).then_some(old))
}

fn schema_compatible(old: &Connection) -> bool {
    let Ok(SCHEMA_VERSION) = old.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
    else {
        return false;
    };
    let req = [
        ("symbols", "file_path"),
        ("symbols", "is_test"),
        ("symbols", "return_type"),
        ("unresolved_calls", "site_line"),
        ("unresolved_calls", "kind"),
    ];
    req.iter()
        .all(|(t, c)| column_present(old, t, c).unwrap_or(false))
        && object_exists(old, "table", "symbols_fts")
        && object_exists(old, "table", "class_fields")
        && object_exists(old, "table", "module_exports")
        && object_exists(old, "table", "module_stars")
        && object_exists(old, "table", "co_changes")
        && meta_get(old, meta_keys::GRAMMAR_VERSION).as_deref() == Some(GRAMMAR_VERSION)
        && meta_get(old, meta_keys::SIGNATURE_VERSION).as_deref() == Some(SIGNATURE_VERSION)
        && meta_get(old, meta_keys::METRICS_VERSION).as_deref() == Some(METRICS_VERSION)
}

/// Fallible `sqlite_master` probe: distinguishes "absent" from "probe failed".
pub(super) fn object_exists_result(
    conn: &Connection,
    kind: &str,
    name: &str,
) -> rusqlite::Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = ?1 AND name = ?2",
        rusqlite::params![kind, name],
        |r| r.get(0),
    )?;
    Ok(count > 0)
}

/// True when `sqlite_master` holds an object of `kind` named `name`.
fn object_exists(conn: &Connection, kind: &str, name: &str) -> bool {
    object_exists_result(conn, kind, name).unwrap_or(false)
}

/// True when `table` has a column named `column`. Callers that only need a
/// boolean gate pair this with `.unwrap_or(false)` to swallow read errors.
pub(crate) fn column_present(
    conn: &Connection,
    table: &str,
    column: &str,
) -> rusqlite::Result<bool> {
    let present: i64 = conn.query_row(
        "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
        rusqlite::params![table, column],
        |r| r.get(0),
    )?;
    Ok(present > 0)
}

/// Stat fingerprint of one previous-index file row: (mtime, size,
/// content_hash, parse_status).
pub struct FileStat {
    pub mtime: i64,
    pub size: i64,
    pub content_hash: i64,
    pub parse_status: String,
}

/// (rel -> stat fingerprint) of the previous index's files.
pub fn old_files(old: &Connection) -> Result<HashMap<String, FileStat>> {
    let mut stmt =
        old.prepare("SELECT path, mtime, size, content_hash, parse_status FROM files")?;
    let rows = stmt
        .query_map(rusqlite::params![], |r| {
            Ok((
                r.get::<_, String>(0)?,
                FileStat {
                    mtime: r.get(1)?,
                    size: r.get(2)?,
                    content_hash: r.get(3)?,
                    parse_status: r.get(4)?,
                },
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

pub(crate) const EDGE_SRC_FILE_JOIN: &str =
    "JOIN symbols s ON s.id = e.src_id JOIN files f ON f.id = s.file_id";
pub(crate) const CALLER_COUNT_SQL: &str = "(SELECT COUNT(DISTINCT e.src_id) FROM edges e JOIN symbols src ON src.id = e.src_id WHERE e.dst_id = s.id AND e.kind = 'calls' AND e.src_id != s.id AND src.is_test = s.is_test)";
pub(crate) fn edge_kind_sql(kinds: &[EdgeKind]) -> String {
    kinds
        .iter()
        .map(|k| format!("'{}'", k.as_str()))
        .collect::<Vec<_>>()
        .join(",")
}

/// Ref freshness verdict for one `--refs` token: `Valid` names an indexed
/// entity no newer than the note's anchor, `Modified` names one that changed
/// after it, and `Broken` names nothing resolvable. Lives in the db layer so
/// both `mem query` (service) and the reuse allowlist (query) can call it
/// downward instead of one of them reaching sideways or upward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefStatus {
    Valid,
    Modified,
    Broken,
    Unverified,
}

impl RefStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Modified => "modified",
            Self::Broken => "broken",
            Self::Unverified => "unverified",
        }
    }
    pub fn is_verified(self) -> bool {
        matches!(self, Self::Valid | Self::Modified)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefFailureKind {
    MissingCodePath,
    MissingDocOrReport,
    EphemeralTmpPath,
    ExternalAbsPath,
    MissingSymbol,
    SymlinkOrEscape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRef {
    pub status: RefStatus,
    pub kind: &'static str,
    pub detail: String,
    pub mtime_secs: Option<i64>,
    pub failure_kind: Option<RefFailureKind>,
}

impl ResolvedRef {
    /// Re-evaluate freshness against a different note `anchor` without re-querying.
    pub fn with_anchor(&self, anchor: i64) -> Self {
        let status = match (self.status, self.mtime_secs) {
            (RefStatus::Valid | RefStatus::Modified, Some(mtime)) => {
                if mtime > anchor {
                    RefStatus::Modified
                } else {
                    RefStatus::Valid
                }
            }
            _ => self.status,
        };
        Self {
            status,
            kind: self.kind,
            detail: self.detail.clone(),
            mtime_secs: self.mtime_secs,
            failure_kind: self.failure_kind,
        }
    }
}

mod refs;
#[cfg(test)]
pub(crate) use refs::check_disk_ref;
#[allow(unused_imports)]
pub(crate) use refs::{
    check_ref_status, check_ref_status_with_root, lookup_symbol_ref, split_line_suffix,
};
pub use refs::{resolve_ref_detail, resolve_ref_detail_with_canon};

#[cfg(test)]
mod tests;
