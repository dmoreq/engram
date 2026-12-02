//! Per-pair and scope-level freshness for `eg reuse`, delegating stat/budget/hash
//! checks to `crate::query::staleness`.

use std::collections::{HashMap, HashSet};

use rusqlite::OptionalExtension;

use super::status::ResolvedScope;
use super::*;
use crate::query::staleness::{
    check_file_meta_budgeted, check_stat_budgeted, hash_file_matches, safe_index_path,
    FileFreshness, HASH_BUDGET,
};

#[derive(Clone, Copy)]
pub(super) struct CheckResult {
    state: Freshness,
    reason: Option<UnknownReason>,
}

const fn cr(state: Freshness, reason: Option<UnknownReason>) -> CheckResult {
    CheckResult { state, reason }
}

#[derive(Default)]
pub(crate) struct FreshnessReport {
    pub(super) state: Freshness,
    pub(super) changed_files: usize,
    pub(super) checked_files: usize,
    pub(super) unknown_count: usize,
    pub(super) unknown_reason: Option<UnknownReason>,
}

impl FreshnessReport {
    pub(super) fn headers(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.changed_files > 0 {
            out.push(format!(
                "eg: {} of {} result files changed since build — run eg build",
                self.changed_files, self.checked_files
            ));
        }
        if self.unknown_count > 0 {
            out.push(format!(
                "eg: freshness unknown ({}) — run eg build",
                self.unknown_reason
                    .map(|r| r.as_str())
                    .unwrap_or(UnknownReason::NewFile.as_str())
            ));
        }
        out
    }
}

struct Checker<'a> {
    ctx: &'a QueryCtx<'a>,
    remaining_bytes: u64,
    preloaded: Option<HashMap<String, (i64, i64, i64)>>,
    stmt: Option<rusqlite::Statement<'a>>,
}

impl<'a> Checker<'a> {
    fn new(
        ctx: &'a QueryCtx<'a>,
        preloaded: Option<HashMap<String, (i64, i64, i64)>>,
    ) -> Result<Self> {
        let stmt = if preloaded.is_none() {
            Some(
                ctx.conn
                    .prepare("SELECT mtime, size, content_hash FROM files WHERE path = ?1")?,
            )
        } else {
            None
        };
        Ok(Self {
            ctx,
            remaining_bytes: HASH_BUDGET,
            preloaded,
            stmt,
        })
    }

    #[cfg(test)]
    fn check(&mut self, rel: &str) -> Result<CheckResult> {
        let stored = self.lookup_stored(rel)?;
        let verdict =
            check_file_meta_budgeted(self.ctx.root, rel, stored, &mut self.remaining_bytes);
        Ok(map_verdict(verdict, &self.ctx.root.join(rel), stored))
    }

    fn lookup_stored(&mut self, rel: &str) -> Result<Option<(i64, i64, i64)>> {
        if let Some(map) = &self.preloaded {
            return Ok(map.get(rel).copied());
        }
        let Some(stmt) = &mut self.stmt else {
            return Ok(None);
        };
        Ok(stmt
            .query_row([rel], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .optional()?)
    }
}

fn map_verdict(
    verdict: FileFreshness,
    abs: &std::path::Path,
    stored: Option<(i64, i64, i64)>,
) -> CheckResult {
    match verdict {
        FileFreshness::Fresh => cr(Freshness::Fresh, None),
        FileFreshness::Changed => cr(Freshness::Stale, None),
        FileFreshness::Deleted => cr(Freshness::Stale, Some(UnknownReason::DeletedFile)),
        FileFreshness::NewFile => cr(Freshness::Unknown, Some(UnknownReason::NewFile)),
        FileFreshness::UnsafePath => cr(Freshness::Stale, Some(UnknownReason::UnsafePath)),
        FileFreshness::StatError => cr(Freshness::Stale, Some(UnknownReason::StatError)),
        FileFreshness::HashBudget => cr(Freshness::Unknown, Some(UnknownReason::HashBudget)),
        FileFreshness::NeedsHash => {
            let expected = stored.map(|s| s.2).unwrap_or(0);
            match hash_file_matches(abs, expected) {
                Some(true) => cr(Freshness::Fresh, None),
                Some(false) => cr(Freshness::Stale, None),
                None => cr(Freshness::Stale, Some(UnknownReason::StatError)),
            }
        }
    }
}

fn preload_files(
    conn: &rusqlite::Connection,
    paths: &[String],
) -> Result<HashMap<String, (i64, i64, i64)>> {
    let mut map = HashMap::with_capacity(paths.len());
    let refs: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|p| *p != "<proposal>")
        .collect();
    if refs.is_empty() {
        return Ok(map);
    }
    crate::db::for_each_chunk(conn, &refs, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT path, mtime, size, content_hash FROM files WHERE path IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            map.insert(r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?));
        }
        Ok(())
    })?;
    Ok(map)
}

