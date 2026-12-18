//! Reverse-dependency impact queries and their traversal bookkeeping.

mod cochange;
mod deep;
mod diff;
mod diff_cache;
pub(crate) mod diff_parse;
mod direct;
pub(crate) mod git_cache;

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
/// edge kinds, optional git co-change augmentation, `--symbol` narrowing, and
/// `--split-tests` sectioning.
pub struct ImpactOpts {
    pub sites: bool,
    pub depth: usize,
    pub kinds: Vec<EdgeKind>,
    pub co_change: bool,
    pub symbol: Option<String>,
    pub split_tests: bool,
}

/// Section labels for `--split-tests`; empty everywhere else.
const PRODUCTION_SECTION: &str = "production";
const TESTS_SECTION: &str = "tests";

/// The pointer section a row belongs to (`""` when `--split-tests` is off).
fn row_section(is_test: bool, split: bool) -> &'static str {
    match (split, is_test) {
        (false, _) => "",
        (true, true) => TESTS_SECTION,
        (true, false) => PRODUCTION_SECTION,
    }
}

/// A resolved impact target: the file, the header note when the argument was a
/// symbol name, and the symbol ids the SQL must scope to (empty = whole file).
struct ImpactTarget {
    rel: String,
    symbol_origin: Option<String>,
    target_ids: Vec<i64>,
}

fn resolve_impact_target(
    qctx: &QueryCtx<'_>,
    file: &str,
    symbol: Option<&str>,
) -> Result<ImpactTarget> {
    if file.trim().is_empty() {
        let Some(name) = symbol.filter(|s| !s.trim().is_empty()) else {
            return Err(EgError::not_indexed(file));
        };
        let Some((rel, matched, ids)) = symbol_defining_file(qctx, name)? else {
            return Err(EgError::NoResults(format!("symbol '{name}' not in index")));
        };
        return Ok(ImpactTarget {
            rel,
            symbol_origin: Some(matched),
            target_ids: ids,
        });
    }
    let norm = normalize_repo_path(qctx.root, file);
    if let Some(rel) = indexed_file_opt(qctx.conn, &norm)? {
        let Some(name) = symbol else {
            return Ok(ImpactTarget {
                rel,
                symbol_origin: None,
                target_ids: Vec::new(),
            });
        };
        let (ids, matched) = symbol_ids_in_file(qctx, &rel, name)?;
        return Ok(ImpactTarget {
            rel,
            symbol_origin: Some(matched),
            target_ids: ids,
        });
    }
    let Some((rel, matched, ids)) = symbol_defining_file(qctx, &norm)? else {
        return Err(EgError::not_indexed(file));
    };
    if let Some(name) = symbol {
        let (scoped_ids, scoped_matched) = symbol_ids_in_file(qctx, &rel, name)?;
        return Ok(ImpactTarget {
            rel,
            symbol_origin: Some(scoped_matched),
            target_ids: scoped_ids,
        });
    }
    Ok(ImpactTarget {
        rel,
        symbol_origin: Some(matched),
        target_ids: ids,
    })
}

/// Symbol ids for `name` that are defined in `rel`, plus the matched qualname.
/// Exit 1 when `name` does not resolve inside `rel`; exit 2 when several
/// distinct symbols inside `rel` share the name.
fn symbol_ids_in_file(qctx: &QueryCtx<'_>, rel: &str, name: &str) -> Result<(Vec<i64>, String)> {
    let (ids, _) = target_ids(qctx.conn, qctx.root, name)?;
    let mut kept: Vec<(i64, i64, String)> = Vec::new();
    if !ids.is_empty() {
        crate::db::for_each_chunk(qctx.conn, &ids, |conn, placeholders, chunk| {
            let sql = format!(
                "SELECT s.id, s.line_start, s.qualname FROM symbols s
                 WHERE s.file_path = ?1 AND s.id IN ({placeholders})
                 ORDER BY s.line_start, s.qualname"
            );
            let mut stmt = conn.prepare(&sql)?;
            let mut params = id_params(chunk);
            params.insert(0, rusqlite::types::Value::from(rel.to_string()));
            let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                kept.push(row?);
            }
            Ok(())
        })?;
    }
    if kept.is_empty() {
        return Err(EgError::NoResults(format!(
            "symbol '{name}' not found in {rel}"
        )));
    }
    if kept.len() > 1 {
        let candidates: Vec<NameCandidate> = kept
            .iter()
            .take(MAX_AMBIGUOUS_CANDIDATES)
            .map(|(_, line, qualname)| (rel.to_string(), *line, qualname.clone()))
            .collect();
        return Err(EgError::Ambiguous {
            name: name.to_string(),
            total: kept.len(),
            candidates,
            role: None,
        });
    }
    let matched = kept[0].2.clone();
    Ok((kept.into_iter().map(|(id, _, _)| id).collect(), matched))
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
        symbol,
        split_tests,
        ..
    } = opts;
    let limit = clamp_limit(limit)?;
    let depth = depth.clamp(1, crate::query::MAX_DEPTH);
    let kind_sql = db::edge_kind_sql(&kinds);
    let target = resolve_impact_target(qctx, file, symbol.as_deref())?;
    let target_ids = target.target_ids;
    let rel = target.rel;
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
        target_ids: &target_ids,
        split_tests,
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

    if split_tests {
        // Stable partition keeps each section's file order intact.
        out.pointers.sort_by_key(|p| p.section == TESTS_SECTION);
    }
    if let Some(matched) = target.symbol_origin {
        let origin_label = if file.trim().is_empty() {
            symbol.as_deref().unwrap_or("")
        } else {
            file
        };
        prepend_header(
            &mut out,
            &format!(
                "symbol resolved: '{}' -> {}",
                sanitize(origin_label),
                sanitize(&matched)
            ),
        );
    }
    Ok(out)
}

