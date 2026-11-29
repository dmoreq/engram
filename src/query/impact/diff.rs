//! Git-diff impact analysis (`eg impact --diff [--staged]`): maps changed hunks
//! to indexed symbols, classifies signature vs body edits, traverses reverse
//! edges up to 3 hops to separate affected tests from production callers, and
//! surfaces guarding memory notes and scoped reuse hints.

use super::diff_parse::{parse_diff_hunks, run_git_diff, DiffFileHunks, HunkRange};
use super::*;
use std::collections::{HashMap, HashSet};

const MAX_DIFF_DEPTH: usize = 3;
const REUSE_SUMMARY_LIMIT: usize = 5;

#[derive(Clone, Debug)]
struct SymbolRow {
    id: i64,
    kind: String,
    qualname: String,
    file_path: String,
    line_start: i64,
    line_end: i64,
    signature: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangeClass {
    BodyOnly,
    SignatureChanged,
    FileModified,
}

impl ChangeClass {
    fn label(self) -> &'static str {
        match self {
            Self::BodyOnly => "body-only",
            Self::SignatureChanged => "signature-changed",
            Self::FileModified => "file-modified",
        }
    }
}

#[derive(Debug)]
struct ModifiedSymbol {
    row: SymbolRow,
    class: ChangeClass,
}

#[derive(Debug)]
struct CallerHit {
    hop: usize,
    file_path: String,
    line_start: i64,
    qualname: String,
    is_test: bool,
}

pub fn impact_diff(
    qctx: &QueryCtx<'_>,
    staged: bool,
    limit: usize,
    opts: ImpactOpts,
) -> Result<LineQuery> {
    let limit = clamp_limit(limit)?;
    let depth = if opts.depth == crate::query::DEFAULT_DEPTH {
        MAX_DIFF_DEPTH
    } else {
        opts.depth.clamp(1, MAX_DIFF_DEPTH)
    };
    let kinds = if opts.kinds.is_empty() {
        EDGE_CLI_KINDS.to_vec()
    } else {
        opts.kinds
    };
    let kind_sql = db::edge_kind_sql(&kinds);

    let diff_text = run_git_diff(qctx.root, staged)?;
    let diff_files = parse_diff_hunks(&diff_text);
    if diff_files.is_empty() {
        return Err(EgError::NoResults("no git diff changes found".to_string()));
    }

    let modified = map_hunks_to_symbols(qctx, &diff_files)?;
    if modified.is_empty() {
        return Err(EgError::NoResults(
            "no indexed symbols affected by git diff".to_string(),
        ));
    }

    let seed_ids: Vec<i64> = modified.iter().map(|m| m.row.id).collect();
    let callers = traverse_reverse_callers(qctx.conn, &seed_ids, depth, &kind_sql)?;
    let guards = collect_guard_notes(qctx.root, &modified);
    let mod_files = collect_indexed_modified_files(qctx.conn, &modified)?;
    let reuse_hints =
        crate::query::reuse::reuse_hints_for_paths(qctx, &mod_files, REUSE_SUMMARY_LIMIT);

    let (lines, shown) = format_diff_output(&modified, &callers, &guards, &reuse_hints, limit);
    crate::journal::record_result(crate::journal::OutcomeCounts::of(shown, shown), false, 0);
    Ok(LineQuery::new(lines, String::new(), shown))
}

fn map_hunks_to_symbols(
    qctx: &QueryCtx<'_>,
    diff_files: &[DiffFileHunks],
) -> Result<Vec<ModifiedSymbol>> {
    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();

    for df in diff_files {
        let stale = df.deleted || file_changed(qctx, &df.rel_path);
        let ranges = if stale {
            &df.old_ranges
        } else {
            &df.new_ranges
        };
        if ranges.is_empty() && !df.deleted {
            continue;
        }
        let syms = query_file_symbols(qctx.conn, &df.rel_path, ranges, df.deleted)?;
        if syms.is_empty() {
            continue;
        }
        let current_sigs = classify_file_symbols(qctx.root, &df.rel_path, df.deleted);
        for row in syms {
            if !seen_ids.insert(row.id) {
                continue;
            }
            let class = classify_symbol(&row, current_sigs.as_ref());
            out.push(ModifiedSymbol { row, class });
        }
    }

    out.sort_by(|a, b| {
        a.row
            .file_path
            .cmp(&b.row.file_path)
            .then(a.row.line_start.cmp(&b.row.line_start))
            .then(a.row.qualname.cmp(&b.row.qualname))
    });
    Ok(out)
}

