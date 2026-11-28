//! Pure SQL delta writer for the cloned index: applies one build's delta to
//! `index.db.new` (a copy-on-write clone of the published index) inside a
//! single transaction. `db.rs` owns the clone, the security gate, the fsync,
//! and the atomic rename; this module only executes SQL against the
//! connection it is handed, so no write primitive lives here.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::error::Result;
use crate::extract::Resolution;

/// Result of one delta application. `Applied` leaves the transaction open: the
/// caller writes the meta manifest and `COMMIT`s on the same connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaOutcome {
    Applied,
    NeedsFullRebuild,
}

/// Everything one incremental build needs the delta writer to apply, already
/// mapped to concrete row ids by the build planner. `rows` and `file_ids` are
/// index-aligned; `fresh_symbols` carries each fresh symbol's final id
/// (preserved or allocated above the previous maximum).
pub struct DeltaPayload<'a> {
    /// Repo-relative paths that no longer exist on disk.
    pub deleted_rels: Vec<String>,
    /// Fresh file rows, aligned with `file_ids`.
    pub rows: &'a [crate::db::FilesRow],
    /// Final id per delta file: preserved or allocated above the old maximum.
    pub file_ids: Vec<i64>,
    /// Hash-carried files whose stored mtime must refresh to disk stat.
    pub mtime_updates: &'a HashMap<String, i64>,
    pub resolution: &'a Resolution,
    /// Fresh symbol rows with their final ids.
    pub fresh_symbols: Vec<(&'a crate::extract::NewSymbol, i64)>,
    pub fresh_paths: Vec<String>,
    /// Edges with both endpoints already mapped to concrete symbol ids.
    pub edges: Vec<crate::db::EdgeRow<'a>>,
    pub module_exports: Vec<(usize, String, String, i64)>,
    pub module_stars: &'a [crate::extract::ResolvedModuleStar],
}

/// Apply the payload inside one `BEGIN IMMEDIATE` transaction. Any orphaned
/// carried reference (an edge or export from outside the delta pointing at a
/// symbol this delta removes) rolls the transaction back and reports
/// [`DeltaOutcome::NeedsFullRebuild`]; the caller discards the clone.
pub fn apply_delta(conn: &Connection, payload: &DeltaPayload<'_>) -> Result<DeltaOutcome> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    match apply_in_transaction(conn, payload) {
        Ok(()) => Ok(DeltaOutcome::Applied),
        Err(Abort::FullRebuild) => {
            let _ = conn.execute_batch("ROLLBACK");
            Ok(DeltaOutcome::NeedsFullRebuild)
        }
        Err(Abort::Error(e)) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// Internal abort signal: a planned full rebuild is not an error, and must not
/// be reported to the user as one.
enum Abort {
    FullRebuild,
    Error(crate::error::EgError),
}

impl From<crate::error::EgError> for Abort {
    fn from(e: crate::error::EgError) -> Self {
        Abort::Error(e)
    }
}

impl From<rusqlite::Error> for Abort {
    fn from(e: rusqlite::Error) -> Self {
        Abort::Error(e.into())
    }
}

type AbortResult<T> = std::result::Result<T, Abort>;

fn apply_in_transaction(conn: &Connection, payload: &DeltaPayload<'_>) -> AbortResult<()> {
    seed_delta_sets(conn, payload)?;
    if orphaned_reference(conn)? {
        return Err(Abort::FullRebuild);
    }
    detach_child_rows(conn)?;
    refresh_fts_for_delta(conn)?;
    remove_stale_rows(conn, payload)?;
    upsert_files(conn, payload)?;
    upsert_symbols(conn, payload)?;
    insert_child_rows(conn, payload)?;
    apply_mtime_updates(conn, payload.mtime_updates)?;
    crate::db::populate_symbols_fts(conn)?;
    Ok(())
}

/// `temp._delta_file_ids`: previous ids of every file this delta replaces or
/// deletes. `temp._kept_syms` / `temp._removed_sym_ids`: previous symbol ids
/// of those files, split by whether the delta preserves the id.
fn seed_delta_sets(conn: &Connection, payload: &DeltaPayload<'_>) -> AbortResult<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS _delta_file_ids (id INTEGER PRIMARY KEY);
         DELETE FROM temp._delta_file_ids;
         CREATE TEMP TABLE IF NOT EXISTS _kept_syms (id INTEGER PRIMARY KEY);
         DELETE FROM temp._kept_syms;
         CREATE TEMP TABLE IF NOT EXISTS _removed_sym_ids (id INTEGER PRIMARY KEY);
         DELETE FROM temp._removed_sym_ids;",
    )?;
    // Ids the clone already carries for replaced files.
    let mut old_paths: Vec<&str> = Vec::new();
    for (row, id) in payload.rows.iter().zip(payload.file_ids.iter()) {
        let Some(old_id) = old_file_id(conn, &row.rel)? else {
            continue;
        };
        if *id != old_id {
            return Err(Abort::Error(crate::error::EgError::Internal(format!(
                "delta file {} preserves a mismatched file id: {id} vs {old_id}",
                row.rel
            ))));
        }
        old_paths.push(row.rel.as_str());
    }
    for rel in payload.deleted_rels.iter() {
        old_paths.push(rel.as_str());
    }
    for chunk in old_paths.chunks(crate::db::SQL_CHUNK) {
        let placeholders = crate::db::sql_placeholders(chunk.len());
        conn.execute(
            &format!(
                "INSERT INTO temp._delta_file_ids(id)
                 SELECT id FROM files WHERE path IN ({placeholders})
                 ON CONFLICT(id) DO NOTHING"
            ),
            rusqlite::params_from_iter(chunk.iter()),
        )?;
    }
    // Previous symbols of the delta set, minus the ids the delta preserves.
    conn.execute_batch(
        "INSERT INTO temp._removed_sym_ids(id)
         SELECT id FROM symbols
         WHERE file_id IN (SELECT id FROM temp._delta_file_ids)",
    )?;
    let kept: Vec<i64> = payload.fresh_symbols.iter().map(|(_, id)| *id).collect();
    for chunk in kept.chunks(crate::db::SQL_CHUNK) {
        let placeholders = crate::db::sql_placeholders(chunk.len());
        conn.execute(
            &format!(
                "INSERT INTO temp._kept_syms(id)
                 SELECT id FROM temp._removed_sym_ids WHERE id IN ({placeholders})"
            ),
            rusqlite::params_from_iter(chunk.iter()),
        )?;
    }
    conn.execute_batch(
        "DELETE FROM temp._removed_sym_ids
         WHERE id IN (SELECT id FROM temp._kept_syms)",
    )?;
    Ok(())
}

