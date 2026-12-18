//! One-call symbol context: definition row plus direct caller and callee pages.

use super::frame::{direct_callees, direct_callers};
use super::*;

/// Display options for `eg context`: `--body` includes the symbol's source
/// body from disk bounded by `--max-lines` (clamped `1..=200`).
#[derive(Debug, Clone, Copy)]
pub struct ContextOpts {
    pub body: bool,
    pub max_lines: usize,
    pub max_bytes: Option<usize>,
    pub hops: usize,
}

impl Default for ContextOpts {
    fn default() -> Self {
        Self {
            body: false,
            max_lines: DEFAULT_BODY_MAX_LINES,
            max_bytes: None,
            hops: 1,
        }
    }
}

#[derive(Clone)]
struct DefRow {
    path: String,
    line: i64,
    line_end: i64,
    kind: String,
    qualname: String,
    signature: String,
    return_type: String,
}

fn load_definition(conn: &Connection, id: i64) -> Result<DefRow> {
    let def_sql = "SELECT s.file_path, s.line_start, s.line_end, s.kind, s.qualname, s.signature, s.return_type
                   FROM symbols s WHERE s.id = ?1";
    conn.query_row(def_sql, [id], |r| {
        Ok(DefRow {
            path: r.get(0)?,
            line: r.get(1)?,
            line_end: r.get(2)?,
            kind: r.get(3)?,
            qualname: r.get(4)?,
            signature: r.get(5)?,
            return_type: r.get(6)?,
        })
    })
    .map_err(Into::into)
}

struct ResolvedContext {
    id: i64,
    def: DefRow,
    callers: Vec<Pointer>,
    callers_total: usize,
    callees: Vec<Pointer>,
    callees_total: usize,
}

/// One-call symbol context (Amendment 17): definition line with signature,
/// direct callers, and direct callees — replaces composing callers/callees/
/// symbols for "what does this symbol do and who uses it" questions.
pub fn context(
    ctx: &QueryCtx<'_>,
    name: &str,
    limit: usize,
    opts: ContextOpts,
) -> Result<LineQuery> {
    context_many(ctx, &[name.to_string()], limit, opts)
}

/// Batched symbol context for 1..=MAX_CONTEXT_BATCH symbols (fail-fast on any
/// missing or ambiguous symbol) with optional `--max-bytes` line-boundary cap.
pub fn context_many(
    ctx: &QueryCtx<'_>,
    names: &[String],
    limit: usize,
    opts: ContextOpts,
) -> Result<LineQuery> {
    check_batch_size(names)?;
    if !(1..=2).contains(&opts.hops) {
        return Err(EgError::Usage(format!(
            "context: hops must be 1 or 2 (got {})",
            opts.hops
        )));
    }
    let limit = clamp_limit(limit)?.min(50);
    let batch = resolve_batch(ctx, &unique_names(names)?, limit)?;

    let (header, stale) = staleness_header(ctx, &batch.files);
    crate::journal::set_src_bytes(crate::query::sum_src_bytes(ctx.conn, &batch.files));
    let mut header_lines = vec![CONTEXT_CAVEAT.to_string()];
    if let Some(h) = header {
        header_lines.extend(h.lines().map(str::to_string));
    }
    let body_lines = render_bodies(ctx, &batch.items, opts)?;
    let lq = finish_context(header_lines, body_lines, (batch.shown, batch.total), opts);
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(lq.shown, batch.total),
        stale,
        batch.ambiguous,
    );
    Ok(lq)
}

fn check_batch_size(names: &[String]) -> Result<()> {
    if names.is_empty() {
        return Err(EgError::Usage(
            "context requires at least one symbol".into(),
        ));
    }
    if names.len() > MAX_CONTEXT_BATCH {
        return Err(EgError::Usage(format!(
            "context accepts at most {MAX_CONTEXT_BATCH} symbols per call"
        )));
    }
    Ok(())
}

/// Trimmed names in first-seen order; an empty name is a usage error.
fn unique_names(names: &[String]) -> Result<Vec<String>> {
    let mut unique = Vec::with_capacity(names.len());
    let mut seen = HashSet::new();
    for raw in names {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(EgError::Usage("empty symbol name".into()));
        }
        if seen.insert(trimmed.to_string()) {
            unique.push(trimmed.to_string());
        }
    }
    Ok(unique)
}

/// Resolved symbols plus the aggregate counts the journal and staleness
/// header need.
struct ContextBatch {
    items: Vec<ResolvedContext>,
    files: BTreeSet<String>,
    total: usize,
    shown: usize,
    ambiguous: usize,
}