/// Impact query with anchored memory surfacing: runs AST impact, journals it,
/// and appends up to 2 valid anchored gotcha/decision notes when present.
pub fn impact_with_memory(
    qctx: &QueryCtx<'_>,
    file: &str,
    limit: usize,
    opts: ImpactOpts,
) -> Result<LineQuery> {
    let target = resolve_impact_target(qctx, file, opts.symbol.as_deref())?;
    let syms: Vec<String> = target.symbol_origin.into_iter().collect();
    let out = impact(qctx, file, limit, opts)?;
    let ambiguous = out.pointers.iter().filter(|p| !p.tag.is_empty()).count();
    let stderr = journal_output(&out, ambiguous);
    let mut lines: Vec<String> = render_output(&out)
        .lines()
        .map(ToString::to_string)
        .collect();
    crate::query::mem_surface::append_anchored_memories(qctx, &[target.rel], &syms, &mut lines);
    Ok(LineQuery::new(lines, stderr, out.shown))
}

/// Impact query with `--co-change`: runs AST impact, excludes AST-reported
/// files from `co_changes`, and appends the `co-changed (git history):` section.
pub fn impact_cochange(
    qctx: &QueryCtx<'_>,
    file: &str,
    limit: usize,
    opts: ImpactOpts,
) -> Result<LineQuery> {
    let target = resolve_impact_target(qctx, file, opts.symbol.as_deref())?;
    let rel = target.rel;
    let syms: Vec<String> = target.symbol_origin.into_iter().collect();
    match impact(qctx, file, limit, opts) {
        Ok(out) => {
            let excluded: std::collections::HashSet<String> =
                out.pointers.iter().map(|p| p.file.clone()).collect();
            let hits = cochange::query_co_changes(
                qctx.conn,
                std::slice::from_ref(&rel),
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
            crate::query::mem_surface::append_anchored_memories(qctx, &[rel], &syms, &mut lines);
            Ok(LineQuery::new(lines, stderr, out.shown + hits.len()))
        }
        Err(err @ EgError::NoResultsCaveated { caveat, .. }) => {
            let hits = cochange::query_co_changes(
                qctx.conn,
                std::slice::from_ref(&rel),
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
            crate::query::mem_surface::append_anchored_memories(qctx, &[rel], &syms, &mut lines);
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

/// The file defining a symbol, routed through `resolve::target_ids`, plus its
/// matched qualname and symbol ids. Returns `EgError::Ambiguous` when the
/// resolved candidates span >1 distinct file.
fn symbol_defining_file(
    qctx: &QueryCtx<'_>,
    name: &str,
) -> Result<Option<(String, String, Vec<i64>)>> {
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
    Ok(Some((first_path.clone(), cands[0].2.clone(), ids)))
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
    /// Resolved symbol ids to scope to; empty means the whole file.
    target_ids: &'a [i64],
    split_tests: bool,
}

impl ImpactCtx<'_> {
    /// `AND e.dst_id IN (...)` narrowing for `--symbol` (plus `AND s.file_path != ?1`
    /// so symbol-scoped impact reports external dependents rather than intra-file
    /// helpers/unit tests); empty for file-wide queries.
    fn dst_scope(&self) -> String {
        if self.target_ids.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = self.target_ids.iter().map(i64::to_string).collect();
            format!(" AND e.dst_id IN ({}) AND s.file_path != ?1", ids.join(","))
        }
    }
}

fn impact_with_caveat(mut out: QueryOutput, caveat: &str, extended: bool) -> QueryOutput {
    if extended {
        prepend_header(&mut out, caveat);
    }
    out
}
