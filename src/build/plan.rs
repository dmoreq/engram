//! Build planning and preparation: incremental classification, interface-diff
//! propagation, gap healing, and the fresh/changed file selection.

use super::*;

mod hints;
mod propagate;

pub(in crate::build) use hints::*;
pub(in crate::build) use propagate::*;

/// One planned build: the final resolution over every delta extraction, plus
/// the ids preserved from the previous index.
pub(super) struct PlannedBuild {
    pub resolution: crate::extract::Resolution,
    pub preserved: crate::build::diff::PreservedIdMap,
}

/// Planner outcome. `NeedsFullRebuild` means the incremental plan could not
/// converge inside the round bound; the caller reruns the whole build under the
/// lock it already holds.
pub(super) enum PlanOutcome {
    Planned(Box<PlannedBuild>),
    NeedsFullRebuild,
}

/// Writer outcome: committed totals, or a rollback that requires a full rebuild
/// because a carried row lost its destination.
pub(super) enum FinishOutcome {
    Written(String, String, usize),
    NeedsFullRebuild,
}

/// file count (the build's journaled `shown`).
pub(super) fn finish_index(
    prep: &mut BuildPrep,
    fe: FreshExtract,
    planned: PlannedBuild,
    parse_secs: f64,
    resolve_secs: f64,
    lock: &crate::db::BuildLock,
) -> Result<FinishOutcome> {
    let FreshExtract {
        mut rows,
        secs: extract_secs,
        ..
    } = fe;
    // Repository revision right before the write phase: a no-op build never
    // forks git, and the meta write must not fork it inside the transaction.
    let source_rev = crate::db::read_head_sha(&prep.root);
    let indexed_files: HashSet<&str> = prep.stats.files.iter().map(|f| f.rel.as_str()).collect();
    let co_plan = cochange::plan_co_changes(
        &prep.root,
        prep.old.as_ref(),
        prep.opts.force,
        !prep.cls.carried.is_empty(),
        &source_rev,
        &indexed_files,
    );
    for (row, unresolved) in rows.iter_mut().zip(&planned.resolution.unresolved_per_file) {
        row.unresolved = *unresolved;
    }
    // Own the old read connection and close it before any DB write: Windows
    // refuses the atomic rename in publish_new_index while a handle on
    // index.db is still open (ERROR_ACCESS_DENIED).
    drop(prep.old.take());
    let is_incremental = !prep.opts.force && !prep.old_map.is_empty();
    let recorded = write_index(prep, &rows, &planned, &source_rev, &co_plan, lock)?;
    let (totals, db_secs, mode) = match recorded {
        WriteOutcome::Committed(totals, secs, mode) => (totals, secs, mode),
        WriteOutcome::NeedsFullRebuild => return Ok(FinishOutcome::NeedsFullRebuild),
    };
    let total_files = prep.stats.files.len();
    crate::journal::record_result(
        crate::journal::OutcomeCounts::uniform(total_files),
        false,
        0,
    );
    crate::journal::set_build_stats(crate::journal::BuildJournalStats {
        // `"full"` until the delta writer replaces this: the mode travels out
        // of `write_index` so the journal cannot claim a shape that did not
        // happen.
        mode,
        delta_files: prep.cls.fresh.len(),
        propagated_files: prep
            .cls
            .fresh
            .len()
            .saturating_sub(prep.cls.changed_paths.len()),
        carried_files: prep.cls.carried.len(),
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
    let stderr_hints = incremental_reuse_hints(prep, &planned.resolution, is_incremental);
    let mem_hints = incremental_memory_hints(prep, is_incremental);
    let mut stderr = skipped_notice(&prep.stats);
    stderr.push_str(&stderr_hints);
    stderr.push_str(&mem_hints);
    Ok(FinishOutcome::Written(stdout_line, stderr, total_files))
}

fn incremental_reuse_hints(
    prep: &BuildPrep,
    resolution: &crate::extract::Resolution,
    is_incremental: bool,
) -> String {
    if !is_incremental {
        return String::new();
    }
    let mut new_names = std::collections::HashSet::new();
    for (s, existing) in resolution.symbols.iter().zip(&resolution.existing_ids) {
        if !s.is_test && existing.is_none() {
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

/// Walk, probe the previous index, and compute the carried/fresh split.
pub(super) fn prepare_build(
    root: &Path,
    ignore_old: bool,
    force: bool,
    max_parse_error_rate: f64,
    started: Instant,
) -> Result<BuildPrep> {
    // Refuse tracked state before walking, parsing, or reading old rows: the
    // provenance gate must not depend on reaching create_fresh later.
    crate::db::reject_tracked_eg_dir(root)?;
    let t0 = Instant::now();
    let stats = crate::walk::walk(root, &crate::walk::source_exts())?;
    let opts = BuildOpts {
        force,
        max_parse_error_rate,
        started,
        walk_secs: t0.elapsed().as_secs_f64(),
    };
    let old = if ignore_old {
        None
    } else {
        crate::db::probe_old(root)?
    };
    let old_map = match &old {
        Some(c) => crate::db::old_files(c)?,
        None => Default::default(),
    };
    let old_error_paths: HashSet<String> = old_map
        .iter()
        .filter(|(_, stat)| stat.parse_status != "ok")
        .map(|(rel, _)| rel.clone())
        .collect();
    let (max_old_file_id, max_old_sym_id) = match &old {
        Some(c) => crate::db::max_old_ids(c)?,
        None => (0, 0),
    };
    let cls = classify(&stats, &old_map);
    let by_rel: HashMap<String, usize> = stats
        .files
        .iter()
        .enumerate()
        .map(|(i, f)| (f.rel.clone(), i))
        .collect();
    Ok(BuildPrep {
        opts,
        stats,
        by_rel,
        root: root.to_path_buf(),
        old,
        old_map,
        cls,
        old_error_paths,
        max_old_file_id,
        max_old_sym_id,
    })
}

pub(super) fn no_op_line(prep: &BuildPrep) -> Result<Option<String>> {
    // No-op fast path (R7 L4): when every walked file cls.carried unchanged and no
    // indexed path disappeared, rebuilding the database would reproduce the
    // same rows (measured 0.05-0.06 s of a 0.10 s build at 2.2k files). Skip
    // the write entirely so a repeated build leaves index.db untouched.
    if let Some(c) = &prep.old {
        let deleted = !prep.deleted_paths().is_empty();
        let rate_ok = prep.stats.files.is_empty()
            || prep.carried_errors() as f64 / prep.stats.files.len() as f64
                <= prep.opts.max_parse_error_rate;
        if prep.cls.fresh.is_empty() && !deleted && prep.cls.mtime_updates.is_empty() && rate_ok {
            let head_matches = crate::db::meta_get(c, crate::db::meta_keys::CO_CHANGE_HEAD)
                .as_deref()
                == Some(crate::db::read_head_sha(&prep.root).as_str());
            if !head_matches {
                return Ok(None);
            }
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
                carried_files: prep.cls.carried.len(),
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
    }
    Ok(None)
}

/// Totals for the no-op stats line: the previous build's meta counters first
/// (O(1); the same totals stats reads), COUNT only when a counter key is
/// absent — the shared (key, fallback SQL) pairs in db (META_COUNTERS) keep
/// this and `stats` in sync.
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
) -> Classified {
    let mut carried: HashSet<String> = HashSet::new();
    // Hash-carried rows (Amendment 9): carried on content match despite an
    // mtime mismatch (restored index.db) — they need their stored mtime
    // refreshed to the fresh checkout's stat.
    let mut mtime_updates: HashMap<String, i64> = HashMap::new();
    let mut fresh: Vec<crate::walk::WalkedFile> = Vec::new();
    for f in &stats.files {
        let mtime = f.mtime;
        match old_map.get(&f.rel) {
            Some(stat) if stat.mtime == mtime && stat.size == f.size as i64 => {
                carried.insert(f.rel.clone());
            }
            // Dual-key (Amendment 9): (mtime, size) mismatch, but same size and
            // same content hash -> carry (the CI cache-restore case). One
            // read+hash instead of parse+extract.
            Some(stat) if stat.size == f.size as i64 => match crate::walk::read_bounded(&f.abs) {
                Ok(bytes) if crate::hash::fnv1a64(&bytes) as i64 == stat.content_hash => {
                    carried.insert(f.rel.clone());
                    mtime_updates.insert(f.rel.clone(), mtime);
                }
                _ => fresh.push(f.clone()),
            },
            _ => fresh.push(f.clone()),
        }
    }
    Classified {
        // Captured before propagation and gap healing append derived
        // re-extractions: memory hints are scoped to files edited on disk.
        changed_paths: fresh.iter().map(|f| f.rel.clone()).collect(),
        carried,
        mtime_updates,
        fresh,
    }
}