/// Previous `files.id` for one path, when the clone still holds the row.
fn old_file_id(conn: &Connection, rel: &str) -> AbortResult<Option<i64>> {
    match conn.query_row("SELECT id FROM files WHERE path = ?1", [rel], |r| r.get(0)) {
        Ok(id) => Ok(Some(id)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// A carried edge or export whose destination is removed by this delta cannot
/// be repaired in place: the clone would keep a dangling reference, so the
/// caller rebuilds in full.
fn orphaned_reference(conn: &Connection) -> AbortResult<bool> {
    let orphan_edges: bool = conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM edges e
             JOIN symbols s ON s.id = e.src_id
             WHERE e.dst_id IN (SELECT id FROM temp._removed_sym_ids)
               AND s.file_id NOT IN (SELECT id FROM temp._delta_file_ids)
         )",
        [],
        |r| r.get(0),
    )?;
    let orphan_exports: bool = conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM module_exports me
             WHERE me.target_sym_id IN (SELECT id FROM temp._removed_sym_ids)
               AND me.file_id NOT IN (SELECT id FROM temp._delta_file_ids)
         )",
        [],
        |r| r.get(0),
    )?;
    Ok(orphan_edges || orphan_exports)
}

/// Remove every child row owned by the delta set. Edges go by their source
/// symbol, the file-scoped tables by file id. Never `INSERT OR REPLACE`'s
/// destination rows: the orphan check above already proved they survive.
fn detach_child_rows(conn: &Connection) -> AbortResult<()> {
    conn.execute_batch(
        "DELETE FROM edges
         WHERE src_id IN (SELECT id FROM symbols
                          WHERE file_id IN (SELECT id FROM temp._delta_file_ids));
         DELETE FROM unresolved_calls
          WHERE file_id IN (SELECT id FROM temp._delta_file_ids);
         DELETE FROM module_exports
          WHERE file_id IN (SELECT id FROM temp._delta_file_ids);
         DELETE FROM module_stars
          WHERE file_id IN (SELECT id FROM temp._delta_file_ids);
         DELETE FROM class_fields
          WHERE file_id IN (SELECT id FROM temp._delta_file_ids);",
    )?;
    Ok(())
}

/// Drop the FTS rows of every symbol the delta replaces. The shared FTS pass
/// at the end of the transaction re-populates exactly the missing rows, so a
/// preserved symbol whose signature changed is refreshed, and a symbol carried
/// from an untouched file keeps its row untouched.
fn refresh_fts_for_delta(conn: &Connection) -> AbortResult<()> {
    conn.execute_batch(
        "DELETE FROM symbols_fts
          WHERE rowid IN (SELECT id FROM temp._removed_sym_ids);
         DELETE FROM symbols_fts
          WHERE rowid IN (SELECT id FROM symbols
                          WHERE file_id IN (SELECT id FROM temp._delta_file_ids));",
    )?;
    Ok(())
}

