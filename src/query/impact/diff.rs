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
use std::sync::Arc;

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
pub(super) struct CallerHit {
    pub(super) hop: usize,
    pub(super) file_path: String,
    pub(super) line_start: i64,
    pub(super) qualname: String,
    pub(super) is_test: bool,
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

    let merge_base = base.map(|b| resolve_merge_base(qctx.root, b)).transpose()?;
    let overlap_csr = !crate::query::graph_csr::CsrGraph::is_cached(qctx.root)
        && (staged || merge_base.is_some() || !super::git_cache::is_verified_clean_tree(qctx.root));
    let (diff_text, preloaded_csr) = if overlap_csr {
        let (diff_res, csr_res) = std::thread::scope(|s| {
            let diff_h = s.spawn(|| run_git_diff(qctx.root, staged, merge_base.as_deref()));
            let csr_res = crate::query::graph_csr::CsrGraph::load_cached(qctx.root, qctx.conn);
            let diff_res = diff_h.join().expect("impact git diff thread panicked");
            (diff_res, csr_res)
        });
        (diff_res?, Some(csr_res?))
    } else {
        (
            run_git_diff(qctx.root, staged, merge_base.as_deref())?,
            None,
        )
    };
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
    let csr = match preloaded_csr {
        Some(c) => c,
        None => crate::query::graph_csr::CsrGraph::load_cached(qctx.root, qctx.conn)?,
    };
    let callers = super::diff_cache::traverse_reverse_callers_csr(&csr, &seed_ids, depth, &kinds);
    let mod_files = collect_modified_files(&modified);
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
    let (mut lines, shown, total) =
        format_diff_output(&modified, &callers, &reuse_hints, &co_hits, limit);
    crate::query::mem_surface::append_anchored_memories(qctx, &mod_files, &mod_syms, &mut lines);
    crate::journal::set_src_bytes(crate::query::sum_src_bytes(qctx.conn, &mod_files));
    crate::journal::record_result(crate::journal::OutcomeCounts::of(shown, shown), false, 0);
    let mut lq = LineQuery::new(lines, crate::query::cap_stderr(shown, total), shown);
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
        if indexed_file_opt(qctx.conn, &df.rel_path)?.is_none() {
            continue;
        }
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
        let use_head_base = merge_base.is_none() && !stale;
        let sigs = if let Some(rev) = merge_base {
            extract_sigs_from_git(qctx.root, rev, &df.rel_path, df.deleted).map(Arc::new)
        } else if use_head_base {
            extract_sigs_from_git(qctx.root, "HEAD", &df.rel_path, df.deleted).map(Arc::new)
        } else {
            super::diff_cache::classify_file_symbols_cached(
                qctx.root,
                &df.rel_path,
                df.deleted,
                extract_sigs_from_bytes,
            )
        };
        for row in syms {
            if !seen_ids.insert(row.id) {
                continue;
            }
            let class = if merge_base.is_some() || use_head_base {
                classify_base_symbol(&row, df.deleted, sigs.as_deref())
            } else {
                classify_symbol(&row, sigs.as_deref())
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

fn collect_modified_files(modified: &[ModifiedSymbol]) -> Vec<String> {
    let mut files = Vec::new();
    for m in modified {
        if !files.contains(&m.row.file_path) {
            files.push(m.row.file_path.clone());
        }
    }
    files
}

/// Section header that states the cut when `--limit` hides rows, so a capped
/// section is never mistaken for the complete dependent set.
fn section_header(header: &str, shown: usize, total: usize) -> String {
    if total <= shown {
        return header.to_string();
    }
    format!(
        "{} (showing {shown} of {total}):",
        header.trim_end_matches(':')
    )
}

fn format_modified_section(
    modified: &[ModifiedSymbol],
    limit: usize,
    lines: &mut Vec<String>,
) -> usize {
    let shown = modified.len().min(limit);
    lines.push(section_header("modified symbols:", shown, modified.len()));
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
    let shown = items.len().min(limit);
    lines.push(section_header(header, shown, items.len()));
    if items.is_empty() {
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
) -> (Vec<String>, usize, usize) {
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

    let shown = mod_shown + tests_shown + prod_shown + co_hits.len();
    let total = modified.len() + callers.len() + co_hits.len();
    (lines, shown, total)
}
