//! Meta-manifest writers: identity, authoritative counts, and the per-edge
//! universe counters, shared by the full-replacement and delta write paths.
//! No filesystem access lives here — the caller owns the connection and
//! the transaction.

use super::*;

/// Authoritative totals for the meta manifest, computed in RAM from the same
/// filtered rows written to SQLite.
#[derive(Debug, PartialEq, Eq)]
struct MetaCounts {
    sym_total: i64,
    edge_total: i64,
    resolved_edge_total: i64,
    internal_unres_total: i64,
    calls_total: i64,
    imports_total: i64,
    inherits_total: i64,
    type_refs_total: i64,
    file_total: i64,
    perr_total: i64,
    unres_total: i64,
}

pub(super) fn write_meta_from_ram(
    conn: &rusqlite::Connection,
    source_rev: &str,
    rows: &[crate::db::FilesRow],
    resolution: &crate::extract::Resolution,
) -> Result<MetaTotals> {
    use crate::db::meta_keys;
    write_meta_identity(conn, source_rev)?;
    let (c, (calls_src, imports_src, inherits_src, all_src)) = compute_ram_meta(rows, resolution);
    for (key, n) in [
        (meta_keys::FILE_COUNT, c.file_total),
        (meta_keys::SYMBOL_COUNT, c.sym_total),
        (meta_keys::EDGE_COUNT, c.edge_total),
        (meta_keys::PARSE_ERROR_COUNT, c.perr_total),
        (meta_keys::EDGE_CALLS, c.calls_total),
        (meta_keys::EDGE_IMPORTS, c.imports_total),
        (meta_keys::EDGE_INHERITS, c.inherits_total),
        (meta_keys::EDGE_TYPE_REFS, c.type_refs_total),
        (meta_keys::UNRESOLVED_CALLEE_COUNT, c.unres_total),
        (meta_keys::RESOLVED_EDGE_COUNT, c.resolved_edge_total),
        (meta_keys::INTERNAL_UNRESOLVED_COUNT, c.internal_unres_total),
        (meta_keys::EDGE_CALLS_SRC_FILES, calls_src),
        (meta_keys::EDGE_IMPORTS_SRC_FILES, imports_src),
        (meta_keys::EDGE_INHERITS_SRC_FILES, inherits_src),
        (meta_keys::EDGE_ALL_SRC_FILES, all_src),
    ] {
        crate::db::set_meta(conn, key, &n.to_string())?;
    }
    Ok(MetaTotals {
        sym_total: c.sym_total,
        edge_total: c.edge_total,
        perr_total: c.perr_total,
        unres_total: c.unres_total,
    })
}

fn compute_ram_meta(
    rows: &[crate::db::FilesRow],
    resolution: &crate::extract::Resolution,
) -> (MetaCounts, (i64, i64, i64, i64)) {
    use crate::extract::EdgeKind;
    let sym_len = resolution.symbols.len();
    let mut edge_total = 0i64;
    let mut resolved_edge_total = 0i64;
    let mut internal_unres_total = 0i64;
    let mut calls_total = 0i64;
    let mut imports_total = 0i64;
    let mut inherits_total = 0i64;
    let mut type_refs_total = 0i64;
    let mut file_mask = vec![0u8; rows.len()];

    for e in &resolution.edges {
        if e.src_idx >= sym_len || e.dst_idx.is_some_and(|d| d >= sym_len) {
            continue;
        }
        edge_total += 1;
        if e.dst_idx.is_some() {
            resolved_edge_total += 1;
        } else {
            internal_unres_total += 1;
        }
        let bit = match e.kind {
            EdgeKind::Calls => {
                calls_total += 1;
                1u8
            }
            EdgeKind::Imports => {
                imports_total += 1;
                2u8
            }
            EdgeKind::Inherits => {
                inherits_total += 1;
                4u8
            }
            EdgeKind::TypeRef => {
                type_refs_total += 1;
                0u8
            }
        };
        if bit != 0 {
            let fidx = resolution.symbols[e.src_idx].file_idx;
            if fidx < file_mask.len() {
                file_mask[fidx] |= bit;
            }
        }
    }

    let mut calls_src = 0i64;
    let mut imports_src = 0i64;
    let mut inherits_src = 0i64;
    let mut all_src = 0i64;
    for m in file_mask {
        if m & 1 != 0 {
            calls_src += 1;
        }
        if m & 2 != 0 {
            imports_src += 1;
        }
        if m & 4 != 0 {
            inherits_src += 1;
        }
        if m != 0 {
            all_src += 1;
        }
    }

    let counts = MetaCounts {
        sym_total: sym_len as i64,
        edge_total,
        resolved_edge_total,
        internal_unres_total,
        calls_total,
        imports_total,
        inherits_total,
        type_refs_total,
        file_total: rows.len() as i64,
        perr_total: rows.iter().filter(|r| r.parse_status != "ok").count() as i64,
        unres_total: rows.iter().map(|r| r.unresolved as i64).sum(),
    };
    (counts, (calls_src, imports_src, inherits_src, all_src))
}

