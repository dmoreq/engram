//! Index writing and finishing: row inserts, carry-forward, FTS population,
//! meta counts/identity/universe, and the resolved-index swap.

use super::*;

/// Written totals plus the DB phase wall time, or the signal that the caller
/// must rebuild in full (a carried row lost its destination, or the delta
/// writer's clone gate refused).
pub(super) enum WriteOutcome {
    Committed(MetaTotals, f64),
    NeedsFullRebuild,
}

/// Write the new index, publish it atomically, and report its SQL totals.
pub(super) fn write_index(
    prep: &BuildPrep,
    rows: &[crate::db::FilesRow],
    planned: &PlannedBuild,
    source_rev: &str,
) -> Result<WriteOutcome> {
    let t0 = Instant::now();
    let conn = crate::db::create_fresh(&prep.root)?;
    // ATTACH before BEGIN: the carry-forward pass reads the previous database,
    // and a DETACH inside a write transaction that read it is refused.
    let has_carried = !prep.cls.carried.is_empty();
    if has_carried {
        crate::db::attach_old_index(&conn, &prep.root)?;
    }
    conn.execute_batch("BEGIN")?;
    if !write_rows(&conn, prep, rows, planned, has_carried)? {
        // A carried edge or export points at a symbol this delta removed.
        // Dropping the connection rolls the transaction back; the published
        // index is untouched and the caller rebuilds in full.
        drop(conn);
        crate::db::discard_new_index(&prep.root)?;
        return Ok(WriteOutcome::NeedsFullRebuild);
    }
    write_fts_indexes(&conn)?;
    crate::db::create_secondary_indexes(&conn)?;
    let totals = write_meta_counts(&conn, source_rev)?;
    write_meta_universe(&conn)?;
    conn.execute_batch("COMMIT")?;
    conn.close()
        .map_err(|(_, e)| crate::error::EgError::from(e))?;
    crate::db::publish_new_index(&prep.root)?;
    Ok(WriteOutcome::Committed(totals, t0.elapsed().as_secs_f64()))
}

/// Insert every row of the new index inside the caller's transaction. Returns
/// `false` when a carried edge or export lost its destination.
fn write_rows(
    conn: &rusqlite::Connection,
    prep: &BuildPrep,
    rows: &[crate::db::FilesRow],
    planned: &PlannedBuild,
    has_carried: bool,
) -> Result<bool> {
    let resolution = &planned.resolution;
    if has_carried {
        let unchanged = carry_forward_rows(&prep.cls, &prep.old_map);
        crate::db::carry_forward_prefix(conn, &unchanged)?;
    }
    let fresh_file_ids = crate::db::insert_files_with_ids(
        conn,
        rows,
        &planned.preserved.files,
        prep.max_old_file_id + 1,
    )?;

    // Symbols: fresh rows insert (with preserved ids where they matched);
    // carried rows keep their previous ids.
    let (fresh_symbols, fresh_pos) = split_fresh_symbols(resolution, &planned.preserved);
    let fresh_paths: Vec<String> = rows.iter().map(|r| r.rel.clone()).collect();
    let fresh_sym_ids = crate::db::insert_symbols_with_ids(
        conn,
        &fresh_symbols,
        &fresh_file_ids,
        &fresh_paths,
        prep.max_old_sym_id + 1,
    )?;

    if has_carried {
        // Before any fresh child row: carried edges keep their previous ids,
        // and a fresh auto-allocated id would collide with them. The anti-join
        // sees every fresh symbol either way, because symbols are complete.
        let drops = crate::db::carry_forward_edges_and_exports(conn)?;
        if drops.any() {
            return Ok(false);
        }
    }

    // Schema v6 / Amendment 19: unresolved edge sites per fresh file, so a
    // later build can re-extract exactly the files whose gaps a new symbol
    // could heal.
    crate::db::insert_unresolved_calls(conn, &resolution.unresolved_calls, &fresh_file_ids)?;
    crate::db::insert_class_fields(conn, &resolution.class_fields, &fresh_file_ids)?;

    // Edges: endpoints map fresh -> inserted id, carried -> previous row id.
    let edge_rows = edge_rows_for(resolution, &fresh_pos, &fresh_sym_ids);
    crate::db::insert_edge_rows(conn, &edge_rows)?;
    let export_rows: Vec<(usize, &str, &str, i64)> = resolution
        .module_exports
        .iter()
        .filter_map(|e| {
            let target_id =
                resolve_sym_id(e.target_sym_idx, &fresh_pos, &fresh_sym_ids, resolution)?;
            Some((
                e.file_idx,
                e.module_qualname.as_str(),
                e.exported_name.as_str(),
                target_id,
            ))
        })
        .collect();
    crate::db::insert_module_exports(conn, &export_rows, &fresh_file_ids)?;
    crate::db::insert_module_stars(conn, &resolution.module_stars, &fresh_file_ids)?;
    Ok(true)
}

