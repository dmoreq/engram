//! Bounded read-only git lineage enrichment for `mem_triage`.
//! Self-contained subprocess runner preserving `PATH`, stripping `GIT_*`,
//! disabling global/system git configs and hooks, and sanitizing all output.

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path};
use std::time::{Duration, Instant};

use super::{CommitContext, GitStats, TriageItem, TriageReason};
use crate::query::sanitize;

mod runner;
use runner::{run_git_bounded, GitRunOutcome};

#[derive(Debug, Clone, Copy)]
pub struct GitBudget {
    pub max_refs: usize,
    pub per_cmd_timeout_ms: u64,
    pub total_budget_ms: u64,
    pub max_stdout_bytes: usize,
    pub max_siblings: usize,
}

impl Default for GitBudget {
    fn default() -> Self {
        Self {
            max_refs: 10,
            per_cmd_timeout_ms: 250,
            total_budget_ms: 1500,
            max_stdout_bytes: 65_536,
            max_siblings: 5,
        }
    }
}

fn is_safe_git_path(p: &str) -> bool {
    !p.is_empty()
        && !p.contains('\0')
        && !p.contains('\\')
        && !p.starts_with('-')
        && !p.starts_with(":(")
        && !Path::new(p)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
}

fn sanitize_subject(raw: &[u8]) -> String {
    let s = sanitize(&String::from_utf8_lossy(raw));
    let trimmed = s.trim();
    if trimmed.chars().count() > 200 {
        let mut out: String = trimmed.chars().take(197).collect();
        out.push_str("...");
        out
    } else {
        trimmed.to_string()
    }
}

fn sanitize_path(raw: &[u8]) -> String {
    sanitize(&String::from_utf8_lossy(raw)).trim().to_string()
}

