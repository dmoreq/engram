//! Anti-reinvention candidate collection for the dashboard reuse panel.
//! Scans every known repo index with the D1-D4 detectors and renders
//! candidates with snippets and prewrite-search telemetry.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::Value;

use crate::dashboard::data::types::{
    PrewriteSearchRow, ResolvedTwins, ReuseCandidateRow, ReuseData, ReuseSummary, SymbolLoc,
};
use crate::error::Result;
use crate::query::reuse::{DetectorId, ReuseCandidate};

use super::discover_repos;

mod usage;
use super::read_snippet;
use usage::{aggregate_candidate_usage, decorate_usage};

impl SymbolLoc {
    fn estimated(file: String, line: i64) -> Self {
        Self {
            file,
            line_start: line,
            line_end: line + 10,
            loc: 10,
        }
    }
}

/// Resolve one qualname's location from the index (exact match, then suffix
/// match), falling back to `estimate` when the symbols table has no row.
fn symbol_loc(conn: &Connection, qualname: &str, estimate: SymbolLoc) -> SymbolLoc {
    let Ok(mut stmt) = conn.prepare(
        "SELECT file_path, line_start, line_end FROM symbols
         WHERE qualname = ?1 OR qualname LIKE ?2 ESCAPE '\\'
         ORDER BY (qualname = ?1) DESC, line_start ASC, file_path ASC LIMIT 1",
    ) else {
        return estimate;
    };
    match stmt.query_row(
        rusqlite::params![qualname, format!("%{}", crate::db::like_escape(qualname))],
        |r| {
            let fp: String = r.get(0)?;
            let ls: i64 = r.get(1)?;
            let le: i64 = r.get(2)?;
            Ok((fp, ls, le))
        },
    ) {
        Ok((file, line_start, line_end)) => SymbolLoc {
            loc: (line_end - line_start + 1).max(1),
            file,
            line_start,
            line_end,
        },
        Err(_) => estimate,
    }
}

struct ScanCache {
    key: u64,
    computed_at: std::time::Instant,
    candidates: Vec<ReuseCandidateRow>,
    total_candidates: usize,
    repo_pools: std::collections::BTreeMap<String, usize>,
}

fn scan_key(repos: &HashMap<String, PathBuf>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut items: Vec<(String, u64, u64)> = repos
        .values()
        .map(|root| {
            let db = root.join(".engram").join("index.db");
            let meta = std::fs::metadata(&db);
            let mtime = meta
                .as_ref()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            let len = meta.map(|m| m.len()).unwrap_or(0);
            (db.to_string_lossy().into_owned(), mtime, len)
        })
        .collect();
    items.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    items.hash(&mut hasher);
    hasher.finish()
}

fn cache_enabled() -> bool {
    std::env::var("ENGRAM_DASHBOARD_NO_CACHE").as_deref() != Ok("1")
}

type ScanOutcome = (
    Vec<ReuseCandidateRow>,
    usize,
    std::collections::BTreeMap<String, usize>,
);

fn cached_scan(
    repos: &HashMap<String, PathBuf>,
    labels: &HashMap<String, String>,
) -> (ScanOutcome, bool, u64) {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<Option<ScanCache>>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    let key = scan_key(repos);
    if cache_enabled() {
        if let Ok(guard) = cell.lock() {
            if let Some(cached) = guard.as_ref().filter(|c| c.key == key) {
                let outcome: ScanOutcome = (
                    cached.candidates.clone(),
                    cached.total_candidates,
                    cached.repo_pools.clone(),
                );
                return (
                    outcome,
                    true,
                    cached.computed_at.elapsed().as_millis() as u64,
                );
            }
        }
    }
    let mut candidates = Vec::new();
    let mut total = 0usize;
    let mut pools = std::collections::BTreeMap::new();
    let mut paths: Vec<&String> = repos.keys().collect();
    paths.sort();
    for path in paths {
        let r_root = &repos[path];
        let r_name = labels
            .get(path)
            .map(String::as_str)
            .unwrap_or(path.as_str());
        total += collect_repo_candidates(r_name, r_root, &mut candidates, &mut pools);
    }
    if cache_enabled() {
        if let Ok(mut guard) = cell.lock() {
            *guard = Some(ScanCache {
                key,
                computed_at: std::time::Instant::now(),
                candidates: candidates.clone(),
                total_candidates: total,
                repo_pools: pools.clone(),
            });
        }
    }
    ((candidates, total, pools), false, 0)
}

