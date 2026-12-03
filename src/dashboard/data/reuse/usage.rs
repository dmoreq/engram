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

#[cfg(test)]
mod usage_tests {
    use super::*;
    use crate::dashboard::data::reuse::tests::stub_candidate;
    use serde_json::json;

    #[test]
    fn usage_aggregates_per_repo_and_candidate_pair() {
        let entries = vec![
            json!({"tool":"reuse","repo":"/r1","args":{"candidates":"a->b\nc->d"}}),
            json!({"tool":"reuse","repo":"/r1","args":{"candidates":"a->b"}}),
            json!({"tool":"reuse","repo":"/r2","args":{"candidates":"a->b"}}),
            json!({"tool":"search","repo":"/r1","args":{"candidates":"a->b"}}),
        ];
        let usage = aggregate_candidate_usage(&entries);
        assert_eq!(usage.get("/r1|a->b"), Some(&2));
        assert_eq!(usage.get("/r1|c->d"), Some(&1));
        assert_eq!(usage.get("/r2|a->b"), Some(&1));
    }

    #[test]
    fn decorate_usage_attaches_counts() {
        let mut cands = vec![stub_candidate("D1")];
        let mut usage = HashMap::new();
        usage.insert("/r|a->b".to_string(), 3);
        decorate_usage(&mut cands, &usage);
        assert_eq!(cands[0].reuse_count, 3);
    }

    #[test]
    fn judge_totals_count_runs_not_lines() {
        let entries = vec![
            json!({"tool":"reuse","judge":{"reviewed":4,"rejected":1,"failed":0}}),
            json!({"tool":"reuse","judge":{"reviewed":0,"rejected":0,"failed":0}}),
            json!({"tool":"reuse","judge":null}),
        ];
        let totals = aggregate_judge_usage(&entries);
        assert_eq!(totals.runs, 1);
        assert_eq!(totals.reviewed, 4);
        assert_eq!(totals.rejected, 1);
    }
}
