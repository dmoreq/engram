//! Query surface: callers/callees/impact with qualname disambiguation,
//! result-set-scoped staleness, caps, tier tags, and empty-result reason lines
//! (response contract; CUJ2/CUJ3/CUJ4/CUJ7).

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use rusqlite::Connection;

use crate::db;
use crate::error::{EgError, Result};
use crate::extract::{Confidence, EdgeKind, SymbolKind};
use crate::hash::fnv1a64;

pub const DEFAULT_LIMIT: usize = 50;
/// Shared CLI/MCP surface defaults, so `cli.rs` and `service.rs::from_tool_args`
/// cannot drift apart on the same flag's default.
pub const DEFAULT_DEPTH: usize = 1;
pub const DEFAULT_CONTEXT_LIMIT: usize = 10;
pub const DEFAULT_BODY_MAX_LINES: usize = 80;
pub const MAX_BODY_LINES: usize = 200;
pub const MIN_MAX_BYTES: usize = 128;
pub const MAX_MAX_BYTES: usize = 32_768;
pub const MAX_CONTEXT_BATCH: usize = 20;
/// Hard ceiling on transitive traversal (`callers`/`callees`/`impact`
/// `--depth`): one constant shared by the CLI help, the MCP ParamSpec bounds,
/// and every clamp, so the surfaces cannot disagree.
pub const MAX_DEPTH: usize = 10;
/// Default candidate cap for `eg reuse` (CLI default and MCP fallback).
pub const DEFAULT_REUSE_LIMIT: usize = 10;
pub const DEFAULT_MAX_PARSE_ERROR_RATE: f64 = 0.05;
pub const DEFAULT_IMPACT_EDGES: &str = "calls,imports,inherits";
/// Cap on rendered ambiguous-name candidates (R6f: common method names could
/// print megabytes; the total count still travels in the error).
pub const MAX_AMBIGUOUS_CANDIDATES: usize = 50;
pub const MAX_LIMIT: usize = 10_000;

