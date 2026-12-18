//! Build planning and preparation: no-op classification and finalization.

use super::*;

/// Finalize the full build: mine/reuse co-changes, write the atomic index,
/// journal telemetry, and emit reuse/memory hints.
pub(super) fn finish_index(
    prep: &mut BuildPrep,
    fe: FreshExtract,
    resolution: crate::extract::Resolution,
    parse_secs: f64,
    _resolve_secs: f64,
) -> Result<(String, String, usize)> {
    let FreshExtract {
        mut rows,
        secs: extract_secs,
        ..
    } = fe;
    let source_rev = crate::db::read_head_sha(&prep.root);
    let indexed_files: HashSet<&str> = prep.stats.files.iter().map(|f| f.rel.as_str()).collect();
    let (co_rows, file_churn) = cochange::plan_co_changes(
        &prep.root,
        prep.old.as_ref(),
        prep.opts.force,
        &source_rev,
        &indexed_files,
    );
    let mut sym_counts: Vec<(usize, usize)> = vec![(0, 0); rows.len()];
    for s in &resolution.symbols {
        if s.file_idx < sym_counts.len() && s.kind != crate::extract::SymbolKind::Module {
            if s.is_test {
                sym_counts[s.file_idx].1 += 1;
            } else {
                sym_counts[s.file_idx].0 += 1;
            }
        }
    }
    for (idx, (row, unresolved)) in rows
        .iter_mut()
        .zip(&resolution.unresolved_per_file)
        .enumerate()
    {
        row.unresolved = *unresolved;
        row.churn = file_churn.get(&row.rel).copied().unwrap_or(0);
        let (prod, test) = sym_counts[idx];
        if prod == 0 && test > 0 {
            row.is_test = true;
        }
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
    let carried_embeddings = embed::load_carried(prep.old.as_ref());
    drop(prep.old.take());
    let (totals, db_secs) = write_index(
        prep,
        &rows,
        &resolution,
        &source_rev,
        &co_rows,
        &carried_embeddings,
    )?;
    let total_files = prep.stats.files.len();
    crate::journal::record_result(
        crate::journal::OutcomeCounts::uniform(total_files),
        false,
        0,
    );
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
    let mut stderr = skipped_notice(&prep.stats);
    stderr.push_str(&stderr_hints);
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
    let has_changes = has_any_change(&stats, &old_map);
    Ok(BuildPrep {
        opts,
        stats,
        root: root.to_path_buf(),
        old,
        old_map,
        has_changes,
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

pub(super) fn record_resolved_reuse_outcomes(root: &Path, conn: &rusqlite::Connection) {
    let resolved_pairs = collect_resolved_reuse_pairs(root, conn);
    if !resolved_pairs.is_empty() {
        crate::journal::set_resolved_pairs(resolved_pairs);
    }
}

#[cfg(test)]
fn count_resolved_reuse_outcomes(root: &Path, conn: &rusqlite::Connection) -> Option<usize> {
    let pairs = crate::journal::recent_surfaced_reuse_pairs(root);
    if pairs.is_empty() {
        return None;
    }
    Some(collect_resolved_reuse_pairs(root, conn).len())
}

fn collect_resolved_reuse_pairs(root: &Path, conn: &rusqlite::Connection) -> Vec<(String, String)> {
    let pairs = crate::journal::recent_surfaced_reuse_pairs(root);
    if pairs.is_empty() {
        return Vec::new();
    }
    let Ok(mut exists_stmt) =
        conn.prepare("SELECT EXISTS(SELECT 1 FROM symbols WHERE qualname = ?1)")
    else {
        return Vec::new();
    };
    let Ok(mut calls_stmt) = conn.prepare(
        "SELECT EXISTS(SELECT 1 FROM edges e JOIN symbols s1 ON s1.id = e.src_id \
         JOIN symbols s2 ON s2.id = e.dst_id WHERE s1.qualname = ?1 AND s2.qualname = ?2 AND e.kind = 'calls')",
    ) else {
        return Vec::new();
    };
    let Ok(mut inbound_stmt) = conn.prepare(
        "SELECT EXISTS(SELECT 1 FROM edges e JOIN symbols s ON s.id = e.dst_id \
         WHERE s.qualname = ?1 AND e.src_id != e.dst_id AND e.kind IN ('calls', 'inherits'))",
    ) else {
        return Vec::new();
    };
    let mut resolved = Vec::new();
    for (sym, canon) in pairs {
        let sym_exists: bool = exists_stmt
            .query_row([sym.as_str()], |r| r.get(0))
            .unwrap_or(true);
        if !sym_exists {
            resolved.push((sym, canon));
            continue;
        }
        let ok: bool = if sym == canon {
            inbound_stmt
                .query_row([sym.as_str()], |r| r.get(0))
                .unwrap_or(false)
        } else {
            calls_stmt
                .query_row(rusqlite::params![sym.as_str(), canon.as_str()], |r| {
                    r.get(0)
                })
                .unwrap_or(false)
        };
        if ok {
            resolved.push((sym, canon));
        }
    }
    resolved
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
    if !prep.has_changes && !deleted && rate_ok {
        let head_matches = crate::db::meta_get(c, crate::db::meta_keys::CO_CHANGE_HEAD).as_deref()
            == Some(crate::db::read_head_sha(&prep.root).as_str());
        if !head_matches {
            return Ok(None);
        }
        prep.carried_count = prep.stats.files.len();
        let totals = old_meta_totals(c)?;
        crate::journal::set_mode("noop");
        crate::journal::record_result(
            crate::journal::OutcomeCounts::uniform(prep.stats.files.len()),
            false,
            0,
        );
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

fn has_any_change(
    stats: &crate::walk::WalkStats,
    old_map: &HashMap<String, crate::db::FileStat>,
) -> bool {
    stats.files.iter().any(|f| match old_map.get(&f.rel) {
        Some(stat) if stat.mtime == f.mtime && stat.size == f.size as i64 => false,
        Some(stat) if stat.size == f.size as i64 => crate::walk::read_bounded(&f.abs)
            .map_or(true, |bytes| {
                crate::hash::fnv1a64(&bytes) as i64 != stat.content_hash
            }),
        _ => true,
    })
}

#[cfg(test)]
mod tests {
    use super::{count_resolved_reuse_outcomes, record_resolved_reuse_outcomes};
    use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

    #[test]
    fn record_resolved_reuse_outcomes_uses_bounded_tail_on_50k_log() {
        let root = temp_root("plan-resolved-tail");
        make_dir_all(root.join(".engram")).unwrap();
        let mut buf = String::with_capacity(50_000 * 64);
        for i in 0..50_000usize {
            buf.push_str(&format!(
                "{{\"tool\":\"search\",\"args\":{{\"terms\":\"t{i}\"}}}}\n"
            ));
        }
        buf.push_str("{\"tool\":\"reuse\",\"args\":{\"candidates\":\"a->b\"}}\n");
        write_file(root.join(".engram/usage.log"), buf.as_bytes()).unwrap();

        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE symbols(id INTEGER PRIMARY KEY, qualname TEXT);
             CREATE TABLE edges(src_id INTEGER, dst_id INTEGER, kind TEXT);",
        )
        .unwrap();
        let started = std::time::Instant::now();
        record_resolved_reuse_outcomes(&root, &conn);
        assert!(started.elapsed().as_millis() < 250);
        remove_tree(&root);
    }

    #[test]
    fn yagni_self_pair_resolves_via_external_caller_or_inherit_not_self_call() {
        let root = temp_root("plan-yagni-resolve");
        make_dir_all(root.join(".engram")).unwrap();
        write_file(
            root.join(".engram/usage.log"),
            b"{\"tool\":\"reuse\",\"args\":{\"candidates\":\"a.helper->a.helper\\na.Port->a.Port\"}}\n",
        )
        .unwrap();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE symbols(id INTEGER PRIMARY KEY, qualname TEXT);
             CREATE TABLE edges(src_id INTEGER, dst_id INTEGER, kind TEXT);
             INSERT INTO symbols(id, qualname) VALUES (1, 'a.helper'), (2, 'a.caller'), (3, 'a.Port'), (4, 'a.Impl');
             INSERT INTO edges(src_id, dst_id, kind) VALUES (1, 1, 'calls');",
        )
        .unwrap();
        assert_eq!(count_resolved_reuse_outcomes(&root, &conn), Some(0));

        conn.execute(
            "INSERT INTO edges(src_id, dst_id, kind) VALUES (2, 1, 'calls')",
            [],
        )
        .unwrap();
        assert_eq!(count_resolved_reuse_outcomes(&root, &conn), Some(1));

        conn.execute(
            "INSERT INTO edges(src_id, dst_id, kind) VALUES (4, 3, 'inherits')",
            [],
        )
        .unwrap();
        assert_eq!(count_resolved_reuse_outcomes(&root, &conn), Some(2));
        remove_tree(&root);
    }
}
