//! Memory-store aggregation for the dashboard memories panel.
//! Correlates local and global memory notes with recall telemetry from
//! usage entries and verifies ref targets against the code index.
//!
//! Payload contract (`/api/memories`): `{schema_version, notes, degraded,
//! errors}`. A store that cannot be read contributes an `errors` entry and a
//! `degraded` flag instead of silently rendering as an empty store.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::Value;

use crate::dashboard::data::types::{DataError, MemoriesData, MemoryNoteRow, ResolvedRefRow};
use crate::db;
use crate::error::Result;

struct Store {
    name: String,
    db_path: PathBuf,
    store_id: String,
    /// Repo root whose `.engram/` owns this store; `None` for the global store.
    guard_root: Option<PathBuf>,
}

pub fn collect_memories(root: Option<&Path>, entries: &[Value]) -> Result<MemoriesData> {
    let stores = discover_memory_stores(root, entries);
    let recalls_map = aggregate_recalls(entries);
    let mut notes = Vec::new();
    let mut errors = Vec::new();

    for store in &stores {
        if let Err(err) = collect_store_notes(store, &recalls_map, &mut notes, &mut errors) {
            errors.push(err);
        }
    }

    let degraded = !errors.is_empty();
    Ok(MemoriesData {
        notes,
        degraded,
        errors,
    })
}

/// The global root IS the `.engram` directory: its store sits directly under
/// it. Re-joining `.engram` here once produced `~/.engram/.engram/memory.db`.
fn global_store_db(g_dir: &Path) -> PathBuf {
    g_dir.join("memory.db")
}

