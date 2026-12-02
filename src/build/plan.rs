//! Build planning and preparation: no-op classification and finalization.

use super::*;

mod hints;
pub(in crate::build) use hints::*;

/// Finalize the full build: mine/reuse co-changes, write the atomic index,
/// journal telemetry, and emit reuse/memory hints.
pub(super) fn finish_index(
    prep: &mut BuildPrep,
    fe: FreshExtract,
    resolution: crate::extract::Resolution,
    parse_secs: f64,
    resolve_secs: f64,
) -> Result<(String, String, usize)> {
    let FreshExtract {
        mut rows,
        secs: extract_secs,
        ..
    } = fe;
    let source_rev = crate::db::read_head_sha(&prep.root);
    let indexed_files: HashSet<&str> = prep.stats.files.iter().map(|f| f.rel.as_str()).collect();
    let co_rows = cochange::plan_co_changes(
        &prep.root,
        prep.old.as_ref(),
        prep.opts.force,
        &source_rev,
        &indexed_files,
    );
    for (row, unresolved) in rows.iter_mut().zip(&resolution.unresolved_per_file) {
        row.unresolved = *unresolved;
    }
    // Own the old read connection and close it before any DB write: Windows
    // refuses the atomic rename in publish_new_index while a handle on
    // index.db is still open (ERROR_ACCESS_DENIED).
    let is_incremental = !prep.opts.force && !prep.old_map.is_empty();
    let old_sym_qualnames = if is_incremental {
        prep.old
            .as_ref()
            .and_then(|c| load_old_qualnames(c).ok())
            .unwrap_or_default()
    } else {
        HashSet::new()
    };
    drop(prep.old.take());
    let (totals, db_secs) = write_index(prep, &rows, &resolution, &source_rev, &co_rows)?;
    let total_files = prep.stats.files.len();
    crate::journal::record_result(
        crate::journal::OutcomeCounts::uniform(total_files),
        false,
        0,
    );
    crate::journal::set_build_stats(crate::journal::BuildJournalStats {
        mode: "full",
        delta_files: total_files,
        propagated_files: 0,
        carried_files: 0,
        walk_ms: prep.opts.walk_secs * 1000.0,
        parse_ms: parse_secs * 1000.0,
        resolve_ms: resolve_secs * 1000.0,
        db_ms: db_secs * 1000.0,
    });
    let stdout_line = built_index_line(
        prep,
        &totals,
        PhaseSecs {
            parse: parse_secs,
            extract: extract_secs,
            db: db_secs,
        },
    );
    let stderr_hints =
        incremental_reuse_hints(prep, &resolution, &old_sym_qualnames, is_incremental);
    let mem_hints = incremental_memory_hints(prep, is_incremental);
    let mut stderr = skipped_notice(&prep.stats);
    stderr.push_str(&stderr_hints);
    stderr.push_str(&mem_hints);
    Ok((stdout_line, stderr, total_files))
}

fn incremental_reuse_hints(
    prep: &BuildPrep,
    resolution: &crate::extract::Resolution,
    old_sym_qualnames: &HashSet<String>,
    is_incremental: bool,
) -> String {
    if !is_incremental {
        return String::new();
    }
    let mut new_names = HashSet::new();
    for s in &resolution.symbols {
        if !s.is_test && !old_sym_qualnames.contains(&s.qualname) {
            new_names.insert(s.name.clone());
            new_names.insert(s.qualname.clone());
        }
    }
    if new_names.is_empty() {
        return String::new();
    }
    let Ok(conn) = crate::db::open_for_query(&prep.root) else {
        return String::new();
    };
    let ctx = crate::query::QueryCtx {
        conn: &conn,
        root: &prep.root,
    };
    let Ok(hints) = crate::query::reuse::detect_hints(&ctx, &new_names) else {
        return String::new();
    };
    if hints.is_empty() {
        String::new()
    } else {
        hints.join("\n") + "\n"
    }
}

