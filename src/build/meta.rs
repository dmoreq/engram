//! Meta-manifest writers: identity, authoritative counts, and the per-edge
//! universe counters, shared by the full-replacement and delta write paths.
//! No filesystem access lives here — the caller owns the connection and
//! the transaction.

use super::*;

/// Authoritative SQL totals for the meta manifest, one scan per table (A3).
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

pub(super) fn write_meta_counts(
    conn: &rusqlite::Connection,
    source_rev: &str,
) -> Result<MetaTotals> {
    use crate::db::meta_keys;
    // Meta manifest; counts are authoritative SQL totals over the whole index.
    // Keys come from `db::meta_keys`.
    write_meta_identity(conn, source_rev)?;
    let c = meta_counts(conn)?;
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
    ] {
        crate::db::set_meta(conn, key, &n.to_string())?;
    }
    // Authoritative totals for the stats line.
    Ok(MetaTotals {
        sym_total: c.sym_total,
        edge_total: c.edge_total,
        perr_total: c.perr_total,
        unres_total: c.unres_total,
    })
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

pub(super) fn write_meta_universe(conn: &rusqlite::Connection) -> Result<()> {
    // files per kind plus the union; old indexes fall back to an edge scan.
    let (calls, imports, inherits) = (
        crate::extract::EdgeKind::Calls,
        crate::extract::EdgeKind::Imports,
        crate::extract::EdgeKind::Inherits,
    );
    let (calls_src, imports_src, inherits_src, all_src) = conn.query_row(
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
    )?;
    for (key, n) in [
        (crate::db::meta_keys::EDGE_CALLS_SRC_FILES, calls_src),
        (crate::db::meta_keys::EDGE_IMPORTS_SRC_FILES, imports_src),
        (crate::db::meta_keys::EDGE_INHERITS_SRC_FILES, inherits_src),
        (crate::db::meta_keys::EDGE_ALL_SRC_FILES, all_src),
    ] {
        crate::db::set_meta(conn, key, &n.to_string())?;
    }
    Ok(())
}