fn working_tree_renames(
    root: &Path,
    budget: GitBudget,
    stats: &mut GitStats,
) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let out = run_git_bounded(
        root,
        &[
            "--no-pager",
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=no",
        ],
        budget.per_cmd_timeout_ms,
        budget.max_stdout_bytes,
    );
    let bytes = match out {
        GitRunOutcome::Ok(b) => b,
        GitRunOutcome::TimedOut => {
            stats.timeouts += 1;
            stats.degraded = true;
            return map;
        }
        GitRunOutcome::Failed => {
            stats.failed += 1;
            return map;
        }
    };
    let parts: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    let mut i = 0;
    while i < parts.len() {
        let rec = parts[i];
        if rec.len() >= 4 && (rec[0] == b'R' || rec[1] == b'R' || rec[0] == b'C' || rec[1] == b'C')
        {
            let is_rename = rec[0] == b'R' || rec[1] == b'R';
            let new_p = sanitize_path(&rec[3..]);
            if i + 1 < parts.len() {
                let old_p = sanitize_path(parts[i + 1]);
                if is_rename
                    && is_safe_git_path(&old_p)
                    && is_safe_git_path(&new_p)
                    && root.join(&new_p).exists()
                {
                    map.insert(old_p, new_p);
                }
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    map
}

#[derive(Clone)]
enum PathLineage {
    Renamed {
        sha: String,
        subject: String,
        target: String,
    },
    Split {
        sha: String,
        subject: String,
        siblings: Vec<String>,
    },
    DeletedNoSiblings,
}

fn probe_deleted_or_renamed(
    root: &Path,
    path: &str,
    budget: GitBudget,
    stats: &mut GitStats,
) -> Option<PathLineage> {
    stats.attempted += 1;
    let out = run_git_bounded(
        root,
        &[
            "--no-pager",
            "-c",
            "core.fsmonitor=false",
            "--literal-pathspecs",
            "log",
            "--no-ext-diff",
            "--no-textconv",
            "--no-show-signature",
            "-n",
            "1",
            "--no-renames",
            "--diff-filter=D",
            "-z",
            "--format=%H%x00%s",
            "--",
            path,
        ],
        budget.per_cmd_timeout_ms,
        budget.max_stdout_bytes,
    );
    let bytes = match out {
        GitRunOutcome::Ok(b) => b,
        GitRunOutcome::TimedOut => {
            stats.timeouts += 1;
            stats.degraded = true;
            return None;
        }
        GitRunOutcome::Failed => {
            stats.failed += 1;
            return None;
        }
    };
    let parts: Vec<&[u8]> = bytes.split(|&b| b == 0).filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let sha_full = String::from_utf8_lossy(parts[0]).trim().to_string();
    let sha: String = sha_full.chars().take(7).collect();
    let subject = sanitize_subject(parts[1]);
    let info = CommitInfo {
        full: &sha_full,
        short: &sha,
        subject: &subject,
    };
    probe_commit_changes(root, info, path, budget, stats)
}

struct CommitInfo<'a> {
    full: &'a str,
    short: &'a str,
    subject: &'a str,
}

fn run_git_show_changes(
    root: &Path,
    sha_full: &str,
    budget: GitBudget,
    stats: &mut GitStats,
) -> Option<Vec<u8>> {
    let out = run_git_bounded(
        root,
        &[
            "--no-pager",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "diff.renameLimit=100",
            "show",
            "--no-ext-diff",
            "--no-textconv",
            "--no-show-signature",
            "-M",
            "--name-status",
            "-z",
            "--diff-filter=AR",
            "--format=",
            sha_full,
        ],
        budget.per_cmd_timeout_ms,
        budget.max_stdout_bytes,
    );
    match out {
        GitRunOutcome::Ok(b) => Some(b),
        GitRunOutcome::TimedOut => {
            stats.timeouts += 1;
            stats.degraded = true;
            None
        }
        GitRunOutcome::Failed => {
            stats.failed += 1;
            None
        }
    }
}

fn is_sibling_in_dir(root: &Path, path: &str, parent_dir: &str) -> bool {
    is_safe_git_path(path)
        && root.join(path).exists()
        && Path::new(path)
            .parent()
            .is_some_and(|d| d.to_string_lossy() == parent_dir)
}

fn parse_commit_changes(
    root: &Path,
    info: CommitInfo<'_>,
    deleted_path: &str,
    bytes: &[u8],
    budget: GitBudget,
) -> PathLineage {
    let parent_dir = Path::new(deleted_path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parts: Vec<&[u8]> = bytes.split(|&b| b == 0).filter(|p| !p.is_empty()).collect();
    let mut same_dir: Vec<String> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let st = String::from_utf8_lossy(parts[i]);
        if st.starts_with('R') && i + 2 < parts.len() {
            let old_p = sanitize_path(parts[i + 1]);
            let new_p = sanitize_path(parts[i + 2]);
            if old_p == deleted_path && is_safe_git_path(&new_p) && root.join(&new_p).exists() {
                return PathLineage::Renamed {
                    sha: info.short.to_string(),
                    subject: info.subject.to_string(),
                    target: new_p,
                };
            }
            if is_sibling_in_dir(root, &new_p, &parent_dir) {
                same_dir.push(new_p);
            }
            i += 3;
            continue;
        }
        if st == "A" && i + 1 < parts.len() {
            let p = sanitize_path(parts[i + 1]);
            if is_sibling_in_dir(root, &p, &parent_dir) {
                same_dir.push(p);
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    same_dir.sort();
    same_dir.dedup();
    same_dir.truncate(budget.max_siblings);
    if same_dir.is_empty() {
        PathLineage::DeletedNoSiblings
    } else {
        PathLineage::Split {
            sha: info.short.to_string(),
            subject: info.subject.to_string(),
            siblings: same_dir,
        }
    }
}

fn probe_commit_changes(
    root: &Path,
    info: CommitInfo<'_>,
    deleted_path: &str,
    budget: GitBudget,
    stats: &mut GitStats,
) -> Option<PathLineage> {
    let bytes = run_git_show_changes(root, info.full, budget, stats)?;
    Some(parse_commit_changes(
        root,
        info,
        deleted_path,
        &bytes,
        budget,
    ))
}

fn collect_unique_missing_paths(items: &[TriageItem]) -> Vec<String> {
    let mut unique_paths = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in items {
        for br in &item.broken_refs {
            if !matches!(
                br.failure_kind,
                "missing_code_path" | "missing_doc_or_report"
            ) {
                continue;
            }
            let clean = crate::db::split_line_suffix(&br.token).to_string();
            if is_safe_git_path(&clean) && seen.insert(clean.clone()) {
                unique_paths.push(clean);
            }
        }
    }
    unique_paths
}

fn probe_lineage_cache(
    repo: &Path,
    paths: Vec<String>,
    wt_renames: &HashMap<String, String>,
    budget: GitBudget,
    start: Instant,
    stats: &mut GitStats,
) -> BTreeMap<String, Option<PathLineage>> {
    let mut cache = BTreeMap::new();
    for p in paths {
        if wt_renames.contains_key(&p) {
            continue;
        }
        if cache.len() >= budget.max_refs
            || start.elapsed() >= Duration::from_millis(budget.total_budget_ms)
        {
            stats.capped += 1;
            continue;
        }
        let lin = probe_deleted_or_renamed(repo, &p, budget, stats);
        cache.insert(p, lin);
    }
    cache
}

fn lineage_candidate(lin: &PathLineage) -> Option<(u8, TriageReason, CommitContext)> {
    match lin {
        PathLineage::Renamed {
            sha,
            subject,
            target,
        } => Some((
            2,
            TriageReason::Renamed1To1,
            CommitContext {
                sha: sha.clone(),
                subject: subject.clone(),
                sibling_files: vec![target.clone()],
            },
        )),
        PathLineage::Split {
            sha,
            subject,
            siblings,
        } => Some((
            1,
            TriageReason::FileSplitSameCommit,
            CommitContext {
                sha: sha.clone(),
                subject: subject.clone(),
                sibling_files: siblings.clone(),
            },
        )),
        PathLineage::DeletedNoSiblings => None,
    }
}

fn update_best(
    best: &mut Option<(u8, TriageReason, CommitContext)>,
    cand: (u8, TriageReason, CommitContext),
) {
    if best.as_ref().is_none_or(|b| cand.0 > b.0) {
        *best = Some(cand);
    }
}

fn best_git_match(
    item: &TriageItem,
    wt_renames: &HashMap<String, String>,
    cache: &BTreeMap<String, Option<PathLineage>>,
) -> Option<(u8, TriageReason, CommitContext)> {
    let mut best: Option<(u8, TriageReason, CommitContext)> = None;
    for br in &item.broken_refs {
        let clean = crate::db::split_line_suffix(&br.token);
        if let Some(target) = wt_renames.get(clean) {
            let ctx = CommitContext {
                sha: "working-tree".into(),
                subject: "uncommitted rename".into(),
                sibling_files: vec![target.clone()],
            };
            return Some((3, TriageReason::UncommittedMove, ctx));
        }
        let Some(Some(lin)) = cache.get(clean) else {
            continue;
        };
        if let Some(cand) = lineage_candidate(lin) {
            update_best(&mut best, cand);
        }
    }
    best
}

pub fn enrich_with_git(
    root: Option<&Path>,
    items: &mut [TriageItem],
    no_git: bool,
    budget: GitBudget,
) -> GitStats {
    let mut stats = GitStats::default();
    let env_disabled = std::env::var("ENGRAM_TRIAGE_GIT").is_ok_and(|v| v == "0");
    let Some(repo) = root else {
        stats.disabled = true;
        return stats;
    };
    if no_git || env_disabled || !repo.join(".git").exists() {
        stats.disabled = true;
        return stats;
    }
    let start = Instant::now();
    let wt_renames = working_tree_renames(repo, budget, &mut stats);
    let unique_paths = collect_unique_missing_paths(items);
    let cache = probe_lineage_cache(repo, unique_paths, &wt_renames, budget, start, &mut stats);

    for item in items.iter_mut() {
        if let Some((_, reason, ctx)) = best_git_match(item, &wt_renames, &cache) {
            item.triage_reason = reason;
            item.triage_label = reason.label();
            item.suggested_action = reason.action();
            item.commit_context = Some(ctx);
        }
    }

    stats.duration_ms = start.elapsed().as_millis() as u64;
    stats
}

#[cfg(test)]
mod tests;