fn resolve_batch(ctx: &QueryCtx<'_>, names: &[String], limit: usize) -> Result<ContextBatch> {
    let conn = ctx.conn;
    let mut batch = ContextBatch {
        items: Vec::with_capacity(names.len()),
        files: BTreeSet::new(),
        total: 0,
        shown: 0,
        ambiguous: 0,
    };
    let mut seen_ids = HashSet::new();
    for name in names {
        let (ids, _) = resolve_targets(ctx, name, None)?;
        for id in ids {
            if !seen_ids.insert(id) {
                continue;
            }
            if batch.items.len() >= MAX_CONTEXT_BATCH {
                break;
            }
            let def = load_definition(conn, id)?;
            let (callers, callers_total) = direct_callers(conn, &[id], limit)?;
            let (callees, callees_total) = direct_callees(conn, &[id], limit)?;
            batch.files.insert(def.path.clone());
            batch.files.extend(callers.iter().map(|p| p.file.clone()));
            batch.files.extend(callees.iter().map(|p| p.file.clone()));
            batch.total += callers_total + callees_total;
            batch.shown += callers.len() + callees.len();
            batch.ambiguous += callers
                .iter()
                .chain(callees.iter())
                .filter(|p| !p.tag.is_empty())
                .count();
            batch.items.push(ResolvedContext {
                id,
                def,
                callers,
                callers_total,
                callees,
                callees_total,
            });
        }
    }
    Ok(batch)
}

fn render_bodies(
    ctx: &QueryCtx<'_>,
    items: &[ResolvedContext],
    opts: ContextOpts,
) -> Result<Vec<String>> {
    let mut body_lines = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            body_lines.push("---".to_string());
        }
        append_context_body(ctx, item, opts, &mut body_lines)?;
    }
    let target_files: Vec<String> = items.iter().map(|i| i.def.path.clone()).collect();
    let target_syms: Vec<String> = items.iter().map(|i| i.def.qualname.clone()).collect();
    if items.len() >= 2 {
        let seed_ids: Vec<i64> = items.iter().map(|i| i.id).collect();
        let bridges = super::ego::find_seed_bridges(ctx.conn, &seed_ids)?;
        if !bridges.is_empty() {
            body_lines.push(format!("bridges ({}):", bridges.len()));
            body_lines.extend(bridges);
        }
    }
    if opts.hops == 2 {
        let seed_ids: Vec<i64> = items.iter().map(|i| i.id).collect();
        let mut exclude: HashSet<String> = target_syms.iter().cloned().collect();
        for item in items {
            for p in item.callers.iter().chain(item.callees.iter()) {
                if let Some(qn) = p.detail.split_whitespace().next() {
                    exclude.insert(qn.to_string());
                }
            }
        }
        let hubs = super::ego::find_two_hop_hubs(ctx.conn, &seed_ids, &exclude, 10)?;
        if !hubs.is_empty() {
            body_lines.push(format!("2-hop hubs ({}):", hubs.len()));
            body_lines.extend(hubs);
        }
        let related_types = super::ego::find_related_types(ctx.conn, &seed_ids, &exclude, 10)?;
        if !related_types.is_empty() {
            body_lines.push(format!("related types / traits ({}):", related_types.len()));
            body_lines.extend(related_types);
        }
    }
    crate::query::mem_surface::append_anchored_memories(
        ctx,
        &target_files,
        &target_syms,
        &mut body_lines,
    );
    Ok(body_lines)
}

/// Join header and body, applying the `--max-bytes` cap on line boundaries.
fn finish_context(
    mut header_lines: Vec<String>,
    body_lines: Vec<String>,
    (shown, total): (usize, usize),
    opts: ContextOpts,
) -> LineQuery {
    if let Some(budget) = clamp_max_bytes(opts.max_bytes) {
        let total_bytes: usize = header_lines
            .iter()
            .chain(body_lines.iter())
            .map(|l| l.len() + 1)
            .sum();
        let (lines, _, capped) =
            cap_lines_by_bytes(&header_lines, &body_lines, budget, |_, kept_bytes| {
                format!("[budget capped: {kept_bytes} of {total_bytes} bytes]")
            });
        if capped {
            let mut lq = LineQuery::new(lines, String::new(), shown);
            lq.truncated = true;
            return lq;
        }
    }
    header_lines.extend(body_lines);
    let mut lq = LineQuery::new(header_lines, String::new(), shown);
    lq.truncated = shown < total;
    lq
}

fn append_context_body(
    ctx: &QueryCtx<'_>,
    item: &ResolvedContext,
    opts: ContextOpts,
    out: &mut Vec<String>,
) -> Result<()> {
    let def = &item.def;
    out.push(format_def_line(def));

    if matches!(
        SymbolKind::parse(&def.kind),
        Some(SymbolKind::Class | SymbolKind::Trait | SymbolKind::Interface)
    ) {
        let type_limit = item.callers.len().max(item.callees.len()).max(10);
        append_type_details(ctx.conn, item.id, &def.qualname, type_limit, out)?;
    }

    if opts.body {
        out.extend(read_symbol_body(ctx.root, def, opts.max_lines));
    }

    append_section("callers", &item.callers, item.callers_total, out);
    append_section("callees", &item.callees, item.callees_total, out);
    Ok(())
}