/// Identity and provenance meta: grammar/signature/metrics versions, build
/// time, and the source revision captured before the build transaction opened.
fn write_meta_identity(conn: &rusqlite::Connection, source_rev: &str) -> Result<()> {
    // Millisecond precision keeps consecutive sub-second rebuilds from
    // colliding on the same epoch value.
    let built_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().to_string())
        .unwrap_or_else(|_| "0".into());
    for (key, value) in [
        (
            crate::db::meta_keys::ENGRAM_VERSION,
            env!("CARGO_PKG_VERSION"),
        ),
        (
            crate::db::meta_keys::GRAMMAR_VERSION,
            crate::db::GRAMMAR_VERSION,
        ),
        (
            crate::db::meta_keys::SIGNATURE_VERSION,
            crate::db::SIGNATURE_VERSION,
        ),
        (
            crate::db::meta_keys::METRICS_VERSION,
            crate::db::METRICS_VERSION,
        ),
        (crate::db::meta_keys::BUILT_AT, built_at.as_str()),
        (crate::db::meta_keys::SOURCE_REV, source_rev),
        (crate::db::meta_keys::CO_CHANGE_HEAD, source_rev),
    ] {
        crate::db::set_meta(conn, key, value)?;
    }
    Ok(())
}

#[cfg(test)]
/// One scan per table instead of one query per count (A3).
fn meta_counts(conn: &rusqlite::Connection) -> Result<MetaCounts> {
    let sym_total: i64 = conn.query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get(0))?;
    let (edge_total, calls_total, imports_total, inherits_total) = conn.query_row(
        &format!(
            "SELECT COUNT(*),
            COALESCE(SUM(kind = '{}'), 0),
            COALESCE(SUM(kind = '{}'), 0),
            COALESCE(SUM(kind = '{}'), 0)
     FROM edges",
            crate::extract::EdgeKind::Calls.as_str(),
            crate::extract::EdgeKind::Imports.as_str(),
            crate::extract::EdgeKind::Inherits.as_str()
        ),
        [],
        crate::db::ints4,
    )?;
    let type_refs_total: i64 = conn.query_row(
        &format!(
            "SELECT COALESCE(SUM(kind = '{}'), 0) FROM edges",
            crate::extract::EdgeKind::TypeRef.as_str()
        ),
        [],
        |r| r.get(0),
    )?;
    let resolved_edge_total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM edges WHERE dst_id IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    let internal_unres_total: i64 = conn
        .query_row("SELECT COUNT(*) FROM edges WHERE dst_id IS NULL", [], |r| {
            r.get(0)
        })
        .unwrap_or(0);
    let (file_total, perr_total, unres_total) = conn.query_row(
        "SELECT COUNT(*),
            COALESCE(SUM(parse_status != 'ok'), 0),
            COALESCE(SUM(unresolved), 0)
     FROM files",
        [],
        crate::db::ints3,
    )?;
    Ok(MetaCounts {
        sym_total,
        edge_total,
        resolved_edge_total,
        internal_unres_total,
        calls_total,
        imports_total,
        inherits_total,
        type_refs_total,
        file_total,
        perr_total,
        unres_total,
    })
}