fn store_id_for(db_path: &Path) -> String {
    std::fs::canonicalize(db_path)
        .unwrap_or_else(|_| db_path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn discover_memory_stores(root: Option<&Path>, entries: &[Value]) -> Vec<Store> {
    let mut stores: Vec<Store> = Vec::new();
    let mut seen: HashMap<String, ()> = HashMap::new();

    // `db_path` is explicit: the global root already IS the `.engram`
    // directory, so re-joining `.engram` here doubled the home path.
    let mut push = |name: String, db_path: PathBuf, guard_root: Option<PathBuf>| {
        let store_id = store_id_for(&db_path);
        if seen.insert(store_id.clone(), ()).is_none() {
            stores.push(Store {
                name,
                db_path,
                store_id,
                guard_root,
            });
        }
    };

    if let Ok(g_dir) = db::global_eg_dir() {
        let g_db = global_store_db(&g_dir);
        if g_db.is_file() {
            push("global".to_string(), g_db, None);
        }
    }

    let mut locals: HashMap<String, PathBuf> = HashMap::new();
    super::discover_repos(root, entries, "memory.db", &mut locals);
    let mut paths: Vec<String> = locals.keys().cloned().collect();
    paths.sort();
    let mut taken = std::collections::HashSet::new();
    for path in paths {
        if let Some(repo) = locals.remove(&path) {
            let name = super::display_name_for(Path::new(&path), &mut taken);
            let db_path = repo.join(".engram").join("memory.db");
            push(name, db_path, Some(repo));
        }
    }

    stores
}

/// Exact-key recall counts only. A bare store-wide query cannot be attributed
/// to one note, and a substring guess is not a measurement. Only successful
/// lookups count: a `mem_get` that exited 1 (key unknown) or 3 (store error)
/// delivered nothing, so it is not a recall.
fn aggregate_recalls(entries: &[Value]) -> HashMap<String, (usize, f64)> {
    let mut recalls_map: HashMap<String, (usize, f64)> = HashMap::new();
    for e in entries {
        let tool = e.get("tool").and_then(Value::as_str).unwrap_or("");
        if tool != "mem_get" && tool != "mem_query" {
            continue;
        }
        if e.get("exit_code").and_then(Value::as_i64).unwrap_or(0) != 0 {
            continue;
        }
        if e.get("result_count").and_then(Value::as_u64).unwrap_or(0) == 0 {
            continue;
        }
        let ts = e.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
        let key = e
            .get("args")
            .and_then(|a| a.get("key"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if key.is_empty() {
            continue;
        }
        let rec = recalls_map.entry(key.to_string()).or_insert((0, 0.0));
        rec.0 += 1;
        if ts > rec.1 {
            rec.1 = ts;
        }
    }
    recalls_map
}

fn resolved_ref_row(r: &str, res: &crate::db::ResolvedRef) -> ResolvedRefRow {
    ResolvedRefRow {
        raw_ref: r.to_string(),
        verified: res.status.is_verified(),
        status: res.status.as_str().to_string(),
        kind: res.kind.to_string(),
        location: res.detail.clone(),
    }
}

fn resolve_note_refs_pairs(
    refs_list: &[String],
    index_conn: Option<&Connection>,
    root: Option<&Path>,
    anchor: i64,
    cache: &mut HashMap<String, crate::db::ResolvedRef>,
) -> Vec<(String, crate::db::ResolvedRef)> {
    refs_list
        .iter()
        .map(|r| {
            let resolved = cache
                .entry(r.clone())
                .or_insert_with(|| crate::db::resolve_ref_detail(index_conn, root, r, anchor))
                .with_anchor(anchor);
            (r.clone(), resolved)
        })
        .collect()
}

struct MemoryRow {
    id: i64,
    key: String,
    rev: i64,
    kind: String,
    scope: String,
    body: String,
    tags_raw: String,
    refs_raw: String,
    source: String,
    created_at: i64,
    anchored_at: i64,
    is_current: bool,
}

#[cfg(test)]
fn format_note_cached_for_test(
    store: &Store,
    row: MemoryRow,
    index_conn: Option<&Connection>,
    recalls_map: &HashMap<String, (usize, f64)>,
) -> MemoryNoteRow {
    let mut ref_cache = HashMap::new();
    format_note_cached(store, row, index_conn, recalls_map, &mut ref_cache)
}

fn format_note_cached(
    store: &Store,
    row: MemoryRow,
    index_conn: Option<&Connection>,
    recalls_map: &HashMap<String, (usize, f64)>,
    ref_cache: &mut HashMap<String, crate::db::ResolvedRef>,
) -> MemoryNoteRow {
    let tags: Vec<String> = row
        .tags_raw
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let refs: Vec<String> = row
        .refs_raw
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();

    let (recall_count, last_recalled_ts) = recalls_map.get(&row.key).copied().unwrap_or((0, 0.0));

    let anchor = row.anchored_at.max(row.created_at);
    let pairs = resolve_note_refs_pairs(
        &refs,
        index_conn,
        store.guard_root.as_deref(),
        anchor,
        ref_cache,
    );
    let resolved_refs: Vec<ResolvedRefRow> = pairs
        .iter()
        .map(|(r, res)| resolved_ref_row(r, res))
        .collect();
    let ref_status = if resolved_refs.iter().any(|r| r.status == "broken") {
        "broken"
    } else if resolved_refs.iter().any(|r| r.status == "modified") {
        "modified"
    } else if resolved_refs.iter().any(|r| r.status == "unverified") {
        "unverified"
    } else if !resolved_refs.is_empty() {
        "valid"
    } else {
        "none"
    }
    .to_string();

    MemoryNoteRow {
        id: row.id,
        store: store.name.clone(),
        store_id: store.store_id.clone(),
        repo_path: store
            .guard_root
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        key: row.key,
        rev: row.rev,
        kind: row.kind,
        scope: row.scope,
        body: row.body,
        tags,
        refs,
        resolved_refs,
        ref_status,
        source: row.source,
        created_at: row.created_at,
        anchored_at: row.anchored_at,
        is_current: row.is_current,
        recall_count,
        last_recalled_ts,
    }
}

fn collect_store_notes(
    store: &Store,
    recalls_map: &HashMap<String, (usize, f64)>,
    out: &mut Vec<MemoryNoteRow>,
    errors: &mut Vec<DataError>,
) -> std::result::Result<(), DataError> {
    let err = |stage: &str, message: String| DataError {
        source: store.name.clone(),
        stage: stage.to_string(),
        message,
    };
    if let Some(root) = &store.guard_root {
        crate::db::reject_symlink(&root.join(".engram"), ".engram directory")
            .map_err(|e| err("security", e.to_string()))?;
        crate::db::reject_tracked_eg_dir(root).map_err(|e| err("security", e.to_string()))?;
    }
    crate::db::reject_symlink(&store.db_path, "memory store")
        .map_err(|e| err("security", e.to_string()))?;
    let conn =
        Connection::open_with_flags(&store.db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| err("open", e.to_string()))?;
    let index_conn = match store.guard_root.as_deref() {
        Some(root) => match crate::db::try_open_index(root) {
            Ok(c) => Some(c),
            Err(crate::db::IndexOpenError::Missing) => None,
            Err(e) => {
                errors.push(err("index", format!("{e:?}")));
                None
            }
        },
        None => None,
    };

    // v1 stores predate anchored_at; fall back to created_at at read time
    // instead of migrating a read-only connection.
    let anchor_expr =
        if crate::db::column_present(&conn, "memories", "anchored_at").unwrap_or(false) {
            "anchored_at"
        } else {
            "0"
        };
    // An expired session note is not current even though nothing superseded
    // it. v1 stores predate the TTL column: nothing there can be expired, so
    // `is_current` stays the supersession predicate alone.
    let has_expiry = crate::db::column_present(&conn, "memories", "expires_at").unwrap_or(false);
    let current_expr = if has_expiry {
        "(superseded_by IS NULL AND (expires_at = 0 OR expires_at > ?1))"
    } else {
        "(superseded_by IS NULL AND 1)"
    };
    let sql = format!(
        "SELECT id, key, rev, kind, scope, body, tags, refs, source, created_at, {anchor_expr}, \
         {current_expr} FROM memories ORDER BY key ASC, rev DESC"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| err("prepare", e.to_string()))?;

    let decode = |r: &rusqlite::Row<'_>| -> rusqlite::Result<MemoryRow> {
        Ok(MemoryRow {
            id: r.get(0)?,
            key: r.get(1)?,
            rev: r.get(2)?,
            kind: r.get(3)?,
            scope: r.get(4)?,
            body: r.get(5)?,
            tags_raw: r.get(6)?,
            refs_raw: r.get(7)?,
            source: r.get(8)?,
            created_at: r.get(9)?,
            anchored_at: r.get(10)?,
            is_current: r.get::<_, i64>(11)? != 0,
        })
    };
    // Per-branch binding: an unconditional `?1` bind fails InvalidParameterCount
    // exactly on the v1 stores the column guard protects.
    let rows = if has_expiry {
        stmt.query_map([crate::db::unix_now()], decode)
    } else {
        stmt.query_map([], decode)
    };

    let mapped = rows.map_err(|e| err("query", e.to_string()))?;
    let mut ref_cache: HashMap<String, crate::db::ResolvedRef> = HashMap::new();
    for row in mapped {
        match row {
            Ok(row) => out.push(format_note_cached(
                store,
                row,
                index_conn.as_ref(),
                recalls_map,
                &mut ref_cache,
            )),
            Err(e) => return Err(err("decode", e.to_string())),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod disk_ref_tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

    #[test]
    fn resolve_single_ref_checks_non_indexed_disk_files() {
        let root = temp_root("dashboard-disk-ref");
        make_dir_all(root.join("docs")).unwrap();
        write_file(root.join("docs/spec.md"), b"# Spec\n").unwrap();
        write_file(root.join("page.html"), b"<html/>").unwrap();

        let iconn = Connection::open_in_memory().unwrap();
        iconn
            .execute_batch(include_str!("../../../schema/index.sql"))
            .unwrap();
        let mtime = crate::db::check_disk_ref(&root, "docs/spec.md").unwrap().1;

        let valid = crate::db::resolve_ref_detail(Some(&iconn), Some(&root), "docs/spec.md", mtime);
        assert_eq!(valid.status.as_str(), "valid");
        assert!(valid.status.is_verified());

        let modified =
            crate::db::resolve_ref_detail(Some(&iconn), Some(&root), "page.html", mtime - 10);
        assert_eq!(modified.status.as_str(), "modified");
        assert!(modified.status.is_verified());

        let broken =
            crate::db::resolve_ref_detail(Some(&iconn), Some(&root), "docs/missing.md", mtime);
        assert_eq!(broken.status.as_str(), "broken");
        assert!(!broken.status.is_verified());

        remove_tree(&root);
    }
}