/// Delete the previous rows this delta retires: symbols that lost their id,
/// then the deleted files themselves. `foreign_keys = ON` is safe here — the
/// orphan check above proved no carried child still references these.
fn remove_stale_rows(conn: &Connection, payload: &DeltaPayload<'_>) -> AbortResult<()> {
    conn.execute_batch("DELETE FROM symbols WHERE id IN (SELECT id FROM temp._removed_sym_ids);")?;
    for chunk in payload.deleted_rels.chunks(crate::db::SQL_CHUNK) {
        let placeholders = crate::db::sql_placeholders(chunk.len());
        conn.execute(
            &format!("DELETE FROM files WHERE path IN ({placeholders})"),
            rusqlite::params_from_iter(chunk.iter()),
        )?;
    }
    Ok(())
}

/// Upsert one row per delta file with its final id: preserved ids update the
/// clone's row in place, new ids insert. Plain `ON CONFLICT(id) DO UPDATE` —
/// `INSERT OR REPLACE` would delete-then-insert and break the foreign keys the
/// carried rows hold.
fn upsert_files(conn: &Connection, payload: &DeltaPayload<'_>) -> AbortResult<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes, unresolved)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET
           path = excluded.path, size = excluded.size, mtime = excluded.mtime,
           content_hash = excluded.content_hash, parse_status = excluded.parse_status,
           error_nodes = excluded.error_nodes, unresolved = excluded.unresolved",
    )?;
    for (row, id) in payload.rows.iter().zip(payload.file_ids.iter()) {
        stmt.execute(rusqlite::params![
            id,
            row.rel,
            row.size,
            row.mtime,
            row.content_hash,
            row.parse_status,
            row.error_nodes as i64,
            row.unresolved as i64,
        ])?;
    }
    Ok(())
}

/// Upsert the fresh symbols with their final ids.
fn upsert_symbols(conn: &Connection, payload: &DeltaPayload<'_>) -> AbortResult<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end, signature, is_test, return_type)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
           kind = excluded.kind, name = excluded.name, qualname = excluded.qualname,
           file_id = excluded.file_id, file_path = excluded.file_path,
           line_start = excluded.line_start, line_end = excluded.line_end,
           signature = excluded.signature, is_test = excluded.is_test,
           return_type = excluded.return_type",
    )?;
    for (sym, id) in payload.fresh_symbols.iter() {
        stmt.execute(rusqlite::params![
            id,
            sym.kind.as_str(),
            sym.name,
            sym.qualname,
            payload.file_ids[sym.file_idx],
            payload.fresh_paths[sym.file_idx],
            sym.line_start as i64,
            sym.line_end as i64,
            sym.signature,
            i64::from(sym.is_test),
            sym.return_type,
        ])?;
    }
    Ok(())
}

/// Re-insert the child rows the delta owns, through the same prepared-batch
/// primitives the full path uses so the row shapes cannot drift.
fn insert_child_rows(conn: &Connection, payload: &DeltaPayload<'_>) -> AbortResult<()> {
    crate::db::insert_unresolved_calls(
        conn,
        &payload.resolution.unresolved_calls,
        &payload.file_ids,
    )
    .map_err(Abort::Error)?;
    crate::db::insert_class_fields(conn, &payload.resolution.class_fields, &payload.file_ids)
        .map_err(Abort::Error)?;
    crate::db::insert_edge_rows(conn, &payload.edges).map_err(Abort::Error)?;
    let exports: Vec<(usize, &str, &str, i64)> = payload
        .module_exports
        .iter()
        .map(|(f, m, e, t)| (*f, m.as_str(), e.as_str(), *t))
        .collect();
    crate::db::insert_module_exports(conn, &exports, &payload.file_ids).map_err(Abort::Error)?;
    crate::db::insert_module_stars(conn, payload.module_stars, &payload.file_ids)
        .map_err(Abort::Error)?;
    Ok(())
}

