//! Anti-reinvention candidate collection for the dashboard reuse panel.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::Value;

use crate::dashboard::data::types::{
    PrewriteSearchRow, ReuseCandidateRow, ReuseData, ReuseSummary,
};
use crate::error::Result;
use crate::query::reuse::ReuseCandidate;

use super::discover_repos;

mod usage;
use usage::{aggregate_candidate_usage, aggregate_judge_usage, decorate_usage};

fn symbol_loc_lines(conn: &Connection, qualname: &str) -> i64 {
    let Ok(mut stmt) = conn.prepare(
        "SELECT line_start, line_end FROM symbols
         WHERE qualname = ?1 OR qualname LIKE ?2 ESCAPE '\\'
         ORDER BY (qualname = ?1) DESC, line_start ASC, file_path ASC LIMIT 1",
    ) else {
        return 10;
    };
    stmt.query_row(
        rusqlite::params![qualname, format!("%{}", crate::db::like_escape(qualname))],
        |r| Ok((r.get::<_, i64>(1)? - r.get::<_, i64>(0)? + 1).max(1)),
    )
    .unwrap_or(10)
}

struct ScanCache {
    key: u64,
    candidates: Vec<ReuseCandidateRow>,
    total_candidates: usize,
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

fn scan_cache() -> &'static std::sync::Mutex<Option<ScanCache>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<ScanCache>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

const SAMPLE_CAP: usize = 25;

fn scan_repos(
    repos: &HashMap<String, PathBuf>,
    labels: &HashMap<String, String>,
) -> (
    (Vec<ReuseCandidateRow>, usize),
    Vec<crate::dashboard::data::types::DataError>,
) {
    let mut sorted: Vec<(&String, &PathBuf)> = repos.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));

    let mut all_candidates = Vec::new();
    let mut total_candidates = 0usize;
    let mut errors = Vec::new();
    for (r_path, r_root) in sorted {
        let r_name = labels
            .get(r_path)
            .map(String::as_str)
            .unwrap_or_else(|| r_path.as_str());
        let Ok(conn) = crate::db::try_open_index(r_root) else {
            continue;
        };
        let (candidates, total, _) =
            match crate::query::reuse::analyze_corpus(&conn, None, None, SAMPLE_CAP) {
                Ok(res) => res,
                Err(e) => {
                    errors.push(crate::dashboard::data::types::DataError {
                        source: r_name.to_string(),
                        stage: "scan".to_string(),
                        message: e.to_string(),
                    });
                    continue;
                }
            };
        total_candidates += total;
        for c in &candidates {
            all_candidates.push(format_candidate(r_name, r_root, &conn, c));
        }
    }
    all_candidates.sort_by(|a, b| {
        b.loc_saving
            .cmp(&a.loc_saving)
            .then_with(|| b.overlap_pct.cmp(&a.overlap_pct))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    all_candidates.truncate(SAMPLE_CAP);
    ((all_candidates, total_candidates), errors)
}

fn cached_scan(
    repos: &HashMap<String, PathBuf>,
    labels: &HashMap<String, String>,
) -> (
    (Vec<ReuseCandidateRow>, usize),
    bool,
    Vec<crate::dashboard::data::types::DataError>,
) {
    let key = scan_key(repos);
    if let Ok(guard) = scan_cache().lock() {
        if let Some(c) = guard.as_ref() {
            if c.key == key {
                return ((c.candidates.clone(), c.total_candidates), true, Vec::new());
            }
        }
    }
    let ((candidates, total_candidates), errors) = scan_repos(repos, labels);
    if errors.is_empty() && scan_key(repos) == key {
        if let Ok(mut guard) = scan_cache().lock() {
            *guard = Some(ScanCache {
                key,
                candidates: candidates.clone(),
                total_candidates,
            });
        }
    }
    ((candidates, total_candidates), false, errors)
}

pub fn collect_reuse_candidates(root: Option<&Path>, entries: &[Value]) -> Result<ReuseData> {
    let mut repos: HashMap<String, PathBuf> = HashMap::new();
    discover_repos(root, entries, "index.db", &mut repos);
    let mut sorted_paths: Vec<(&String, &PathBuf)> = repos.iter().collect();
    sorted_paths.sort_by(|a, b| a.0.cmp(b.0));
    let mut taken = std::collections::HashSet::new();
    let labels: HashMap<String, String> = sorted_paths
        .iter()
        .map(|(k, p)| ((*k).clone(), super::display_name_for(p, &mut taken)))
        .collect();
    let (sec_errors, _) = super::retain_untracked(&mut repos, &labels);

    let ((mut all_candidates, total_candidates), cache_hit, mut scan_errors) =
        cached_scan(&repos, &labels);
    let mut errors = sec_errors;
    errors.append(&mut scan_errors);

    let usage = aggregate_candidate_usage(entries);
    decorate_usage(&mut all_candidates, &usage);

    let (prewrite_searches, prewrite_count) = collect_prewrite_searches(entries);
    let judge = aggregate_judge_usage(entries);
    let mut summary = summarize_reuse_metrics(&all_candidates, total_candidates, prewrite_count);
    summary.judge = judge;
    summary.cache_hit = cache_hit;
    summary.degraded = !errors.is_empty();
    summary.errors = errors;

    Ok(ReuseData {
        candidates: all_candidates,
        summary,
        prewrite_searches,
    })
}

fn format_candidate(
    r_name: &str,
    r_root: &Path,
    conn: &Connection,
    c: &ReuseCandidate,
) -> ReuseCandidateRow {
    let loc_saving = symbol_loc_lines(conn, &c.symbol);
    let ctx = crate::query::QueryCtx { conn, root: r_root };
    let stale = crate::query::file_changed(&ctx, &c.file)
        || crate::query::file_changed(&ctx, &c.canonical_file);
    let confidence = if stale {
        crate::query::reuse::ReuseConfidence::Low
    } else {
        c.confidence
    };
    ReuseCandidateRow {
        repo: r_name.to_string(),
        repo_path: r_root.to_string_lossy().into_owned(),
        detector: c.detector.as_str().to_string(),
        symbol: crate::query::reuse::sanitize(&c.symbol),
        canonical: crate::query::reuse::sanitize(&c.canonical),
        canonical_callers: c.canonical_callers,
        overlap_pct: c.overlap_pct,
        confidence: confidence.as_str().to_string(),
        loc_saving,
        reuse_count: 0,
    }
}

fn summarize_reuse_metrics(
    candidates: &[ReuseCandidateRow],
    total_candidates: usize,
    prewrite_count: usize,
) -> ReuseSummary {
    let mut preventable_loc = 0i64;
    let mut total_callers = 0i64;
    let mut detector_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for c in candidates {
        preventable_loc += c.loc_saving;
        total_callers += c.canonical_callers;
        *detector_counts.entry(c.detector.clone()).or_insert(0) += 1;
    }
    let avg_callers = if candidates.is_empty() {
        0.0
    } else {
        total_callers as f64 / candidates.len() as f64
    };
    ReuseSummary {
        total_candidates,
        preventable_loc,
        prewrite_count,
        avg_callers,
        detector_counts,
        ..Default::default()
    }
}

fn collect_prewrite_searches(entries: &[Value]) -> (Vec<PrewriteSearchRow>, usize) {
    let mut out = Vec::new();
    let mut total = 0usize;
    for e in entries.iter().rev() {
        let tool = e.get("tool").and_then(Value::as_str).unwrap_or("");
        if tool != "search" && tool != "reuse" {
            continue;
        }
        total += 1;
        if out.len() >= 15 {
            continue;
        }
        let repo = e.get("repo").and_then(Value::as_str).map(str::to_string);
        let repo_name = e
            .get("repo_name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let terms = e
            .get("args")
            .and_then(|a| {
                a.get("terms")
                    .or_else(|| a.get("paths"))
                    .or_else(|| a.get("target"))
            })
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let shown = e
            .get("shown")
            .and_then(Value::as_u64)
            .or_else(|| e.get("result_count").and_then(Value::as_u64))
            .unwrap_or(0) as usize;
        let latency_ms = e
            .get("latency_us")
            .and_then(Value::as_f64)
            .map(|u| u / 1000.0);
        out.push(PrewriteSearchRow {
            repo,
            repo_name,
            tool: tool.to_string(),
            terms,
            shown,
            latency_ms,
        });
    }
    (out, total)
}

#[cfg(test)]
mod tests;