#[cfg(test)]
fn meta_universe_sql(conn: &rusqlite::Connection) -> Result<(i64, i64, i64, i64)> {
    let (calls, imports, inherits) = (
        crate::extract::EdgeKind::Calls,
        crate::extract::EdgeKind::Imports,
        crate::extract::EdgeKind::Inherits,
    );
    conn.query_row(
        &format!(
            "SELECT COUNT(DISTINCT CASE WHEN e.kind = '{}' THEN s.file_path END),
            COUNT(DISTINCT CASE WHEN e.kind = '{}' THEN s.file_path END),
            COUNT(DISTINCT CASE WHEN e.kind = '{}' THEN s.file_path END),
            COUNT(DISTINCT CASE WHEN e.kind IN ('{}','{}','{}') THEN s.file_path END)
     FROM edges e JOIN symbols s ON s.id = e.src_id",
            calls.as_str(),
            imports.as_str(),
            inherits.as_str(),
            calls.as_str(),
            imports.as_str(),
            inherits.as_str()
        ),
        [],
        crate::db::ints4,
    )
    .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::{Confidence, EdgeKind, NewEdge, NewSymbol, Resolution, SymbolKind};

    #[test]
    fn ram_meta_counts_and_universe_match_sql_queries() {
        let conn = rusqlite::Connection::open_in_memory().expect("in-memory sqlite");
        conn.execute_batch(include_str!("../../schema/index.sql"))
            .expect("schema");
        let rows = vec![
            crate::db::FilesRow {
                rel: "a.rs".into(),
                size: 10,
                mtime: 1,
                content_hash: 1,
                parse_status: "ok",
                error_nodes: 0,
                unresolved: 2,
                is_test: false,
                churn: 0,
            },
            crate::db::FilesRow {
                rel: "b.rs".into(),
                size: 20,
                mtime: 2,
                content_hash: 2,
                parse_status: "partial",
                error_nodes: 1,
                unresolved: 1,
                is_test: false,
                churn: 0,
            },
        ];
        let sym_a = NewSymbol {
            kind: SymbolKind::Function,
            name: "fa".into(),
            qualname: "a.fa".into(),
            file_idx: 0,
            line_start: 1,
            line_end: 2,
            ..Default::default()
        };
        let sym_b = NewSymbol {
            kind: SymbolKind::Function,
            name: "fb".into(),
            qualname: "b.fb".into(),
            file_idx: 1,
            line_start: 1,
            line_end: 2,
            ..Default::default()
        };
        let res = Resolution {
            symbols: vec![sym_a, sym_b],
            existing_ids: vec![None, None],
            edges: vec![
                NewEdge {
                    src_idx: 0,
                    dst_idx: Some(1),
                    dst_name: "b.fb".into(),
                    kind: EdgeKind::Calls,
                    confidence: Confidence::Extracted,
                    site_line: 3,
                },
                NewEdge {
                    src_idx: 0,
                    dst_idx: None,
                    dst_name: "ambig".into(),
                    kind: EdgeKind::Imports,
                    confidence: Confidence::Ambiguous,
                    site_line: 1,
                },
                NewEdge {
                    src_idx: 1,
                    dst_idx: Some(0),
                    dst_name: "a.fa".into(),
                    kind: EdgeKind::TypeRef,
                    confidence: Confidence::Extracted,
                    site_line: 4,
                },
            ],
            unresolved_calls: vec![],
            unresolved_per_file: vec![2, 1],
            class_fields: vec![],
            module_exports: vec![],
            module_stars: vec![],
            stats: Default::default(),
        };
        let file_ids = crate::db::insert_files(&conn, &rows).expect("files");
        let file_paths: Vec<String> = rows.iter().map(|r| r.rel.clone()).collect();
        let sym_ids =
            crate::db::insert_symbols(&conn, &res.symbols, &file_ids, &file_paths).expect("syms");
        let edge_rows: Vec<crate::db::EdgeRow<'_>> = res
            .edges
            .iter()
            .map(|e| crate::db::EdgeRow {
                src_id: sym_ids[e.src_idx],
                dst_id: e.dst_idx.map(|d| sym_ids[d]),
                dst_name: e.dst_name.as_str(),
                kind: e.kind.as_str(),
                confidence: e.confidence,
                site_line: e.site_line,
            })
            .collect();
        crate::db::insert_edge_rows(&conn, &edge_rows).expect("edges");
        let (ram_counts, ram_universe) = compute_ram_meta(&rows, &res);
        let sql_counts = meta_counts(&conn).expect("sql counts");
        let sql_universe = meta_universe_sql(&conn).expect("sql universe");
        assert_eq!(ram_counts, sql_counts);
        assert_eq!(ram_universe, sql_universe);
    }
}