fn reason_rank(reason: UnknownReason) -> u8 {
    match reason {
        UnknownReason::WalkError => 5,
        UnknownReason::NewFile => 4,
        UnknownReason::HashBudget => 3,
        UnknownReason::UnsafePath => 2,
        UnknownReason::StatError => 1,
        UnknownReason::DeletedFile => 0,
    }
}

type PreloadedMap = HashMap<String, (i64, i64, i64)>;

fn preload_scope_files(
    ctx: &QueryCtx<'_>,
    scope: &ResolvedScope,
    candidates: &[ReuseCandidate],
) -> Result<(Vec<String>, PreloadedMap)> {
    if candidates.is_empty() && scope.is_repo() {
        let mut stmt = ctx
            .conn
            .prepare("SELECT path, mtime, size, content_hash FROM files ORDER BY path")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut paths = Vec::new();
        let mut map = HashMap::new();
        for row in rows {
            let (path, mtime, size, hash) = row?;
            paths.push(path.clone());
            map.insert(path, (mtime, size, hash));
        }
        return Ok((paths, map));
    }
    if candidates.is_empty() {
        let map = preload_files(ctx.conn, &scope.files)?;
        return Ok((scope.files.clone(), map));
    }
    let paths = candidate_files(candidates);
    let map = preload_files(ctx.conn, &paths)?;
    Ok((paths, map))
}

fn check_files_against_walk(
    checker: &mut Checker<'_>,
    files: Vec<String>,
    walked_map: &HashMap<String, &crate::walk::WalkedFile>,
) -> Result<HashMap<String, CheckResult>> {
    let mut results = HashMap::new();
    let mut seen = HashSet::new();
    for file in files {
        // Proposal candidates have no backing file; stat-ing the sentinel
        // path fails on Windows (InvalidInput) and misreports elsewhere.
        if file == "<proposal>" || !seen.insert(file.clone()) {
            continue;
        }
        let res = match (
            walked_map.get(&file),
            checker
                .preloaded
                .as_ref()
                .and_then(|m| m.get(&file).copied()),
        ) {
            (Some(_), Some(_)) if !safe_index_path(&file) => {
                cr(Freshness::Stale, Some(UnknownReason::UnsafePath))
            }
            (Some(wf), Some(stored)) => {
                let verdict = check_stat_budgeted(
                    wf.size,
                    Some(wf.mtime),
                    stored.0,
                    stored.1,
                    &mut checker.remaining_bytes,
                );
                map_verdict(verdict, &wf.abs, Some(stored))
            }
            _ => {
                let stored = checker.lookup_stored(&file)?;
                let verdict = check_file_meta_budgeted(
                    checker.ctx.root,
                    &file,
                    stored,
                    &mut checker.remaining_bytes,
                );
                map_verdict(verdict, &checker.ctx.root.join(&file), stored)
            }
        };
        results.insert(file, res);
    }
    Ok(results)
}

fn update_report_reason(report: &mut FreshnessReport, reason: UnknownReason) {
    if report
        .unknown_reason
        .is_none_or(|cur| reason_rank(reason) > reason_rank(cur))
    {
        report.unknown_reason = Some(reason);
    }
}

fn aggregate_freshness_report(
    ctx: &QueryCtx<'_>,
    scope: &ResolvedScope,
    checker: &Checker<'_>,
    results: &HashMap<String, CheckResult>,
    walk_stats: Option<Result<crate::walk::WalkStats>>,
) -> Result<FreshnessReport> {
    let mut report = FreshnessReport::default();
    if let Some(stats_res) = walk_stats {
        let pre = checker.preloaded.as_ref();
        if let Some(reason) = new_file_walk(ctx, scope, pre, results, stats_res, &mut report)? {
            update_report_reason(&mut report, reason);
        }
    }
    for result in results.values() {
        match result.state {
            Freshness::Fresh => report.checked_files += 1,
            Freshness::Stale => {
                report.checked_files += 1;
                report.changed_files += 1;
            }
            Freshness::Unknown => {
                report.unknown_count += 1;
                if let Some(r) = result.reason {
                    update_report_reason(&mut report, r);
                }
            }
        }
    }
    report.state = if report.unknown_count > 0 {
        Freshness::Unknown
    } else if report.changed_files > 0 {
        Freshness::Stale
    } else {
        Freshness::Fresh
    };
    Ok(report)
}