/// Escape untrusted index/user text for one-line CLI, MCP, and journal output.
/// Backslash first, then the named escapes, then every remaining control char
/// as `\xNN`. Every rendered index-derived field goes through this function:
/// a cloned repository controls its file names, qualnames, and signatures.
pub(crate) fn sanitize(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{1b}' => out.push_str("\\x1b"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if matches!(
                c,
                '\u{200b}'..='\u{200f}'
                    | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{feff}'
            ) =>
            {
                out.push_str(&format!("\\u{{{:04x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// Permanent honesty caveat for `eg context` (Amendment 17).
const CONTEXT_CAVEAT: &str =
    "eg: context — resolved static edges plus tagged [ambiguous] candidates; dynamic dispatch may hide callers or callees";

/// `impact` caveats (Amendment 19): the default calls-only shape stays
/// byte-identical; the extended shapes state their static-edge limit.
const IMPACT_EDGES_CAVEAT: &str =
    "eg: impact — resolved static edges only; unresolved imports/inherits are omitted";
const IMPACT_CALLS_CAVEAT: &str =
    "eg: impact — resolved static call edges only; dynamic dispatch may hide dependents";

/// One import statement is one site even when it resolves to both a module and
/// a symbol edge; every non-import edge remains an individual site.
pub(super) fn impact_site_key() -> String {
    format!(
        "CASE WHEN e.kind = '{}' THEN -((s.id << 20) + e.site_line) ELSE e.id END",
        EdgeKind::Imports.as_str()
    )
}

/// `eg imports` caveat (Amendment 19): outbound resolved imports only.
const IMPORTS_CAVEAT: &str =
    "eg: imports — resolved static imports only; external and unresolved imports are omitted";

mod resolve;
mod scope;
mod staleness;

use resolve::*;
pub(crate) use scope::normalize_scope;
pub(crate) use scope::scoped_params;
pub(crate) use scope::validate_path_scope;
use scope::*;
use staleness::*;
pub(crate) use staleness::{file_changed, file_meta_changed};

mod analysis;
pub mod arch;
mod callgraph;
pub(crate) mod graph_csr;
mod impact;
pub(crate) mod mem_surface;
mod ppr;
pub mod reuse;

pub use analysis::{
    search, search_with_opts, search_with_session, symbols, unresolved, unresolved_names,
    SymbolsOpts,
};
pub use arch::{
    analyze_arch, run_arch, ArchFocus, ArchLevel, ArchOpts, ArchReport, DEFAULT_ARCH_MAX_BYTES,
    MAX_ARCH_MAX_BYTES, MIN_ARCH_MAX_BYTES,
};
pub use callgraph::{
    callees, callers, context, context_many, imports, ContextOpts, GraphQueryOpts,
};
/// Re-exported for the service boundary: `--edges` is validated where the
/// request is built, not at query time.
pub(crate) use impact::git_cache::has_dirty_tracked_paths;
pub(crate) use impact::parse_edge_kinds;
pub use impact::{impact, impact_cochange, impact_diff, impact_with_memory, ImpactOpts};
pub use ppr::{ranked_symbols_map, PprMapOpts, DEFAULT_MAP_TOKENS, MAX_MAP_TOKENS, MIN_MAP_TOKENS};
pub use reuse::{run_reuse, run_reuse_with_session};

/// One resolved name candidate: (path, line, qualname). Defined in `error`
/// beside the `Ambiguous` payload it fills; re-exported here so the query
/// surface and its child modules keep one spelling.
pub use crate::error::NameCandidate;

/// One symbol row for the inventory renderers.
struct SymbolRow {
    kind: String,
    qualname: String,
    line: i64,
    line_end: i64,
    signature: String,
}

/// Row tag for an AMBIGUOUS-confidence edge (one spelling everywhere).
pub const AMBIGUOUS_TAG: &str = " [ambiguous]";

/// Tag an edge confidence for display: AMBIGUOUS gets the marker, resolved
/// edges stay empty.
pub fn confidence_tag(confidence: &str) -> &'static str {
    if Confidence::parse(confidence) == Some(Confidence::Ambiguous) {
        AMBIGUOUS_TAG
    } else {
        ""
    }
}

#[derive(Clone)]
pub struct Pointer {
    pub file: String,
    pub line: i64,
    pub tag: &'static str, // "" or AMBIGUOUS_TAG
    /// Optional trailing detail rendered after the tag (search hits carry the
    /// qualname here, Amendment 12b; empty for call-edge pointers).
    pub detail: String,
    /// Optional section label printed once above the run of rows carrying it
    /// (impact `--split-tests` uses `production` / `tests`; empty elsewhere).
    pub section: &'static str,
}

impl Pointer {
    pub fn render(&self) -> String {
        let file = sanitize(&self.file);
        let detail = sanitize(&self.detail);
        if detail.is_empty() {
            format!("{file}:{}{}", self.line, self.tag)
        } else {
            format!("{file}:{}{} {detail}", self.line, self.tag)
        }
    }
}

pub struct QueryOutput {
    pub header: Option<String>,
    pub pointers: Vec<Pointer>,
    pub shown: usize,
    pub total: usize,
    /// True when the staleness header fired on the displayed set (journal).
    pub stale: bool,
}

/// `showing N of M` stdout footer for a capped result set. `unit` is appended
/// after the total (for example "candidates"); empty keeps the plain shape.
pub fn cap_line(shown: usize, total: usize, unit: &str) -> Option<String> {
    if total <= shown {
        return None;
    }
    let suffix = if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    };
    Some(format!("showing {shown} of {total}{suffix}"))
}

/// `[eg] capped at N results (M total)` stderr note, without the newline.
pub fn cap_notice(shown: usize, total: usize) -> Option<String> {
    (total > shown).then(|| format!("[eg] capped at {shown} results ({total} total)"))
}

/// Stderr form of the cap notice (trailing newline included): the one
/// cap-notice channel. Query arms return it in the stderr half of their
/// output so `service::execute` carries it in `ExecutionResult.stderr` for
/// both surfaces (the CLI prints it, MCP returns it in the error contract)
/// instead of leaking an `eprintln!` into the server process.
pub fn cap_stderr(shown: usize, total: usize) -> String {
    cap_notice(shown, total)
        .map(|notice| format!("{notice}\n"))
        .unwrap_or_default()
}

/// Line-rendered query result: stdout lines plus the stderr cap notice. The
/// stderr half keeps cap notices on the single `ArmOut.stderr` channel, and
/// `shown` carries the displayed-item count structurally so the MCP KPI footer
/// never re-parses the rendered lines.
pub struct LineQuery {
    pub lines: Vec<String>,
    pub stderr: String,
    pub shown: usize,
    /// True when a limit or output cap omitted candidates from the result.
    pub truncated: bool,
}

impl LineQuery {
    /// Default constructor for non-reuse surfaces and the current reuse scan.
    pub fn new(lines: Vec<String>, stderr: String, shown: usize) -> Self {
        Self {
            lines,
            stderr,
            shown,
            truncated: false,
        }
    }
}

/// Prepend a caveat to any existing header without changing the default
/// (non-caveat) output.
pub fn prepend_header(out: &mut QueryOutput, caveat: &str) {
    out.header = Some(match out.header.take() {
        Some(existing) => format!("{caveat}\n{existing}"),
        None => caveat.to_string(),
    });
}

pub fn clamp_limit(limit: usize) -> Result<usize> {
    // 0 is the count-only convention: header totals with an empty payload,
    // exit 0. Each listing renders its own summary when nothing is shown.
    Ok(limit.min(MAX_LIMIT))
}

pub fn clamp_max_bytes(raw: Option<usize>) -> Option<usize> {
    raw.map(|b| b.clamp(MIN_MAX_BYTES, MAX_MAX_BYTES))
}

/// Cap rendered lines to `budget` bytes at line boundaries, preserving all
/// `header_lines` and appending `footer_fn(kept_body_lines, used_bytes)` when
/// truncated.
pub(crate) fn cap_lines_by_bytes(
    header_lines: &[String],
    body_lines: &[String],
    budget: usize,
    footer_fn: impl Fn(usize, usize) -> String,
) -> (Vec<String>, usize, bool) {
    let header_len: usize = header_lines.iter().map(|l| l.len() + 1).sum();
    let body_len: usize = body_lines.iter().map(|l| l.len() + 1).sum();
    if header_len + body_len <= budget {
        let mut all = Vec::with_capacity(header_lines.len() + body_lines.len());
        all.extend(header_lines.iter().cloned());
        all.extend(body_lines.iter().cloned());
        return (all, body_lines.len(), false);
    }
    let mut out = header_lines.to_vec();
    let mut used = header_len;
    let mut kept = 0usize;
    for line in body_lines {
        let next_used = used + line.len() + 1;
        let footer = footer_fn(kept + 1, next_used);
        if next_used + footer.len() < budget {
            out.push(line.clone());
            used = next_used;
            kept += 1;
        } else {
            break;
        }
    }
    out.push(footer_fn(kept, used));
    (out, kept, true)
}

/// Shared read context for one query execution: the open index connection and
/// the repo root the staleness headers stat against. Follows the ImpactCtx
/// pattern (one context struct passed by reference, not a generic framework);
/// bodies destructure the context (`let QueryCtx { conn, .. } = *ctx;`) to
/// keep their `conn`/`root` locals.
pub struct QueryCtx<'a> {
    pub conn: &'a Connection,
    pub root: &'a Path,
}