/// Walk, probe the previous index, and classify unchanged vs changed files.
pub(super) fn prepare_build(
    root: &Path,
    force: bool,
    max_parse_error_rate: f64,
    started: Instant,
) -> Result<BuildPrep> {
    crate::db::reject_tracked_eg_dir(root)?;
    let t0 = Instant::now();
    let stats = crate::walk::walk(root, &crate::walk::source_exts())?;
    let opts = BuildOpts {
        force,
        max_parse_error_rate,
        started,
        walk_secs: t0.elapsed().as_secs_f64(),
    };
    let old = if force {
        None
    } else {
        crate::db::probe_old(root)?
    };
    let old_map = match &old {
        Some(c) => crate::db::old_files(c)?,
        None => Default::default(),
    };
    let (changed_paths, unchanged_count) = classify(&stats, &old_map);
    Ok(BuildPrep {
        opts,
        stats,
        root: root.to_path_buf(),
        old,
        old_map,
        changed_paths,
        unchanged_count,
        carried_count: 0,
    })
}

fn load_old_qualnames(conn: &rusqlite::Connection) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT qualname FROM symbols")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
}

fn has_deleted(
    stats: &crate::walk::WalkStats,
    old_map: &HashMap<String, crate::db::FileStat>,
) -> bool {
    let current: HashSet<&str> = stats.files.iter().map(|f| f.rel.as_str()).collect();
    old_map.keys().any(|rel| !current.contains(rel.as_str()))
}

pub(super) fn no_op_line(prep: &mut BuildPrep) -> Result<Option<String>> {
    let Some(c) = &prep.old else {
        return Ok(None);
    };
    let deleted = has_deleted(&prep.stats, &prep.old_map);
    let old_errors = prep
        .old_map
        .values()
        .filter(|s| s.parse_status != "ok")
        .count();
    let rate_ok = prep.stats.files.is_empty()
        || old_errors as f64 / prep.stats.files.len() as f64 <= prep.opts.max_parse_error_rate;
    if prep.changed_paths.is_empty() && !deleted && rate_ok {
        let head_matches = crate::db::meta_get(c, crate::db::meta_keys::CO_CHANGE_HEAD).as_deref()
            == Some(crate::db::read_head_sha(&prep.root).as_str());
        if !head_matches {
            return Ok(None);
        }
        prep.carried_count = prep.unchanged_count;
        let totals = old_meta_totals(c)?;
        crate::journal::record_result(
            crate::journal::OutcomeCounts::uniform(prep.stats.files.len()),
            false,
            0,
        );
        crate::journal::set_build_stats(crate::journal::BuildJournalStats {
            mode: "noop",
            delta_files: 0,
            propagated_files: 0,
            carried_files: prep.carried_count,
            walk_ms: prep.opts.walk_secs * 1000.0,
            parse_ms: 0.0,
            resolve_ms: 0.0,
            db_ms: 0.0,
        });
        return Ok(Some(built_index_line(
            prep,
            &totals,
            PhaseSecs {
                parse: 0.0,
                extract: 0.0,
                db: 0.0,
            },
        )));
    }
    Ok(None)
}

fn old_meta_totals(old: &rusqlite::Connection) -> Result<MetaTotals> {
    Ok(MetaTotals {
        sym_total: crate::db::meta_count(old, crate::db::meta_keys::SYMBOL_COUNT)?,
        edge_total: crate::db::meta_count(old, crate::db::meta_keys::EDGE_COUNT)?,
        perr_total: crate::db::meta_count(old, crate::db::meta_keys::PARSE_ERROR_COUNT)?,
        unres_total: crate::db::meta_count(old, crate::db::meta_keys::UNRESOLVED_CALLEE_COUNT)?,
    })
}

fn classify(
    stats: &crate::walk::WalkStats,
    old_map: &HashMap<String, crate::db::FileStat>,
) -> (HashSet<String>, usize) {
    let mut changed = HashSet::new();
    let mut unchanged = 0usize;
    for f in &stats.files {
        match old_map.get(&f.rel) {
            Some(stat) if stat.mtime == f.mtime && stat.size == f.size as i64 => {
                unchanged += 1;
            }
            Some(stat) if stat.size == f.size as i64 => match crate::walk::read_bounded(&f.abs) {
                Ok(bytes) if crate::hash::fnv1a64(&bytes) as i64 == stat.content_hash => {
                    unchanged += 1;
                }
                _ => {
                    changed.insert(f.rel.clone());
                }
            },
            _ => {
                changed.insert(f.rel.clone());
            }
        }
    }
    (changed, unchanged)
}
