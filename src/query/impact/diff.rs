//! Git-diff impact analysis (`eg impact --diff [--staged]`): maps changed hunks
//! to indexed symbols, classifies signature vs body edits, traverses reverse
//! edges up to 3 hops to separate affected tests from production callers, and
//! surfaces guarding memory notes and scoped reuse hints.

use super::diff_parse::{
    parse_diff_hunks, read_git_file_at_ref, resolve_merge_base, run_git_diff, DiffFileHunks,
    HunkRange,
};
use super::*;
use std::collections::{HashMap, HashSet};

const MAX_DIFF_DEPTH: usize = 3;
const REUSE_SUMMARY_LIMIT: usize = 5;

const SYMBOL_ROW_COLS: &str = "id, kind, qualname, file_path, line_start, line_end, signature";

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

impl SymbolRow {
    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            kind: r.get(1)?,
            qualname: r.get(2)?,
            file_path: r.get(3)?,
            line_start: r.get(4)?,
            line_end: r.get(5)?,
            signature: r.get(6)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangeClass {
    BodyOnly,
    SignatureChanged,
    Added,
    FileModified,
}

impl ChangeClass {
    fn label(self) -> &'static str {
        match self {
            Self::BodyOnly => "body-only",
            Self::SignatureChanged => "signature-changed",
            Self::Added => "added",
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
    base: Option<&str>,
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

    let merge_base = base.map(|b| resolve_merge_base(qctx.root, b)).transpose()?;
    let diff_text = run_git_diff(qctx.root, staged, merge_base.as_deref())?;
    let diff_files = parse_diff_hunks(&diff_text);
    if diff_files.is_empty() {
        return Err(EgError::NoResults("no git diff changes found".to_string()));
    }

    let modified = map_hunks_to_symbols(qctx, &diff_files, merge_base.as_deref())?;
    if modified.is_empty() {
        return Err(EgError::NoResults(
            "no indexed symbols affected by git diff".to_string(),
        ));
    }

    let seed_ids: Vec<i64> = modified.iter().map(|m| m.row.id).collect();
    let callers = traverse_reverse_callers(qctx.conn, &seed_ids, depth, &kind_sql)?;
    let mod_files = collect_indexed_modified_files(qctx.conn, &modified)?;
    let reuse_hints =
        crate::query::reuse::reuse_hints_for_paths(qctx, &mod_files, REUSE_SUMMARY_LIMIT);
    let co_hits = if opts.co_change {
        let excluded: HashSet<String> = callers.iter().map(|c| c.file_path.clone()).collect();
        super::cochange::query_co_changes(
            qctx.conn,
            &mod_files,
            &excluded,
            super::cochange::CO_CHANGE_LIMIT,
        )?
    } else {
        Vec::new()
    };

    let mod_syms: Vec<String> = modified.iter().map(|m| m.row.qualname.clone()).collect();
    let (mut lines, shown) = format_diff_output(&modified, &callers, &reuse_hints, &co_hits, limit);
    crate::query::mem_surface::append_anchored_memories(qctx, &mod_files, &mod_syms, &mut lines);
    crate::journal::set_src_bytes(crate::query::sum_src_bytes(qctx.conn, &mod_files));
    crate::journal::record_result(crate::journal::OutcomeCounts::of(shown, shown), false, 0);
    let mut lq = LineQuery::new(lines, String::new(), shown);
    lq.truncated = callers.len() >= limit;
    Ok(lq)
}

fn map_hunks_to_symbols(
    qctx: &QueryCtx<'_>,
    diff_files: &[DiffFileHunks],
    merge_base: Option<&str>,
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
        let sigs = if let Some(rev) = merge_base {
            extract_sigs_from_git(qctx.root, rev, &df.rel_path, df.deleted)
        } else {
            classify_file_symbols(qctx.root, &df.rel_path, df.deleted)
        };
        for row in syms {
            if !seen_ids.insert(row.id) {
                continue;
            }
            let class = if merge_base.is_some() {
                classify_base_symbol(&row, df.deleted, sigs.as_ref())
            } else {
                classify_symbol(&row, sigs.as_ref())
            };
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

fn classify_base_symbol(
    row: &SymbolRow,
    deleted: bool,
    base_sigs: Option<&HashMap<String, String>>,
) -> ChangeClass {
    if deleted {
        return ChangeClass::FileModified;
    }
    let Some(sigs) = base_sigs else {
        return ChangeClass::Added;
    };
    let Some(base_sig) = sigs.get(&row.qualname) else {
        return ChangeClass::Added;
    };
    if base_sig == &row.signature {
        ChangeClass::BodyOnly
    } else {
        ChangeClass::SignatureChanged
    }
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
        .query_map([rel_path], SymbolRow::from_row)?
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

fn is_hunk_covered_by_inner(
    outer: &SymbolRow,
    hunk: &HunkRange,
    overlapping: &[SymbolRow],
) -> bool {
    overlapping.iter().any(|inner| {
        inner.id != outer.id
            && outer.line_start <= inner.line_start
            && inner.line_end <= outer.line_end
            && inner.line_start <= hunk.start
            && hunk.end <= inner.line_end
    })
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
            let mut outer_hunks = ranges
                .iter()
                .filter(|r| outer.line_start <= r.end && outer.line_end >= r.start)
                .peekable();
            if outer_hunks.peek().is_none() {
                return false;
            }
            !outer_hunks.all(|r| is_hunk_covered_by_inner(outer, r, &overlapping))
        })
        .cloned()
        .collect()
}

fn query_module_symbol(conn: &Connection, rel_path: &str) -> Result<Vec<SymbolRow>> {
    let sql = format!(
        "SELECT {SYMBOL_ROW_COLS} FROM symbols WHERE file_path = ?1 AND kind = 'module' LIMIT 1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([rel_path], SymbolRow::from_row)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn extract_sigs_from_bytes(rel_path: &str, src: &[u8]) -> Option<HashMap<String, String>> {
    let lang = crate::parse::Lang::from_rel(rel_path)?;
    let parsed = crate::parse::parse_source(src, lang).ok()?;
    let fx = crate::extract::extract_file(0, rel_path, src, &parsed);
    Some(
        fx.symbols
            .into_iter()
            .map(|s| (s.qualname, s.signature))
            .collect(),
    )
}

fn extract_sigs_from_git(
    root: &Path,
    rev: &str,
    rel_path: &str,
    deleted: bool,
) -> Option<HashMap<String, String>> {
    if deleted {
        return None;
    }
    let src = read_git_file_at_ref(root, rev, rel_path)?;
    extract_sigs_from_bytes(rel_path, &src)
}

fn classify_file_symbols(
    root: &Path,
    rel_path: &str,
    deleted: bool,
) -> Option<HashMap<String, String>> {
    if deleted || !crate::query::staleness::safe_index_path(rel_path) {
        return None;
    }
    let src = std::fs::read(root.join(rel_path)).ok()?;
    extract_sigs_from_bytes(rel_path, &src)
}

fn query_hop_callers(
    conn: &Connection,
    frontier: &[i64],
    hop: usize,
    kind_sql: &str,
    visited: &mut HashSet<i64>,
    hits: &mut Vec<CallerHit>,
) -> Result<Vec<i64>> {
    let mut next_frontier = Vec::new();
    crate::db::for_each_chunk(conn, frontier, |conn, placeholders, chunk| {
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
    Ok(next_frontier)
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
        frontier = query_hop_callers(conn, &frontier, hop, kind_sql, &mut visited, &mut hits)?;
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

fn format_modified_section(
    modified: &[ModifiedSymbol],
    limit: usize,
    lines: &mut Vec<String>,
) -> usize {
    lines.push("modified symbols:".to_string());
    let shown = modified.len().min(limit);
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
    shown
}

fn format_caller_section(
    header: &str,
    items: &[&CallerHit],
    limit: usize,
    lines: &mut Vec<String>,
) -> usize {
    lines.push(header.to_string());
    let shown = items.len().min(limit);
    if shown == 0 {
        lines.push("  (none)".to_string());
    } else {
        for item in items.iter().take(limit) {
            lines.push(format!(
                "  {}:{} {} (hop {})",
                sanitize(&item.file_path),
                item.line_start,
                sanitize(&item.qualname),
                item.hop
            ));
        }
    }
    shown
}

fn format_diff_output(
    modified: &[ModifiedSymbol],
    callers: &[CallerHit],
    reuse_hints: &[String],
    co_hits: &[super::cochange::CoChangeHit],
    limit: usize,
) -> (Vec<String>, usize) {
    let mut lines = vec![
        "eg: impact --diff — resolved static edges only (depth <= 3); dynamic dispatch may hide dependents".to_string(),
    ];
    let mod_shown = format_modified_section(modified, limit, &mut lines);
    let tests: Vec<&CallerHit> = callers.iter().filter(|c| c.is_test).collect();
    let prod: Vec<&CallerHit> = callers.iter().filter(|c| !c.is_test).collect();
    let tests_shown = format_caller_section(
        "affected tests (static candidates):",
        &tests,
        limit,
        &mut lines,
    );
    let prod_shown = format_caller_section("impacted callers:", &prod, limit, &mut lines);

    if !reuse_hints.is_empty() {
        lines.push("reuse:".to_string());
        for hint in reuse_hints.iter().take(REUSE_SUMMARY_LIMIT) {
            lines.push(format!("  {hint}"));
        }
    }
    super::cochange::format_co_change_section(co_hits, &mut lines);

    (lines, mod_shown + tests_shown + prod_shown + co_hits.len())
}