/// Collect reuse candidates, summary metrics, and pre-write search telemetry.
pub fn collect_reuse_candidates(root: Option<&Path>, entries: &[Value]) -> Result<ReuseData> {
    let mut repos: HashMap<String, PathBuf> = HashMap::new();
    discover_repos(root, entries, "index.db", &mut repos);
    let mut paths: Vec<String> = repos.keys().cloned().collect();
    paths.sort();
    let mut taken = std::collections::HashSet::new();
    let labels: HashMap<String, String> = paths
        .iter()
        .map(|p| (p.clone(), super::display_name_for(Path::new(p), &mut taken)))
        .collect();
    let (errors, blocked) = super::retain_untracked(&mut repos, &labels);

    let usage = aggregate_candidate_usage(entries);
    let ((mut candidates, total_corpus_candidates, repo_pools), cache_hit, cache_age_ms) =
        cached_scan(&repos, &labels);
    decorate_usage(&mut candidates, &usage);

    let resolved = usage::resolved_vs_current(&candidates, &usage, &repo_pools);
    let prewrite_searches = collect_prewrite_searches(entries);
    let prewrite_count = entries
        .iter()
        .filter(|e| {
            matches!(
                e.get("tool").and_then(Value::as_str),
                Some("search") | Some("reuse")
            )
        })
        .count();

    let mut summary = summarize_reuse_metrics(&candidates, total_corpus_candidates, prewrite_count);
    summary.judge = usage::aggregate_judge_usage(entries);
    summary.cache_hit = cache_hit;
    summary.cache_age_ms = cache_age_ms;
    summary.repo_candidate_pools = repo_pools;
    summary.resolved_twins = ResolvedTwins {
        resolved: resolved.resolved,
        surfaced: resolved.surface_distinct,
    };
    summary.degraded = blocked > 0;
    summary.errors = errors;

    Ok(ReuseData {
        candidates,
        summary,
        prewrite_searches,
    })
}

pub(super) const SAMPLE_CAP: usize = 25;

fn collect_repo_candidates(
    r_name: &str,
    r_root: &Path,
    out: &mut Vec<ReuseCandidateRow>,
    pools: &mut std::collections::BTreeMap<String, usize>,
) -> usize {
    if crate::db::reject_tracked_eg_dir(r_root).is_err() {
        return 0;
    }
    let Ok(conn) = crate::db::try_open_index(r_root) else {
        return 0;
    };
    let (candidates, total, _) =
        match crate::query::reuse::analyze_corpus(&conn, None, None, SAMPLE_CAP) {
            Ok(res) => res,
            Err(_) => return 0,
        };
    for c in candidates {
        out.push(format_candidate(r_name, r_root, &conn, &c));
    }
    pools.insert(r_root.to_string_lossy().into_owned(), total);
    total
}

fn format_shared_evidence(c: &ReuseCandidate) -> String {
    let evidence_kind = match c.detector {
        DetectorId::D1 => "shared callees",
        DetectorId::D2 => "shared tokens",
        DetectorId::D3 => "client bypass",
        DetectorId::D4 => "details",
        DetectorId::D5 => "class methods",
        DetectorId::D1L => "unresolved callees",
        DetectorId::DT => "shared test tokens",
    };
    if c.detector == DetectorId::D3 {
        return c
            .raw_client
            .as_deref()
            .map(|raw| format!("client bypass: [{raw}]"))
            .unwrap_or_default();
    }
    if c.shared_items.is_empty() {
        String::new()
    } else {
        format!("{}: [{}]", evidence_kind, c.shared_items.join(", "))
    }
}

fn resolve_candidate_snippets(
    r_root: &Path,
    conn: &Connection,
    c: &ReuseCandidate,
) -> (SymbolLoc, SymbolLoc, String, String) {
    let cand_loc = symbol_loc(
        conn,
        &c.symbol,
        SymbolLoc::estimated(c.file.clone(), c.line),
    );
    let can_loc = symbol_loc(
        conn,
        &c.canonical,
        SymbolLoc::estimated(c.canonical_file.clone(), c.canonical_line),
    );
    let cand_snippet = crate::walk::contained_path(r_root, &cand_loc.file)
        .map(|p| read_snippet(&p, cand_loc.line_start, cand_loc.line_end, 30))
        .unwrap_or_default();
    let can_snippet = crate::walk::contained_path(r_root, &can_loc.file)
        .map(|p| read_snippet(&p, can_loc.line_start, can_loc.line_end, 30))
        .unwrap_or_default();
    (cand_loc, can_loc, cand_snippet, can_snippet)
}

