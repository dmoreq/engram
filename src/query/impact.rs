//! Reverse-dependency impact queries and their traversal bookkeeping.

mod cochange;
mod deep;
mod diff;
mod diff_parse;
mod direct;

use super::*;
use deep::impact_deep;
pub use diff::impact_diff;
use direct::{impact_direct_grouped, impact_direct_sites};

/// `--edges` accepted kinds plus `all`. `type_ref` rows are storage-only
/// (no surface reads them), so the CLI keeps rejecting that spelling.
const EDGE_CLI_KINDS: [EdgeKind; 3] = [EdgeKind::Calls, EdgeKind::Imports, EdgeKind::Inherits];

/// Validate a `--edges` spec into its kinds (sorted, deduplicated). Called at
/// the service boundary so `CommandRequest::Impact` carries validated kinds.
pub(crate) fn parse_edge_kinds(spec: &str) -> Result<Vec<EdgeKind>> {
    let mut out: Vec<EdgeKind> = Vec::new();
    let mut saw_all = false;
    for raw in spec.split(',') {
        let part = raw.trim();
        if part == "all" {
            saw_all = true;
            out.extend(EDGE_CLI_KINDS);
            continue;
        }
        match EdgeKind::parse(part) {
            Some(kind) if EDGE_CLI_KINDS.contains(&kind) => out.push(kind),
            _ => {
                let mut names: Vec<&str> =
                    EDGE_CLI_KINDS.iter().map(|kind| kind.as_str()).collect();
                names.push("all");
                let accepted = names.join(",");
                return Err(EgError::Usage(match part {
                    "" => format!("--edges requires {accepted}"),
                    other => format!("unknown --edges value '{other}' ({accepted})"),
                }));
            }
        }
    }
    if saw_all && spec.split(',').any(|p| p.trim() != "all") {
        return Err(EgError::Usage(
            "--edges all cannot be combined with explicit kinds".to_string(),
        ));
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Source-symbol join `edges e -> symbols s`, for statements that read the
/// source symbol without its file. Same alias set as
/// [`crate::db::EDGE_SRC_FILE_JOIN`], the one home for the source-side join
/// vocabulary. Lives here because impact is its only consumer.
pub(crate) const EDGE_SRC_JOIN: &str = "JOIN symbols s ON s.id = e.src_id";

/// Destination-side join shared by impact SQL statements that filter on the
/// destination file: edge -> destination symbol. Uses denormalized `file_path`.
const IMPACT_DST_JOIN: &str = "JOIN symbols ds ON ds.id = e.dst_id";

fn impact_empty_detail(kinds: &[EdgeKind]) -> String {
    let has_imports = kinds.contains(&EdgeKind::Imports);
    let has_inherits = kinds.contains(&EdgeKind::Inherits);
    match (has_imports, has_inherits) {
        (true, true) => "0 impacting files found (unresolved imports/bases are omitted)",
        (true, false) => "0 impacting files found (unresolved imports are omitted)",
        (false, true) => "0 impacting files found (unresolved bases are omitted)",
        (false, false) => "0 impacting files found",
    }
    .to_string()
}

fn impact_no_results(ctx: &ImpactCtx<'_>) -> EgError {
    EgError::NoResultsCaveated {
        caveat: ctx.caveat,
        detail: impact_empty_detail(ctx.kinds),
    }
}

/// Impact query options: call-site vs grouped, traversal depth, validated
/// edge kinds, and optional git co-change augmentation.
pub struct ImpactOpts {
    pub sites: bool,
    pub depth: usize,
    pub kinds: Vec<EdgeKind>,
    pub co_change: bool,
}

fn resolve_impact_target(qctx: &QueryCtx<'_>, file: &str) -> Result<(String, Option<String>)> {
    let norm = normalize_repo_path(qctx.root, file);
    match indexed_file_opt(qctx.conn, &norm)? {
        Some(rel) => Ok((rel, None)),
        None => match symbol_defining_file(qctx, &norm)? {
            Some((rel, matched)) => Ok((rel, Some(matched))),
            None => Err(EgError::not_indexed(file)),
        },
    }
}

pub fn impact(
    qctx: &QueryCtx<'_>,
    file: &str,
    limit: usize,
    opts: ImpactOpts,
) -> Result<QueryOutput> {
    let ImpactOpts {
        sites,
        depth,
        kinds,
        ..
    } = opts;
    let limit = clamp_limit(limit)?;
    let depth = depth.clamp(1, crate::query::MAX_DEPTH);
    let kind_sql = db::edge_kind_sql(&kinds);
    let (rel, symbol_origin) = resolve_impact_target(qctx, file)?;
    let extended = depth > 1 || kinds.iter().any(|k| *k != EdgeKind::Calls);
    let caveat = if extended {
        if kinds.iter().any(|k| *k != EdgeKind::Calls) {
            IMPACT_EDGES_CAVEAT
        } else {
            IMPACT_CALLS_CAVEAT
        }
    } else {
        ""
    };
    if depth > 1 && sites {
        return Err(EgError::Usage(
            "--sites is only valid with --depth 1".to_string(),
        ));
    }

    let ctx = ImpactCtx {
        rel: &rel,
        limit,
        depth,
        kind_sql: &kind_sql,
        caveat,
        kinds: &kinds,
        extended,
    };
    let mut out = if depth == 1 {
        if !sites {
            impact_direct_grouped(qctx, &ctx)?
        } else {
            impact_direct_sites(qctx, &ctx)?
        }
    } else {
        impact_deep(qctx, &ctx)?
    };

    if let Some(matched) = symbol_origin {
        prepend_header(
            &mut out,
            &format!(
                "symbol resolved: '{}' -> {}",
                sanitize(file),
                sanitize(&matched)
            ),
        );
    }
    let guards =
        crate::memory::find_guarding_notes_filtered(qctx.root, &[&rel], &[], &["decision"], 1);
    let guard_lines = crate::memory::cap_ambient_memory_lines(
        guards
            .iter()
            .map(|g| {
                format!(
                    "warning: guarded by decision '{}': {}",
                    sanitize(&g.key),
                    sanitize(&g.summary)
                )
            })
            .collect(),
        crate::memory::AMBIENT_MEMORY_CAP_BYTES,
    );
    for line in guard_lines {
        prepend_header(&mut out, &line);
    }
    Ok(out)
}

/// Impact query with `--co-change`: runs AST impact, excludes AST-reported
/// files from `co_changes`, and appends the `co-changed (git history):` section.
pub fn impact_cochange(
    qctx: &QueryCtx<'_>,
    file: &str,
    limit: usize,
    opts: ImpactOpts,
) -> Result<LineQuery> {
    let (rel, _) = resolve_impact_target(qctx, file)?;
    match impact(qctx, file, limit, opts) {
        Ok(out) => {
            let excluded: std::collections::HashSet<String> =
                out.pointers.iter().map(|p| p.file.clone()).collect();
            let hits = cochange::query_co_changes(
                qctx.conn,
                &[rel],
                &excluded,
                cochange::CO_CHANGE_LIMIT,
            )?;
            let ambiguous = out.pointers.iter().filter(|p| !p.tag.is_empty()).count();
            let stderr = journal_output(&out, ambiguous);
            let mut lines: Vec<String> = render_output(&out)
                .lines()
                .map(ToString::to_string)
                .collect();
            cochange::format_co_change_section(&hits, &mut lines);
            Ok(LineQuery::new(lines, stderr, out.shown + hits.len()))
        }
        Err(err @ EgError::NoResultsCaveated { caveat, .. }) => {
            let hits = cochange::query_co_changes(
                qctx.conn,
                &[rel],
                &std::collections::HashSet::new(),
                cochange::CO_CHANGE_LIMIT,
            )?;
            if hits.is_empty() {
                return Err(err);
            }
            let mut lines = Vec::new();
            if !caveat.is_empty() {
                lines.push(caveat.to_string());
            }
            cochange::format_co_change_section(&hits, &mut lines);
            crate::journal::record_result(
                crate::journal::OutcomeCounts::of(hits.len(), hits.len()),
                false,
                0,
            );
            Ok(LineQuery::new(lines, String::new(), hits.len()))
        }
        Err(err) => Err(err),
    }
}

/// The file defining a symbol, routed through `resolve::target_ids`.
/// Returns `EgError::Ambiguous` when the resolved candidates span >1 distinct
/// file.
fn symbol_defining_file(qctx: &QueryCtx<'_>, name: &str) -> Result<Option<(String, String)>> {
    let (ids, cands) = target_ids(qctx.conn, qctx.root, name)?;
    if ids.is_empty() {
        return Ok(None);
    }
    let first_path = &cands[0].0;
    if cands.iter().any(|c| &c.0 != first_path) {
        return Err(EgError::Ambiguous {
            name: name.to_string(),
            total: ids.len(),
            candidates: cands,
            role: None,
        });
    }
    Ok(Some((first_path.clone(), cands[0].2.clone())))
}

/// Shared, immutable arguments for the three impact phases. The phases stay
/// contiguous; this is not a generic query framework.
struct ImpactCtx<'a> {
    rel: &'a str,
    limit: usize,
    depth: usize,
    kind_sql: &'a str,
    caveat: &'static str,
    kinds: &'a [EdgeKind],
    extended: bool,
}

fn impact_with_caveat(mut out: QueryOutput, caveat: &str, extended: bool) -> QueryOutput {
    if extended {
        prepend_header(&mut out, caveat);
    }
    out
}