/// Journal one QueryOutput and return its stderr cap notice: the shared tail
/// of the pointer-listing query arms (`emit` renders the joined CLI string,
/// `search_lines` renders lines). `result_count` is the shown set —
/// `collect_output` caps `pointers` to `shown`, so the two are equal by
/// construction. Each caller keeps its own stdout render and passes its
/// ambiguous-site count.
/// Sum distinct `files.size` bytes from `index.db` for referenced file paths.
pub(crate) fn sum_src_bytes<'a, I>(conn: &Connection, paths: I) -> u64
where
    I: IntoIterator<Item = &'a String>,
{
    let mut uniq: Vec<&str> = paths.into_iter().map(String::as_str).collect();
    uniq.sort_unstable();
    uniq.dedup();
    if uniq.is_empty() {
        return 0;
    }
    let mut total = 0u64;
    for chunk in uniq.chunks(200) {
        let placeholders: Vec<String> = (1..=chunk.len()).map(|i| format!("?{i}")).collect();
        let sql = format!(
            "SELECT COALESCE(SUM(size), 0) FROM files WHERE path IN ({})",
            placeholders.join(",")
        );
        let params: Vec<rusqlite::types::Value> =
            chunk.iter().map(|&p| p.to_string().into()).collect();
        if let Ok(n) = conn.query_row(&sql, rusqlite::params_from_iter(params.iter()), |r| {
            r.get::<_, i64>(0)
        }) {
            total = total.saturating_add(n.max(0) as u64);
        }
    }
    total
}