fn carry_forward_rows(
    cls: &Classified,
    old_map: &HashMap<String, crate::db::FileStat>,
) -> Vec<crate::db::CarryRow> {
    cls.carried
        .iter()
        .filter_map(|rel| {
            old_map.get(rel).map(|stat| {
                let current_mtime = cls.mtime_updates.get(rel).copied().unwrap_or(stat.mtime);
                crate::db::CarryRow {
                    rel: rel.clone(),
                    old_mtime: stat.mtime,
                    size: stat.size,
                    current_mtime,
                }
            })
        })
        .collect()
}

/// One fresh symbol with the id to reuse, aligned with its position in the
/// inserted batch.
type FreshSymbol<'a> = (&'a crate::extract::NewSymbol, Option<i64>);

fn split_fresh_symbols<'a>(
    resolution: &'a crate::extract::Resolution,
    preserved: &crate::build::diff::PreservedIdMap,
) -> (Vec<FreshSymbol<'a>>, Vec<Option<usize>>) {
    let fresh_sym_count = resolution
        .existing_ids
        .iter()
        .filter(|e| e.is_none())
        .count();
    let mut fresh_symbols = Vec::with_capacity(fresh_sym_count);
    let mut fresh_pos = Vec::with_capacity(resolution.symbols.len());
    for (i, (sym, existing)) in resolution
        .symbols
        .iter()
        .zip(&resolution.existing_ids)
        .enumerate()
    {
        if existing.is_none() {
            fresh_pos.push(Some(fresh_symbols.len()));
            fresh_symbols.push((sym, preserved.symbols.get(i).copied().flatten()));
        } else {
            fresh_pos.push(None);
        }
    }
    (fresh_symbols, fresh_pos)
}

fn edge_rows_for<'a>(
    resolution: &'a crate::extract::Resolution,
    fresh_pos: &[Option<usize>],
    fresh_sym_ids: &[i64],
) -> Vec<crate::db::EdgeRow<'a>> {
    let mut edge_rows = Vec::with_capacity(resolution.edges.len());
    for e in &resolution.edges {
        let src_id = match resolve_sym_id(e.src_idx, fresh_pos, fresh_sym_ids, resolution) {
            Some(id) => id,
            None => continue,
        };
        let dst_id = e
            .dst_idx
            .and_then(|d| resolve_sym_id(d, fresh_pos, fresh_sym_ids, resolution));
        if e.dst_idx.is_some() && dst_id.is_none() {
            continue; // defensive: unmapped endpoint (should not happen)
        }
        edge_rows.push(crate::db::EdgeRow {
            src_id,
            dst_id,
            dst_name: e.dst_name.as_str(),
            kind: e.kind.as_str(),
            confidence: e.confidence,
            site_line: e.site_line,
        });
    }
    edge_rows
}

pub(super) fn write_fts_indexes(conn: &rusqlite::Connection) -> Result<()> {
    crate::db::populate_symbols_fts(conn)
}

/// Authoritative SQL totals for the meta manifest, one scan per table (A3).
struct MetaCounts {
    sym_total: i64,
    edge_total: i64,
    calls_total: i64,
    imports_total: i64,
    inherits_total: i64,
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
    // Keys come from `db::meta_keys`, the same vocabulary the pre-counter
    // fallback registers in `db::meta_counters`.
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
        (meta_keys::UNRESOLVED_CALLEE_COUNT, c.unres_total),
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
        calls_total,
        imports_total,
        inherits_total,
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

/// The `eg: built index: ...` stats line shared by the full build and the
/// no-op path (which passes zero write-phase timings), so the field contract
/// stays byte-identical across both branches.
pub(super) fn built_index_line(prep: &BuildPrep, totals: &MetaTotals, secs: PhaseSecs) -> String {
    // CPU seconds are measured by the G1 harness (/usr/bin/time -l); the
    // binary reports wall + per-phase timings (std-only constraint).
    // Amendment 11c: parse= is the parallel phase's wall time and extract= the
    // summed per-worker extraction time — the two overlap on parallel builds.
    format!(
        "eg: built index: files={total} symbols={symbols} edges={edges} parse_errors={perr} unresolved={unres} carried={carried} wall={wall:.2}s (walk={w:.2}s parse={p:.2}s extract={e:.2}s db={d:.2}s)",
        total = prep.stats.files.len(),
        symbols = totals.sym_total,
        edges = totals.edge_total,
        perr = totals.perr_total,
        unres = totals.unres_total,
        carried = prep.cls.carried.len(),
        wall = prep.opts.started.elapsed().as_secs_f64(),
        w = prep.opts.walk_secs,
        p = secs.parse,
        e = secs.extract,
        d = secs.db,
    )
}

fn resolve_sym_id(
    sym_idx: usize,
    fresh_pos: &[Option<usize>],
    fresh_sym_ids: &[i64],
    resolution: &crate::extract::Resolution,
) -> Option<i64> {
    match fresh_pos.get(sym_idx).copied().flatten() {
        Some(p) => fresh_sym_ids.get(p).copied(),
        None => resolution.existing_ids.get(sym_idx).copied().flatten(),
    }
}