fn format_candidate(
    r_name: &str,
    r_root: &Path,
    conn: &Connection,
    c: &ReuseCandidate,
) -> ReuseCandidateRow {
    let shared_evidence = format_shared_evidence(c);
    let (cand_loc, can_loc, candidate_snippet, canonical_snippet) =
        resolve_candidate_snippets(r_root, conn, c);
    let ctx = crate::query::QueryCtx { conn, root: r_root };
    let stale = crate::query::file_changed(&ctx, &c.file)
        || crate::query::file_changed(&ctx, &c.canonical_file);
    let confidence = if stale {
        crate::query::reuse::ReuseConfidence::Low
    } else {
        c.confidence
    };
    let mut reasons: Vec<String> = c.reasons.iter().map(|r| r.as_str().to_string()).collect();
    if stale {
        reasons.push("stale-index".to_string());
    }

    let loc_saving = cand_loc.loc;
    let symbol = crate::query::reuse::sanitize(&c.symbol);
    let canonical = crate::query::reuse::sanitize(&c.canonical);
    let prevention_narrative = format!(
        "Consolidating '{}' into authoritative '{}' ([callers={}]) deletes ~{} duplicate lines and eliminates drift between twin implementations.",
        symbol, canonical, c.canonical_callers, loc_saving
    );

    ReuseCandidateRow {
        id: format!("{r_name}:{symbol}->{canonical}"),
        repo: r_name.to_string(),
        repo_path: r_root.to_string_lossy().into_owned(),
        detector: c.detector.as_str().to_string(),
        symbol,
        canonical,
        canonical_callers: c.canonical_callers,
        overlap_pct: c.overlap_pct,
        confidence: confidence.as_str().to_string(),
        reasons,
        shared_evidence,
        candidate_info: cand_loc,
        canonical_info: can_loc,
        candidate_snippet,
        canonical_snippet,
        loc_saving,
        prevention_narrative,
        reuse_count: 0,
        last_reused_ts: None,
    }
}

fn collect_prewrite_searches(entries: &[Value]) -> Vec<PrewriteSearchRow> {
    let mut out = Vec::new();
    for e in entries.iter().rev() {
        let tool = e.get("tool").and_then(Value::as_str).unwrap_or("");
        if tool != "search" && tool != "reuse" {
            continue;
        }
        let args = e.get("args").cloned().unwrap_or(Value::Null);
        let terms = args
            .get("terms")
            .or_else(|| args.get("paths"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let shown = e
            .get("shown")
            .or_else(|| e.get("result_count"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let latency_ms = e
            .get("latency_us")
            .and_then(Value::as_f64)
            .filter(|&u| u >= 0.0)
            .map(|u| u / 1000.0);
        out.push(PrewriteSearchRow {
            ts: e.get("ts").and_then(Value::as_f64),
            repo: e.get("repo").and_then(Value::as_str).map(str::to_string),
            repo_name: e
                .get("repo_name")
                .and_then(Value::as_str)
                .unwrap_or("-")
                .to_string(),
            tool: tool.to_string(),
            terms,
            shown,
            latency_ms,
        });
        if out.len() >= 40 {
            break;
        }
    }
    out
}

fn summarize_reuse_metrics(
    candidates: &[ReuseCandidateRow],
    total_corpus_candidates: usize,
    prewrite_count: usize,
) -> ReuseSummary {
    let sample_cands = candidates.len();
    let total_candidates = total_corpus_candidates.max(sample_cands);
    let sample_loc: i64 = candidates.iter().map(|c| c.loc_saving).sum();
    let avg_callers = if sample_cands > 0 {
        let callers_sum: i64 = candidates.iter().map(|c| c.canonical_callers).sum();
        (callers_sum as f64 / sample_cands as f64 * 10.0).round() / 10.0
    } else {
        0.0
    };
    let preventable_loc = if sample_cands > 0 && total_candidates > sample_cands {
        (sample_loc as f64 * (total_candidates as f64 / sample_cands as f64)).round() as i64
    } else {
        sample_loc
    };

    let mut detector_counts = std::collections::BTreeMap::<String, usize>::new();
    for candidate in candidates {
        *detector_counts
            .entry(candidate.detector.clone())
            .or_default() += 1;
    }

    ReuseSummary {
        total_candidates,
        preventable_loc,
        prewrite_count,
        avg_callers,
        detector_counts,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;
