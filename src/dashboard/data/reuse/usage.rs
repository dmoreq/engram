//! Per-candidate reuse usage and judge telemetry from the retained journal.

use std::collections::HashMap;

use serde_json::Value;

use crate::dashboard::data::types::{JudgeSummary, ReuseCandidateRow};

pub(super) fn aggregate_candidate_usage(entries: &[Value]) -> HashMap<String, usize> {
    let mut usage: HashMap<String, usize> = HashMap::new();
    for e in entries {
        if e.get("tool").and_then(Value::as_str) != Some("reuse") {
            continue;
        }
        let Some(repo_raw) = e.get("repo").and_then(Value::as_str) else {
            continue;
        };
        let worktree = e.get("worktree").and_then(Value::as_bool).unwrap_or(false);
        let (repo, _) = crate::repo::canonical_repo_bucket(repo_raw, worktree);
        let Some(list) = e
            .get("args")
            .and_then(|a| a.get("candidates"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        for pair in list.split('\n').filter(|p| !p.is_empty()) {
            *usage.entry(format!("{repo}|{pair}")).or_insert(0) += 1;
        }
    }
    usage
}

pub(super) fn decorate_usage(candidates: &mut [ReuseCandidateRow], usage: &HashMap<String, usize>) {
    for candidate in candidates.iter_mut() {
        let key = format!(
            "{}|{}->{}",
            candidate.repo_path, candidate.symbol, candidate.canonical
        );
        candidate.reuse_count = usage.get(&key).copied().unwrap_or(0);
    }
}

pub(super) fn aggregate_judge_usage(entries: &[Value]) -> JudgeSummary {
    let mut totals = JudgeSummary::default();
    for e in entries {
        if e.get("tool").and_then(Value::as_str) != Some("reuse") {
            continue;
        }
        let Some(judge) = e.get("judge").and_then(crate::journal::parse_judge) else {
            continue;
        };
        if judge.reviewed + judge.rejected + judge.failed == 0 {
            continue;
        }
        totals.runs += 1;
        totals.reviewed += judge.reviewed;
        totals.rejected += judge.rejected;
    }
    totals
}