fn classify_symbol(row: &SymbolRow, current_sigs: Option<&HashMap<String, String>>) -> ChangeClass {
    let Some(sigs) = current_sigs else {
        return ChangeClass::FileModified;
    };
    let Some(new_sig) = sigs.get(&row.qualname) else {
        return ChangeClass::FileModified;
    };
    if new_sig == &row.signature {
        ChangeClass::BodyOnly
    } else {
        ChangeClass::SignatureChanged
    }
}

fn query_file_symbols(
    conn: &Connection,
    rel_path: &str,
    ranges: &[HunkRange],
    deleted: bool,
) -> Result<Vec<SymbolRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, qualname, file_path, line_start, line_end, signature
         FROM symbols
         WHERE file_path = ?1 AND kind != 'module'
         ORDER BY line_start, qualname",
    )?;
    let rows = stmt
        .query_map([rel_path], |r| {
            Ok(SymbolRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                qualname: r.get(2)?,
                file_path: r.get(3)?,
                line_start: r.get(4)?,
                line_end: r.get(5)?,
                signature: r.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;

    if deleted && ranges.is_empty() {
        return Ok(rows);
    }
    let matched = filter_overlapping_symbols(rows, ranges);
    if !matched.is_empty() {
        return Ok(matched);
    }
    query_module_symbol(conn, rel_path)
}

fn filter_overlapping_symbols(rows: Vec<SymbolRow>, ranges: &[HunkRange]) -> Vec<SymbolRow> {
    let overlapping: Vec<SymbolRow> = rows
        .into_iter()
        .filter(|s| {
            ranges
                .iter()
                .any(|r| s.line_start <= r.end && s.line_end >= r.start)
        })
        .collect();

    overlapping
        .iter()
        .filter(|outer| {
            !ranges.iter().any(|r| {
                outer.line_start <= r.end
                    && outer.line_end >= r.start
                    && overlapping.iter().any(|inner| {
                        inner.id != outer.id
                            && outer.line_start <= inner.line_start
                            && inner.line_end <= outer.line_end
                            && inner.line_start <= r.start
                            && r.end <= inner.line_end
                    })
            })
        })
        .cloned()
        .collect()
}

fn query_module_symbol(conn: &Connection, rel_path: &str) -> Result<Vec<SymbolRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, qualname, file_path, line_start, line_end, signature
         FROM symbols
         WHERE file_path = ?1 AND kind = 'module'
         LIMIT 1",
    )?;
    let rows = stmt
        .query_map([rel_path], |r| {
            Ok(SymbolRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                qualname: r.get(2)?,
                file_path: r.get(3)?,
                line_start: r.get(4)?,
                line_end: r.get(5)?,
                signature: r.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn classify_file_symbols(
    root: &Path,
    rel_path: &str,
    deleted: bool,
) -> Option<HashMap<String, String>> {
    if deleted {
        return None;
    }
    let lang = crate::parse::Lang::from_rel(rel_path)?;
    let full = root.join(rel_path);
    let src = std::fs::read(&full).ok()?;
    let parsed = crate::parse::parse_source(&src, lang).ok()?;
    let fx = crate::extract::extract_file(0, rel_path, &src, &parsed);
    let map = fx
        .symbols
        .into_iter()
        .map(|s| (s.qualname, s.signature))
        .collect();
    Some(map)
}

fn traverse_reverse_callers(
    conn: &Connection,
    seed_ids: &[i64],
    depth: usize,
    kind_sql: &str,
) -> Result<Vec<CallerHit>> {
    let mut visited: HashSet<i64> = seed_ids.iter().copied().collect();
    let mut frontier: Vec<i64> = seed_ids.to_vec();
    let mut hits = Vec::new();

    for hop in 1..=depth {
        if frontier.is_empty() {
            break;
        }
        let mut next_frontier = Vec::new();
        crate::db::for_each_chunk(conn, &frontier, |conn, placeholders, chunk| {
            let sql = format!(
                "SELECT DISTINCT e.src_id, s.file_path, s.line_start, s.qualname, s.is_test
                 FROM edges e
                 {EDGE_SRC_JOIN}
                 WHERE e.dst_id IN ({placeholders}) AND e.kind IN ({kind_sql})"
            );
            let mut stmt = conn.prepare(&sql)?;
            let params = id_params(chunk);
            let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })?;
            for row in rows {
                let (src_id, file_path, line_start, qualname, is_test) = row?;
                if visited.insert(src_id) {
                    next_frontier.push(src_id);
                    hits.push(CallerHit {
                        hop,
                        file_path,
                        line_start,
                        qualname,
                        is_test,
                    });
                }
            }
            Ok(())
        })?;
        frontier = next_frontier;
    }

    hits.sort_by(|a, b| {
        a.hop
            .cmp(&b.hop)
            .then(a.file_path.cmp(&b.file_path))
            .then(a.line_start.cmp(&b.line_start))
            .then(a.qualname.cmp(&b.qualname))
    });
    Ok(hits)
}

fn collect_guard_notes(
    root: &Path,
    modified: &[ModifiedSymbol],
) -> Vec<crate::memory::GuardedNote> {
    let mut paths: Vec<&str> = Vec::new();
    let mut syms: Vec<&str> = Vec::new();
    for m in modified {
        if !paths.contains(&m.row.file_path.as_str()) {
            paths.push(&m.row.file_path);
        }
        syms.push(&m.row.qualname);
        if let Some((_, tail)) = m.row.qualname.rsplit_once('.') {
            syms.push(tail);
        }
    }
    crate::memory::find_guarding_notes_filtered(root, &paths, &syms, &["decision", "gotcha"], 5)
}

fn collect_indexed_modified_files(
    conn: &Connection,
    modified: &[ModifiedSymbol],
) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for m in modified {
        if !files.contains(&m.row.file_path) && indexed_file_opt(conn, &m.row.file_path)?.is_some()
        {
            files.push(m.row.file_path.clone());
        }
    }
    Ok(files)
}

fn format_diff_output(
    modified: &[ModifiedSymbol],
    callers: &[CallerHit],
    guards: &[crate::memory::GuardedNote],
    reuse_hints: &[String],
    limit: usize,
) -> (Vec<String>, usize) {
    let mut lines = vec![
        "eg: impact --diff — resolved static edges only (depth <= 3); dynamic dispatch may hide dependents".to_string(),
        "modified symbols:".to_string(),
    ];
    let mod_shown = modified.len().min(limit);
    for m in modified.iter().take(limit) {
        lines.push(format!(
            "  {}:{}-{} {} {} [{}]",
            sanitize(&m.row.file_path),
            m.row.line_start,
            m.row.line_end,
            sanitize(&m.row.kind),
            sanitize(&m.row.qualname),
            m.class.label()
        ));
    }

    let tests: Vec<&CallerHit> = callers.iter().filter(|c| c.is_test).collect();
    let prod: Vec<&CallerHit> = callers.iter().filter(|c| !c.is_test).collect();

    lines.push("affected tests (static candidates):".to_string());
    let tests_shown = tests.len().min(limit);
    if tests_shown == 0 {
        lines.push("  (none)".to_string());
    } else {
        for t in tests.iter().take(limit) {
            lines.push(format!(
                "  {}:{} {} (hop {})",
                sanitize(&t.file_path),
                t.line_start,
                sanitize(&t.qualname),
                t.hop
            ));
        }
    }

    lines.push("impacted callers:".to_string());
    for g in guards {
        lines.push(format!(
            "  memory: [{}] {}: {}",
            sanitize(&g.kind),
            sanitize(&g.key),
            sanitize(&g.summary)
        ));
    }
    let prod_shown = prod.len().min(limit);
    if prod_shown == 0 && guards.is_empty() {
        lines.push("  (none)".to_string());
    } else {
        for p in prod.iter().take(limit) {
            lines.push(format!(
                "  {}:{} {} (hop {})",
                sanitize(&p.file_path),
                p.line_start,
                sanitize(&p.qualname),
                p.hop
            ));
        }
    }

    if !reuse_hints.is_empty() {
        lines.push("reuse:".to_string());
        for hint in reuse_hints.iter().take(REUSE_SUMMARY_LIMIT) {
            lines.push(format!("  {hint}"));
        }
    }

    (lines, mod_shown + tests_shown + prod_shown)
}