fn format_def_line(def: &DefRow) -> String {
    let mut sig = if def.signature.is_empty() {
        String::new()
    } else {
        format!(" {}", sanitize(&def.signature))
    };
    if !def.return_type.is_empty() && !def.signature.contains(&def.return_type) {
        sig.push_str(&format!(" -> {}", sanitize(&def.return_type)));
    }
    let lines = (def.line_end - def.line + 1).max(1);
    format!(
        "{}:{}-{} {} {} [{lines}L]{sig}",
        sanitize(&def.path),
        def.line,
        def.line_end,
        sanitize(&def.kind),
        sanitize(&def.qualname),
    )
}

fn append_section(label: &str, items: &[Pointer], total: usize, out: &mut Vec<String>) {
    out.push(format!("{label} (showing {} of {total}):", items.len()));
    out.extend(items.iter().map(|p| p.render()));
}

fn append_type_details(
    conn: &Connection,
    id: i64,
    qualname: &str,
    limit: usize,
    out: &mut Vec<String>,
) -> Result<()> {
    let lim = limit as i64;
    let mut bases_stmt = conn.prepare(&format!(
        "SELECT COALESCE(ds.qualname, e.dst_name)
         FROM edges e LEFT JOIN symbols ds ON ds.id = e.dst_id
         WHERE e.src_id = ?1 AND e.kind = '{}'
         ORDER BY 1 LIMIT ?2",
        EdgeKind::Inherits.as_str()
    ))?;
    let bases: Vec<String> = bases_stmt
        .query_map(rusqlite::params![id, lim], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .map(|b| sanitize(&b))
        .collect();
    if !bases.is_empty() {
        out.push(format!("bases: {}", bases.join(", ")));
    }

    let mut impl_stmt = conn.prepare(&format!(
        "SELECT s.qualname
         FROM edges e JOIN symbols s ON s.id = e.src_id
         WHERE e.dst_id = ?1 AND e.kind = '{}'
         ORDER BY s.file_path, s.line_start, s.qualname LIMIT ?2",
        EdgeKind::Inherits.as_str()
    ))?;
    let impls: Vec<String> = impl_stmt
        .query_map(rusqlite::params![id, lim], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .map(|s| sanitize(&s))
        .collect();
    if !impls.is_empty() {
        out.push(format!("implementors: {}", impls.join(", ")));
    }

    let mut fields_stmt = conn.prepare(
        "SELECT field, target_qualname FROM class_fields
         WHERE class_qualname = ?1
         ORDER BY field, target_qualname LIMIT ?2",
    )?;
    let fields: Vec<String> = fields_stmt
        .query_map(rusqlite::params![qualname, lim], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .map(|(f, t)| {
            if t.is_empty() {
                sanitize(&f)
            } else {
                format!("{}: {}", sanitize(&f), sanitize(&t))
            }
        })
        .collect();
    if !fields.is_empty() {
        out.push(format!("fields: {}", fields.join(", ")));
    }
    Ok(())
}

/// Open and read `rel` under `root`, rejecting `..` traversal, symlink escapes,
/// non-files, and files exceeding `crate::walk::MAX_FILE_SIZE` (1 MiB).
fn read_contained_file(root: &Path, rel: &str) -> std::result::Result<Vec<u8>, &'static str> {
    let canon_root = root.canonicalize().map_err(|_| "body: (unavailable)")?;
    let canon_target = root
        .join(rel)
        .canonicalize()
        .map_err(|_| "body: (missing)")?;
    if !canon_target.starts_with(&canon_root) {
        return Err("body: (rejected: path outside repository root)");
    }
    crate::walk::read_bounded(&canon_target).map_err(|e| {
        if e.to_string().contains("1 MiB") {
            "body: (skipped: file exceeds 1 MiB)"
        } else {
            "body: (unavailable)"
        }
    })
}

/// Slice `[line_start..=line_end]` (1-based) from `bytes`, clamping
/// `max_lines` to `1..=MAX_BODY_LINES` and appending `... truncated (+M lines)`.
fn slice_symbol_body(bytes: &[u8], def: &DefRow, max_lines: usize) -> Vec<String> {
    let max_lines = max_lines.clamp(1, MAX_BODY_LINES);
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() || def.line < 1 {
        return vec!["body: (empty)".to_string()];
    }
    let start_idx = usize::try_from(def.line - 1).unwrap_or(0);
    if start_idx >= lines.len() {
        return vec!["body: (unavailable: file shortened)".to_string()];
    }
    let end_idx = usize::try_from(def.line_end.max(def.line) - 1)
        .unwrap_or(start_idx)
        .min(lines.len() - 1);
    let slice = &lines[start_idx..=end_idx];
    let shown = slice.len().min(max_lines);
    let mut out = Vec::with_capacity(shown + 2);
    out.push("body:".to_string());
    out.extend(slice[..shown].iter().map(|l| (*l).to_string()));
    if slice.len() > shown {
        out.push(format!("... truncated (+{} lines)", slice.len() - shown));
    }
    out
}

/// Read the indexed symbol's source slice `[line_start..=line_end]` from disk.
fn read_symbol_body(root: &Path, def: &DefRow, max_lines: usize) -> Vec<String> {
    match read_contained_file(root, &def.path) {
        Ok(bytes) => slice_symbol_body(&bytes, def, max_lines),
        Err(msg) => vec![msg.to_string()],
    }
}