pub(crate) fn journal_output(out: &QueryOutput, ambiguous: usize) -> String {
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(out.shown, out.total),
        out.stale,
        ambiguous,
    );
    cap_stderr(out.shown, out.total)
}

/// Render a search QueryOutput (header, hits, cap footer) as stdout lines and
/// journal it. Every search exit path (exact, phrase, fuzzy) journals here, so
/// an exact-name hit is not recorded as an empty call (R7 review). The cap
/// notice rides the stderr channel, not `eprintln!`.
fn search_lines(out: QueryOutput) -> Result<LineQuery> {
    let stderr = journal_output(&out, 0);
    Ok(LineQuery::new(
        render_output(&out).lines().map(str::to_string).collect(),
        stderr,
        out.shown,
    ))
}

/// Strip the workspace root from an absolute path an agent pasted in.
/// Relative paths pass through untouched; unresolvable absolutes also pass
/// through so the downstream not-indexed error keeps its original text.
pub(crate) fn relativize_path(root: &Path, path: &str) -> String {
    let candidate = std::path::Path::new(path);
    if !candidate.is_absolute() {
        return path.to_string();
    }
    let (Ok(abs), Ok(root_abs)) = (candidate.canonicalize(), root.canonicalize()) else {
        return path.to_string();
    };
    abs.strip_prefix(&root_abs)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string())
}

/// The files-row lookup without the not-indexed error, so `symbols` and
/// `impact` can reuse the gate and fall through to directory/symbol lookup.
fn indexed_file_opt(conn: &Connection, rel: &str) -> Result<Option<String>> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM files WHERE path = ?1", [rel], |r| {
        r.get(0)
    })?;
    Ok((count > 0).then(|| rel.to_string()))
}

/// Shared tail of the pointer-listing query arms: bounded materialization,
/// post-cap staleness, journaling-ready counts. Caller invariant: `known_total`
/// must be > 0 — a caller that can produce an empty result returns its own
/// empty-reason error before calling this, because a 0 total here would
/// silently render an empty page.
fn collect_output(
    ctx: &QueryCtx<'_>,
    rows: impl Iterator<Item = std::result::Result<Pointer, rusqlite::Error>>,
    limit: usize,
    known_total: usize,
) -> Result<QueryOutput> {
    // Bounded materialization (R6f Important 5): callers pass a SQL LIMIT
    // plus a separate COUNT, so memory stays proportional to the displayed
    // set instead of the total hit count.
    let mut all: Vec<Pointer> = Vec::new();
    for r in rows {
        all.push(r?);
    }
    let shown = all.len().min(limit);
    let displayed: Vec<Pointer> = all.into_iter().take(shown).collect();
    let files: BTreeSet<String> = displayed.iter().map(|p| p.file.clone()).collect();
    let (header, stale) = staleness_header(ctx, &files);
    let out = QueryOutput {
        header,
        pointers: displayed,
        shown,
        total: known_total,
        stale,
    };
    Ok(out)
}

/// Render a QueryOutput exactly as the CLI prints it on stdout (header,
/// pointers, cap line). The cap stderr note is NOT part of this string.
pub fn render_output(out: &QueryOutput) -> String {
    let mut text = String::new();
    if let Some(h) = &out.header {
        text.push_str(h);
        text.push('\n');
    }
    let mut section = "";
    for p in &out.pointers {
        // Section labels are emitted once per contiguous run, above their rows.
        if !p.section.is_empty() && p.section != section {
            text.push_str(p.section);
            text.push_str(":\n");
            section = p.section;
        }
        text.push_str(&p.render());
        text.push('\n');
    }
    if let Some(line) = cap_line(out.shown, out.total, "") {
        text.push_str(&line);
        text.push('\n');
    }
    text
}
