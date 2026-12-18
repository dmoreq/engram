//! Index writing and finishing: full atomic replacement, FTS population,
//! meta counts/identity/universe, and the resolved-index swap.

use super::*;
use meta::*;

/// Write the new index, publish it atomically, and report its SQL totals.
pub(super) fn write_index(
    prep: &BuildPrep,
    rows: &[crate::db::FilesRow],
    resolution: &crate::extract::Resolution,
    source_rev: &str,
    co_rows: &[cochange::CoChangeRow],
    carried_embeddings: &[crate::db::CarriedEmbedding],
) -> Result<(MetaTotals, f64)> {
    let t0 = Instant::now();
    let pre_paths: Vec<String> = rows.iter().map(|r| r.rel.clone()).collect();
    let unchanged_files: Vec<bool> = rows
        .iter()
        .map(|r| {
            prep.old_map.get(&r.rel).is_some_and(|old| {
                old.size == r.size && old.mtime == r.mtime && old.content_hash == r.content_hash
            })
        })
        .collect();
    let pre_sym_ids: Vec<i64> = (1..=resolution.symbols.len() as i64).collect();
    let embed_rows = embed::carry_forward_embeddings(
        &prep.root,
        &resolution.symbols,
        &pre_paths,
        &unchanged_files,
        &pre_sym_ids,
        carried_embeddings,
    );
    let conn = crate::db::create_fresh(&prep.root)?;
    conn.execute_batch("BEGIN")?;
    let (_file_paths, sym_ids) = write_rows(&conn, rows, resolution)?;
    debug_assert_eq!(sym_ids, pre_sym_ids);
    crate::db::insert_symbol_embeddings(&conn, &embed_rows)?;
    insert_co_change_rows(&conn, co_rows)?;
    crate::db::populate_symbols_fts_direct(&conn, &resolution.symbols, &_file_paths)?;
    crate::db::create_secondary_indexes(&conn)?;
    plan::record_resolved_reuse_outcomes(&prep.root, &conn);
    let totals = write_meta_from_ram(&conn, source_rev, rows, resolution)?;
    conn.execute_batch("COMMIT")?;
    conn.close()
        .map_err(|(_, e)| crate::error::EgError::from(e))?;
    crate::db::publish_new_index(&prep.root)?;
    crate::db::evict_mcp_cache(Some(&prep.root));
    Ok((totals, t0.elapsed().as_secs_f64()))
}

fn write_rows(
    conn: &rusqlite::Connection,
    rows: &[crate::db::FilesRow],
    resolution: &crate::extract::Resolution,
) -> Result<(Vec<String>, Vec<i64>)> {
    let file_ids = crate::db::insert_files(conn, rows)?;
    let file_paths: Vec<String> = rows.iter().map(|r| r.rel.clone()).collect();
    let sym_ids = crate::db::insert_symbols(conn, &resolution.symbols, &file_ids, &file_paths)?;
    crate::db::insert_unresolved_calls(conn, &resolution.unresolved_calls, &file_ids)?;
    crate::db::insert_class_fields(conn, &resolution.class_fields, &file_ids)?;

    let edge_rows: Vec<crate::db::EdgeRow<'_>> = resolution
        .edges
        .iter()
        .filter_map(|e| {
            let src_id = sym_ids.get(e.src_idx).copied()?;
            let dst_id = match e.dst_idx {
                Some(d) => Some(sym_ids.get(d).copied()?),
                None => None,
            };
            Some(crate::db::EdgeRow {
                src_id,
                dst_id,
                dst_name: e.dst_name.as_str(),
                kind: e.kind.as_str(),
                confidence: e.confidence,
                site_line: e.site_line,
            })
        })
        .collect();
    crate::db::insert_edge_rows(conn, &edge_rows)?;

    let export_rows: Vec<(usize, &str, &str, i64)> = resolution
        .module_exports
        .iter()
        .filter_map(|e| {
            let target_id = sym_ids.get(e.target_sym_idx).copied()?;
            Some((
                e.file_idx,
                e.module_qualname.as_str(),
                e.exported_name.as_str(),
                target_id,
            ))
        })
        .collect();
    crate::db::insert_module_exports(conn, &export_rows, &file_ids)?;
    crate::db::insert_module_stars(conn, &resolution.module_stars, &file_ids)?;
    Ok((file_paths, sym_ids))
}

fn insert_co_change_rows(
    conn: &rusqlite::Connection,
    rows: &[cochange::CoChangeRow],
) -> Result<()> {
    crate::db::insert_co_changes(
        conn,
        rows.iter().map(|r| {
            (
                r.src_path.as_str(),
                r.dst_path.as_str(),
                r.co_count,
                r.src_commits,
                r.prob,
            )
        }),
    )
}

/// The `eg: built index: ...` stats line shared by the full build and the
/// no-op path (which passes zero write-phase timings), so the field contract
/// stays byte-identical across both branches.
pub(super) fn built_index_line(prep: &BuildPrep, totals: &MetaTotals, secs: PhaseSecs) -> String {
    format!(
        "eg: built index: files={total} symbols={symbols} edges={edges} parse_errors={perr} unresolved={unres} carried={carried} wall={wall:.2}s (walk={w:.2}s parse={p:.2}s extract={e:.2}s db={d:.2}s)",
        total = prep.stats.files.len(),
        symbols = totals.sym_total,
        edges = totals.edge_total,
        perr = totals.perr_total,
        unres = totals.unres_total,
        carried = prep.carried_count,
        wall = prep.opts.started.elapsed().as_secs_f64(),
        w = prep.opts.walk_secs,
        p = secs.parse,
        e = secs.extract,
        d = secs.db,
    )
}