fn demote_stale_candidates(
    candidates: &mut [ReuseCandidate],
    results: &HashMap<String, CheckResult>,
) {
    for candidate in candidates.iter_mut() {
        // The CANONICAL file is the evidence: it is the implementation the
        // agent is told to reuse, so its staleness or unknown state must
        // demote the candidate. The target file is what the agent is editing
        // right now — a post-edit review always finds it newer than the
        // index, and demoting on it would sink every honest review result.
        // Target-side changes still surface through the report header.
        let Some(result) = results.get(&candidate.canonical_file) else {
            continue;
        };
        if result.reason == Some(UnknownReason::UnsafePath) {
            push_reason(candidate, ReasonCode::UnsafePath);
        }
        match result.state {
            Freshness::Unknown => push_reason(candidate, ReasonCode::FreshnessUnknown),
            Freshness::Stale => push_reason(candidate, ReasonCode::StaleIndex),
            Freshness::Fresh => {}
        }
        if result.state != Freshness::Fresh {
            // Stale or unknown canonical evidence never carries Medium/High
            // authority.
            candidate.confidence = ReuseConfidence::Low;
        }
    }
}

/// Check the pool (or the empty scope, including a new-file walk), then apply
/// pair aggregates and reasons to each candidate.
pub(super) fn evaluate(
    ctx: &QueryCtx<'_>,
    scope: &ResolvedScope,
    candidates: &mut [ReuseCandidate],
) -> Result<FreshnessReport> {
    let (files, preloaded) = preload_scope_files(ctx, scope, candidates)?;
    let walk_stats = if candidates.is_empty()
        && matches!(scope.kind, status::ScopeKind::Repo | status::ScopeKind::Dir)
    {
        Some(crate::walk::walk(ctx.root, &crate::walk::source_exts()))
    } else {
        None
    };
    let walked_map: HashMap<String, &crate::walk::WalkedFile> = match &walk_stats {
        Some(Ok(stats)) => stats.files.iter().map(|f| (f.rel.clone(), f)).collect(),
        _ => HashMap::new(),
    };
    let mut checker = Checker::new(ctx, Some(preloaded))?;
    let results = check_files_against_walk(&mut checker, files, &walked_map)?;
    let report = aggregate_freshness_report(ctx, scope, &checker, &results, walk_stats)?;
    demote_stale_candidates(candidates, &results);
    Ok(report)
}

fn push_reason(candidate: &mut ReuseCandidate, reason: ReasonCode) {
    if !candidate.reasons.contains(&reason) {
        candidate.reasons.push(reason);
        candidate.reasons.sort_by_key(|r| r.as_str());
    }
}

fn candidate_files(candidates: &[ReuseCandidate]) -> Vec<String> {
    let mut files = HashSet::new();
    for candidate in candidates {
        files.insert(candidate.file.clone());
        files.insert(candidate.canonical_file.clone());
    }
    let mut out: Vec<String> = files.into_iter().collect();
    out.sort();
    out
}

/// A source file on disk but absent from the index is `unknown/new-file`.
/// The walk is scope-limited and only runs for an empty candidate pool.
fn new_file_walk(
    ctx: &QueryCtx<'_>,
    scope: &ResolvedScope,
    preloaded: Option<&HashMap<String, (i64, i64, i64)>>,
    results: &HashMap<String, CheckResult>,
    walk_res: Result<crate::walk::WalkStats>,
    report: &mut FreshnessReport,
) -> Result<Option<UnknownReason>> {
    let owned_indexed: Option<HashSet<String>> = if scope.is_repo() && preloaded.is_some() {
        None
    } else {
        let mut stmt = ctx.conn.prepare("SELECT path FROM files")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Some(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
    };
    let stats = match walk_res {
        Ok(stats) => stats,
        Err(_) => return Ok(Some(UnknownReason::WalkError)),
    };
    let mut unknown_files = HashSet::new();
    for file in stats.files {
        let rel = file.rel;
        let is_indexed = match (&owned_indexed, preloaded) {
            (Some(set), _) => set.contains(&rel),
            (None, Some(map)) => map.contains_key(&rel),
            (None, None) => false,
        };
        if !in_scope(&rel, scope)
            || is_indexed
            || rel.starts_with(".git/")
            || rel.starts_with(".engram/")
            || rel.starts_with(".tmp/")
            || rel.starts_with("target/")
            || results.contains_key(&rel)
        {
            continue;
        }
        unknown_files.insert(rel);
    }
    if unknown_files.is_empty() {
        return Ok(None);
    }
    report.unknown_count += unknown_files.len();
    Ok(Some(UnknownReason::NewFile))
}

fn in_scope(path: &str, scope: &ResolvedScope) -> bool {
    scope.is_repo() || super::target::path_matches(path, &scope.paths)
}

#[cfg(test)]
mod tests;
