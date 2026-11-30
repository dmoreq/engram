//! Index writing and finishing: row inserts, carry-forward, FTS population,
//! meta counts/identity/universe, and the resolved-index swap.

use super::*;
use meta::*;

/// Written totals plus the DB phase wall time, or the signal that the caller
/// must rebuild in full (a carried row lost its destination, or the delta
/// writer's clone gate refused).
pub(super) enum WriteOutcome {
    Committed(MetaTotals, f64, &'static str),
    NeedsFullRebuild,
}

/// Write the new index, publish it atomically, and report its SQL totals.
/// Small deltas mutate a copy-on-write clone in place; everything else
/// replaces the database wholesale.
pub(super) fn write_index(
    prep: &BuildPrep,
    rows: &[crate::db::FilesRow],
    planned: &PlannedBuild,
    source_rev: &str,
    co_plan: &cochange::CoChangePlan,
    lock: &crate::db::BuildLock,
) -> Result<WriteOutcome> {
    let t0 = Instant::now();
    if let Some(outcome) = write_delta_clone(
        DeltaWriteCtx {
            prep,
            rows,
            planned,
            source_rev,
            co_plan,
            lock,
        },
        t0,
    )? {
        return Ok(outcome);
    }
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
    write_co_changes(&conn, co_plan, has_carried)?;
    write_fts_indexes(&conn)?;
    crate::db::create_secondary_indexes(&conn)?;
    let totals = write_meta_counts(&conn, source_rev)?;
    write_meta_universe(&conn)?;
    conn.execute_batch("COMMIT")?;
    conn.close()
        .map_err(|(_, e)| crate::error::EgError::from(e))?;
    crate::db::publish_new_index(&prep.root)?;
    Ok(WriteOutcome::Committed(
        totals,
        t0.elapsed().as_secs_f64(),
        "full",
    ))
}

struct DeltaWriteCtx<'a> {
    prep: &'a BuildPrep,
    rows: &'a [crate::db::FilesRow],
    planned: &'a PlannedBuild,
    source_rev: &'a str,
    co_plan: &'a cochange::CoChangePlan,
    lock: &'a crate::db::BuildLock,
}

/// One delta write: `None` = the clone was refused, fall back to the fresh
/// path; `Some(outcome)` = the write is done either way.
fn write_delta_clone(dctx: DeltaWriteCtx<'_>, started: Instant) -> Result<Option<WriteOutcome>> {
    let DeltaWriteCtx {
        prep,
        rows,
        planned,
        source_rev,
        co_plan,
        lock,
    } = dctx;
    if prep.opts.force {
        // `--force` re-extracts everything; a clone would carry stale rows.
        return Ok(None);
    }
    let Some(conn) = crate::db::open_delta_clone(
        &prep.root,
        lock,
        prep.cls.fresh.len(),
        prep.stats.files.len(),
    )?
    else {
        return Ok(None);
    };
    let payload = delta_payload(prep, rows, planned);
    match crate::db::apply_delta(&conn, &payload) {
        Ok(crate::db::DeltaOutcome::Applied) => {}
        Ok(crate::db::DeltaOutcome::NeedsFullRebuild) => {
            drop(conn);
            crate::db::discard_new_index(&prep.root)?;
            return Ok(Some(WriteOutcome::NeedsFullRebuild));
        }
        Err(err) => {
            drop(conn);
            crate::db::discard_new_index(&prep.root)?;
            return Err(err);
        }
    }
    if let cochange::CoChangePlan::Fresh(co_rows) = co_plan {
        conn.execute("DELETE FROM co_changes", [])?;
        insert_co_change_rows(&conn, co_rows)?;
    }
    // The clone already carries the secondary indexes (they came with the
    // published database); re-running CREATE INDEX would fail on the name.
    let totals = write_meta_counts(&conn, source_rev)?;
    write_meta_universe(&conn)?;
    conn.execute_batch("COMMIT")?;
    conn.close()
        .map_err(|(_, e)| crate::error::EgError::from(e))?;
    crate::db::publish_new_index(&prep.root)?;
    Ok(Some(WriteOutcome::Committed(
        totals,
        started.elapsed().as_secs_f64(),
        "delta",
    )))
}

/// Map the planned build onto the delta writer's payload: every id concrete,
/// every child row pre-mapped, so the writer only executes SQL. Allocation
/// mirrors the full path: preserved id when one matched, otherwise a fresh id
/// above the previous maximum.
fn delta_payload<'a>(
    prep: &'a BuildPrep,
    rows: &'a [crate::db::FilesRow],
    planned: &'a PlannedBuild,
) -> crate::db::DeltaPayload<'a> {
    let resolution = &planned.resolution;
    let mut next_file_id = prep.max_old_file_id + 1;
    let file_ids: Vec<i64> = rows
        .iter()
        .map(|row| match planned.preserved.files.get(&row.rel) {
            Some(kept) => *kept,
            None => {
                let allocated = next_file_id;
                next_file_id += 1;
                allocated
            }
        })
        .collect();
    let mut next_sym_id = prep.max_old_sym_id + 1;
    let mut fresh_pos: Vec<Option<usize>> = Vec::with_capacity(resolution.symbols.len());
    let mut fresh_symbols: Vec<(&crate::extract::NewSymbol, i64)> = Vec::new();
    for (i, (sym, existing)) in resolution
        .symbols
        .iter()
        .zip(&resolution.existing_ids)
        .enumerate()
    {
        if existing.is_some() {
            fresh_pos.push(None);
            continue;
        }
        fresh_pos.push(Some(fresh_symbols.len()));
        let id = planned
            .preserved
            .symbols
            .get(i)
            .copied()
            .flatten()
            .unwrap_or_else(|| {
                let allocated = next_sym_id;
                next_sym_id += 1;
                allocated
            });
        fresh_symbols.push((sym, id));
    }
    let fresh_sym_ids: Vec<i64> = fresh_symbols.iter().map(|(_, id)| *id).collect();
    let fresh_paths: Vec<String> = rows.iter().map(|r| r.rel.clone()).collect();
    let edge_rows = edge_rows_for(resolution, &fresh_pos, &fresh_sym_ids);
    let module_exports: Vec<(usize, String, String, i64)> = resolution
        .module_exports
        .iter()
        .filter_map(|e| {
            let target_id =
                resolve_sym_id(e.target_sym_idx, &fresh_pos, &fresh_sym_ids, resolution)?;
            Some((
                e.file_idx,
                e.module_qualname.clone(),
                e.exported_name.clone(),
                target_id,
            ))
        })
        .collect();
    crate::db::DeltaPayload {
        deleted_rels: prep.deleted_paths(),
        rows,
        file_ids,
        mtime_updates: &prep.cls.mtime_updates,
        resolution,
        fresh_symbols,
        fresh_paths,
        edges: edge_rows,
        module_exports,
        module_stars: &resolution.module_stars,
    }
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

fn write_co_changes(
    conn: &rusqlite::Connection,
    co_plan: &cochange::CoChangePlan,
    has_carried: bool,
) -> Result<()> {
    match co_plan {
        cochange::CoChangePlan::CarryForward if has_carried => {
            crate::db::carry_forward_co_changes(conn)
        }
        cochange::CoChangePlan::CarryForward => Ok(()),
        cochange::CoChangePlan::Fresh(rows) => insert_co_change_rows(conn, rows),
    }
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