/// Refresh the stored mtime of hash-carried files. One chunked statement per
/// 250 pairs: 500 bound parameters stay under SQLite's ceiling.
fn apply_mtime_updates(conn: &Connection, updates: &HashMap<String, i64>) -> AbortResult<()> {
    const PAIRS_PER_STATEMENT: usize = crate::db::SQL_CHUNK / 2;
    let mut pairs: Vec<(&str, i64)> = updates.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    pairs.sort();
    let mut stmt = conn.prepare("UPDATE files SET mtime = ?1 WHERE path = ?2")?;
    for chunk in pairs.chunks(PAIRS_PER_STATEMENT) {
        for (rel, mtime) in chunk {
            stmt.execute(rusqlite::params![mtime, rel])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::{CarriedIndex, NewSymbol, SymbolKind};

    /// An old index with two files: `a.py` (id 1, a caller) and `b.py` (id 2,
    /// the delta file). The planted edge runs from `a.py` into `b.py`'s symbol,
    /// so removing that symbol orphans a carried edge.
    fn old_index(name: &str) -> Connection {
        let dir = crate::db::test_support::temp_root(name);
        let conn = crate::db::create_fresh(&dir).unwrap();
        conn.execute_batch(
            "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes)
             VALUES (1, 'a.py', 1, 1, 0, 'ok', 0), (2, 'b.py', 1, 1, 0, 'ok', 0);
             INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end)
             VALUES (1, 'function', 'caller', 'a.caller', 1, 'a.py', 1, 1),
                    (2, 'function', 'gone', 'b.gone', 2, 'b.py', 1, 1);
             INSERT INTO edges(id, src_id, dst_id, dst_name, kind, confidence, site_line)
             VALUES (1, 1, 2, 'b.gone', 'calls', 'EXTRACTED', 1);",
        )
        .unwrap();
        conn
    }

    fn fresh_symbol(file_idx: usize) -> NewSymbol {
        NewSymbol {
            kind: SymbolKind::Function,
            name: "kept".into(),
            qualname: "b.kept".into(),
            file_idx,
            line_start: 1,
            line_end: 2,
            signature: String::new(),
            is_test: false,
            return_type: String::new(),
        }
    }

    #[test]
    fn b2_apply_delta_orphan_dst_id_triggers_full_rebuild() {
        let conn = old_index("delta-orphan-old-idx");
        let fresh_symbol = fresh_symbol(0);
        let resolution = crate::extract::resolve(Vec::new(), CarriedIndex::default());
        let delta_row = crate::db::FilesRow {
            rel: "b.py".into(),
            size: 1,
            mtime: 2,
            content_hash: 0,
            parse_status: "ok",
            error_nodes: 0,
            unresolved: 0,
        };
        let payload = DeltaPayload {
            deleted_rels: Vec::new(),
            rows: std::slice::from_ref(&delta_row),
            file_ids: vec![2],
            mtime_updates: &HashMap::new(),
            resolution: &resolution,
            fresh_symbols: vec![(&fresh_symbol, 3)],
            fresh_paths: vec!["b.py".into()],
            edges: Vec::new(),
            module_exports: Vec::new(),
            module_stars: &[],
        };
        // The delta removes `b.gone` (id 2) without preserving it, while the
        // carried edge from `a.caller` still points there.
        let outcome = apply_delta(&conn, &payload).unwrap();
        assert_eq!(outcome, DeltaOutcome::NeedsFullRebuild);
        // Nothing may survive the rollback: the clone stays exactly as copied.
        let files: i64 = conn
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(files, 2);
        let syms: i64 = conn
            .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get(0))
            .unwrap();
        assert_eq!(syms, 2);
    }

    #[test]
    fn b2_apply_delta_commits_small_replacement() {
        let conn = old_index("delta-commit-old-idx");
        let fresh_symbol = fresh_symbol(0);
        let resolution = crate::extract::resolve(Vec::new(), CarriedIndex::default());
        let row = crate::db::FilesRow {
            rel: "b.py".into(),
            size: 1,
            mtime: 2,
            content_hash: 0,
            parse_status: "ok",
            error_nodes: 0,
            unresolved: 0,
        };
        let edge = crate::db::EdgeRow {
            src_id: 2,
            dst_id: None,
            dst_name: "missing.target",
            kind: "calls",
            confidence: crate::extract::Confidence::Ambiguous,
            site_line: 1,
        };
        let payload = DeltaPayload {
            deleted_rels: Vec::new(),
            rows: std::slice::from_ref(&row),
            file_ids: vec![2],
            mtime_updates: &HashMap::new(),
            resolution: &resolution,
            fresh_symbols: vec![(&fresh_symbol, 2)],
            fresh_paths: vec!["b.py".into()],
            edges: vec![edge],
            module_exports: Vec::new(),
            module_stars: &[],
        };
        // `b.gone` is replaced by `b.kept` with a PRESERVED id (2), so the
        // carried edge from `a.caller` keeps its destination and the delta
        // must commit.
        let outcome = apply_delta(&conn, &payload).unwrap();
        assert_eq!(outcome, DeltaOutcome::Applied);
        conn.execute_batch("COMMIT").unwrap();
        let syms: i64 = conn
            .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get(0))
            .unwrap();
        assert_eq!(syms, 2, "gone replaced by kept: no row growth");
        let kept: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM symbols WHERE qualname = 'b.kept'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
        // The replaced symbol's FTS row is refreshed, not duplicated.
        let fts: i64 = conn
            .query_row("SELECT COUNT(*) FROM symbols_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fts, 2);
        let edges: i64 = conn
            .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0))
            .unwrap();
        assert_eq!(edges, 2, "the carried edge plus the fresh ambiguous edge");
        drop(conn);
    }
}
