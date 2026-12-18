//! Anti-reinvention candidate collection for the dashboard reuse panel.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use rusqlite::Connection;
use serde_json::Value;

use crate::dashboard::data::types::{
    DataError, JudgeSummary, PrewriteSearchRow, ReuseCandidateRow, ReuseData, ReuseSummary,
};
use crate::journal::UsageEntry;
use crate::query::reuse::ReuseCandidate;

use super::ingest::{collect_valid_repos, ValidRepo};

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

fn scan_key(repos: &[ValidRepo]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut items: Vec<(String, u64, u64)> = repos
        .iter()
        .map(|repo| {
            let db = repo.root.join(".engram").join("index.db");
            let mem_db = repo.root.join(".engram").join("memory.db");
            let stat_pair = |p: &std::path::Path| {
                let meta = std::fs::metadata(p);
                let mtime = meta
                    .as_ref()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                let len = meta.map(|m| m.len()).unwrap_or(0);
                (mtime, len)
            };
            let (m1, l1) = stat_pair(&db);
            let (m2, l2) = stat_pair(&mem_db);
            (db.to_string_lossy().into_owned(), m1 ^ m2, l1 ^ l2)
        })
        .collect();
    items.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    items.hash(&mut hasher);
    hasher.finish()
}

fn scan_cache() -> &'static Mutex<Option<ScanCache>> {
    static CACHE: OnceLock<Mutex<Option<ScanCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

const SAMPLE_CAP: usize = 25;

fn scan_repos(repos: &[ValidRepo]) -> ((Vec<ReuseCandidateRow>, usize), Vec<DataError>) {
    let mut all_candidates = Vec::new();
    let mut total_candidates = 0usize;
    let mut errors = Vec::new();
    for repo in repos {
        let Ok(conn) = crate::db::try_open_index(&repo.root) else {
            continue;
        };
        let ctx = crate::query::QueryCtx {
            conn: &conn,
            root: &repo.root,
        };
        let allowed = crate::query::reuse::load_allowlist(&ctx);
        let (mut candidates, _, _) = match crate::query::reuse::analyze_corpus(
            &repo.root,
            &conn,
            None,
            None,
            crate::query::MAX_LIMIT,
        ) {
            Ok(res) => res,
            Err(e) => {
                errors.push(DataError {
                    source: repo.label.clone(),
                    stage: "scan".to_string(),
                    message: e.to_string(),
                });
                continue;
            }
        };
        if !allowed.is_empty() {
            candidates.retain(|c| !crate::query::reuse::allowlist::is_allowed(&allowed, c));
        }
        total_candidates += candidates.len();
        candidates.truncate(SAMPLE_CAP);
        for c in &candidates {
            all_candidates.push(format_candidate(&repo.label, &repo.root, &conn, c));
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

fn cached_scan(repos: &[ValidRepo]) -> ((Vec<ReuseCandidateRow>, usize), bool, Vec<DataError>) {
    let key = scan_key(repos);
    if let Ok(guard) = scan_cache().lock() {
        if let Some(c) = guard.as_ref().filter(|c| c.key == key) {
            return ((c.candidates.clone(), c.total_candidates), true, Vec::new());
        }
    }
    let ((candidates, total_candidates), errors) = scan_repos(repos);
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

pub(super) fn collect_reuse_candidates(root: Option<&Path>, entries: &[UsageEntry]) -> ReuseData {
    let (repos, mut errors) = collect_valid_repos(root, entries, "index.db", false);
    let ((mut all_candidates, total_candidates), cache_hit, mut scan_errors) = cached_scan(&repos);
    errors.append(&mut scan_errors);

    let (usage, judge, prewrite_searches, prewrite_count) = collect_journal_signals(entries);
    for candidate in &mut all_candidates {
        let key = format!(
            "{}|{}->{}",
            candidate.repo_path, candidate.symbol, candidate.canonical
        );
        candidate.reuse_count = usage.get(&key).copied().unwrap_or(0);
    }

    let mut preventable_loc = 0i64;
    let mut total_callers = 0i64;
    let mut detector_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut confidence_counts: BTreeMap<String, usize> = BTreeMap::new();
    for c in &all_candidates {
        preventable_loc += c.loc_saving;
        total_callers += c.canonical_callers;
        *detector_counts.entry(c.detector.clone()).or_insert(0) += 1;
        *confidence_counts.entry(c.confidence.clone()).or_insert(0) += 1;
    }
    let avg_callers = if all_candidates.is_empty() {
        0.0
    } else {
        total_callers as f64 / all_candidates.len() as f64
    };

    ReuseData {
        candidates: all_candidates,
        summary: ReuseSummary {
            total_candidates,
            preventable_loc,
            prewrite_count,
            judge,
            avg_callers,
            detector_counts,
            confidence_counts,
            cache_hit,
            errors,
        },
        prewrite_searches,
    }
}

fn collect_journal_signals(
    entries: &[UsageEntry],
) -> (
    HashMap<String, usize>,
    JudgeSummary,
    Vec<PrewriteSearchRow>,
    usize,
) {
    let mut usage: HashMap<String, usize> = HashMap::new();
    let mut judge = JudgeSummary::default();
    let mut prewrite_searches = Vec::new();
    let mut prewrite_count = 0usize;

    for e in entries.iter().rev() {
        let tool = e.tool.as_str();
        if tool == "reuse" {
            if let Some(repo_raw) = e.repo.as_deref() {
                let (repo, _) = crate::repo::canonical_repo_bucket(repo_raw, e.worktree);
                if let Some(list) = e
                    .args
                    .as_ref()
                    .and_then(|a| a.get("candidates"))
                    .and_then(Value::as_str)
                {
                    for pair in list.split('\n').filter(|p| !p.is_empty()) {
                        *usage.entry(format!("{repo}|{pair}")).or_insert(0) += 1;
                    }
                }
            }
            if let Some(j) = e.judge.filter(|j| j.reviewed + j.rejected + j.failed > 0) {
                judge.runs += 1;
                judge.reviewed += j.reviewed;
                judge.rejected += j.rejected;
                judge.rejected_loc += j.rejected_loc;
            }
        }
        if tool == "search" || tool == "reuse" {
            prewrite_count += 1;
            if prewrite_searches.len() < 15 {
                let raw_terms = e
                    .args
                    .as_ref()
                    .and_then(|a| {
                        a.get("terms")
                            .or_else(|| a.get("paths"))
                            .or_else(|| a.get("target"))
                    })
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let terms = if raw_terms.is_empty() && tool == "reuse" {
                    let all_flag = e
                        .args
                        .as_ref()
                        .and_then(|a| a.get("all"))
                        .and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s == "true")))
                        .unwrap_or(false);
                    if all_flag { "[all]" } else { "[diff]" }.to_string()
                } else {
                    raw_terms.to_string()
                };
                prewrite_searches.push(PrewriteSearchRow {
                    repo: e.repo.clone(),
                    repo_name: e
                        .repo_name
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("unknown")
                        .to_string(),
                    tool: e.tool.clone(),
                    terms,
                    shown: e.shown.unwrap_or(e.result_count).max(0) as usize,
                    latency_ms: e.latency_us.map(|u| u / 1000.0),
                });
            }
        }
    }
    (usage, judge, prewrite_searches, prewrite_count)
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
