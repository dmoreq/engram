//! Deterministic session grouping, 30-minute idle splitting, and previous-session deltas.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::dashboard::data::pillar::{dollars_range, measured_entry_saved};
use crate::error::ExitClass;
use crate::journal::{rollup::RollupBucket, UsageEntry};
use crate::repo::{canonical_repo_bucket, UNATTRIBUTED};

pub const RAW_RETENTION_SECS: f64 = 7.0 * 86_400.0;
pub const UNTAGGED_SPLIT_GAP_SECS: f64 = 30.0 * 60.0;
pub const MIN_DELTA_BASE: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrevDelta {
    None,
    SmallBase {
        prev_calls: usize,
        prev_saved: usize,
    },
    Pct {
        pct: i64,
        better: bool,
    },
}

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub id: String,
    pub tagged: bool,
    pub label: String,
    pub repo_bucket: String,
    pub repo_display: String,
    pub agent: String,
    pub start_ts: f64,
    pub end_ts: f64,
    pub calls: usize,
    pub answered: usize,
    pub saved_tokens: usize,
    pub is_estimated: bool,
    pub dollars_low: f64,
    pub dollars_high: f64,
    pub prev_delta: PrevDelta,
}

#[derive(Debug, Clone)]
pub(crate) struct SessionGroup<'a> {
    pub summary: SessionSummary,
    pub entries: Vec<&'a UsageEntry>,
}

fn repo_display(bucket: &str, entry: &UsageEntry) -> String {
    if let Some(name) = entry.repo_name.as_deref().filter(|s| !s.is_empty()) {
        return name.to_string();
    }
    Path::new(bucket)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| UNATTRIBUTED.to_string())
}

fn agent_of(entry: &UsageEntry) -> String {
    entry
        .agent
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|a| crate::journal::canonical_agent(a).unwrap_or_else(|| a.to_string()))
        .unwrap_or_else(|| "user".to_string())
}

fn bucket_of(entry: &UsageEntry) -> String {
    let Some(repo) = entry.repo.as_deref() else {
        return UNATTRIBUTED.to_string();
    };
    let (bucket, folded) = canonical_repo_bucket(repo, entry.worktree);
    if folded {
        bucket
    } else {
        repo.to_string()
    }
}

pub(crate) fn format_hhmm_utc(ts_secs: f64) -> String {
    let secs = ts_secs.max(0.0) as i64;
    let tod = secs.rem_euclid(86_400);
    format!("{:02}:{:02}", tod / 3600, (tod % 3600) / 60)
}

/// Group raw journal entries into chronological sessions (newest last).
pub(crate) fn sessionize(entries: &[UsageEntry], now_secs: f64) -> Vec<SessionGroup<'_>> {
    let cutoff = now_secs - RAW_RETENTION_SECS;
    let any_ts = entries.iter().any(|e| e.ts.is_some());
    let mut tagged: BTreeMap<String, Vec<&UsageEntry>> = BTreeMap::new();
    let mut untagged: BTreeMap<(String, String), Vec<&UsageEntry>> = BTreeMap::new();

    for e in entries {
        if any_ts && e.ts.is_some_and(|t| t < cutoff) {
            continue;
        }
        if let Some(sess) = e.session.as_deref().filter(|s| !s.is_empty()) {
            tagged.entry(sess.to_string()).or_default().push(e);
        } else {
            untagged
                .entry((bucket_of(e), agent_of(e)))
                .or_default()
                .push(e);
        }
    }

    let mut groups: Vec<SessionGroup<'_>> = Vec::new();
    for (sess_id, mut list) in tagged {
        list.sort_by(|a, b| a.ts.partial_cmp(&b.ts).unwrap_or(std::cmp::Ordering::Equal));
        groups.push(build_group(sess_id, true, list));
    }

    for ((bucket, agent), mut list) in untagged {
        list.sort_by(|a, b| a.ts.partial_cmp(&b.ts).unwrap_or(std::cmp::Ordering::Equal));
        let mut cur: Vec<&UsageEntry> = Vec::new();
        let mut last_ts: Option<f64> = None;
        let mut part = 0usize;
        let bucket_hash = crate::hash::fnv1a64(bucket.as_bytes()) as u32;
        for e in list {
            let split = match (last_ts, e.ts) {
                (Some(prev), Some(now)) => (now - prev) > UNTAGGED_SPLIT_GAP_SECS,
                _ => false,
            };
            if split && !cur.is_empty() {
                let first_ts = cur.first().and_then(|x| x.ts).unwrap_or(0.0);
                let id = format!("{agent}-{bucket_hash:08x}-{}#{part}", first_ts as i64);
                part += 1;
                groups.push(build_group(id, false, std::mem::take(&mut cur)));
            }
            if e.ts.is_some() {
                last_ts = e.ts;
            }
            cur.push(e);
        }
        if !cur.is_empty() {
            let first_ts = cur.first().and_then(|x| x.ts).unwrap_or(0.0);
            let id = format!("{agent}-{bucket_hash:08x}-{}#{part}", first_ts as i64);
            groups.push(build_group(id, false, cur));
        }
    }

    groups.sort_by(|a, b| {
        a.summary
            .end_ts
            .partial_cmp(&b.summary.end_ts)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.summary.id.cmp(&b.summary.id))
    });

    attach_prev_deltas(&mut groups);
    groups
}

fn build_group<'a>(id: String, tagged: bool, entries: Vec<&'a UsageEntry>) -> SessionGroup<'a> {
    let first = entries[0];
    let bucket = bucket_of(first);
    let display = repo_display(&bucket, first);
    let agent = agent_of(first);
    let start_ts = entries
        .iter()
        .filter_map(|e| e.ts)
        .fold(f64::INFINITY, f64::min);
    let end_ts = entries
        .iter()
        .filter_map(|e| e.ts)
        .fold(f64::NEG_INFINITY, f64::max);
    let start_ts = if start_ts.is_finite() { start_ts } else { 0.0 };
    let end_ts = if end_ts.is_finite() { end_ts } else { 0.0 };
    let label = if tagged {
        id.clone()
    } else {
        format!("{agent} · {}", format_hhmm_utc(start_ts))
    };
    let mut answered = 0usize;
    let mut saved_tokens = 0usize;
    let mut is_estimated = false;
    for e in &entries {
        if ExitClass::of(e.exit_code) == ExitClass::Ok {
            answered += 1;
        }
        let (tok, est) = measured_entry_saved(e);
        saved_tokens += tok;
        is_estimated |= est;
    }
    let (dollars_low, dollars_high) = dollars_range(saved_tokens);
    SessionGroup {
        summary: SessionSummary {
            id,
            tagged,
            label,
            repo_bucket: bucket,
            repo_display: display,
            agent,
            start_ts,
            end_ts,
            calls: entries.len(),
            answered,
            saved_tokens,
            is_estimated,
            dollars_low,
            dollars_high,
            prev_delta: PrevDelta::None,
        },
        entries,
    }
}

fn attach_prev_deltas(groups: &mut [SessionGroup<'_>]) {
    let mut last_by_key: HashMap<(String, String), (usize, usize)> = HashMap::new();
    for g in groups.iter_mut() {
        let key = (g.summary.repo_bucket.clone(), g.summary.agent.clone());
        if let Some(&(prev_calls, prev_saved)) = last_by_key.get(&key) {
            g.summary.prev_delta = if prev_calls < MIN_DELTA_BASE || prev_saved == 0 {
                PrevDelta::SmallBase {
                    prev_calls,
                    prev_saved,
                }
            } else {
                let diff = g.summary.saved_tokens as f64 - prev_saved as f64;
                let pct = ((diff / prev_saved as f64) * 100.0).round() as i64;
                PrevDelta::Pct {
                    pct,
                    better: pct >= 0,
                }
            };
        }
        last_by_key.insert(key, (g.summary.calls, g.summary.saved_tokens));
    }
}

/// Daily fallback totals when raw journal entries are absent or older than 7 days.
pub(crate) fn rollup_daily_fallback(rollups: &[RollupBucket]) -> Option<SessionSummary> {
    if rollups.is_empty() {
        return None;
    }
    let mut calls = 0usize;
    let mut saved_tokens = 0usize;
    let mut min_t = i64::MAX;
    let mut max_t = i64::MIN;
    for b in rollups {
        calls += b.calls as usize;
        saved_tokens += b.net_saved_tok as usize;
        min_t = min_t.min(b.ts);
        max_t = max_t.max(b.ts);
    }
    let (dollars_low, dollars_high) = dollars_range(saved_tokens);
    Some(SessionSummary {
        id: "rollup".to_string(),
        tagged: false,
        label: "7d+ rollup".to_string(),
        repo_bucket: String::new(),
        repo_display: String::new(),
        agent: "rollup".to_string(),
        start_ts: min_t as f64,
        end_ts: max_t as f64,
        calls,
        answered: calls,
        saved_tokens,
        is_estimated: false,
        dollars_low,
        dollars_high,
        prev_delta: PrevDelta::None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(ts: f64, sess: Option<&str>, agent: &str, net: u64) -> UsageEntry {
        UsageEntry {
            tool: "search".into(),
            ts: Some(ts),
            repo: Some("/repo/a".into()),
            repo_name: Some("a".into()),
            agent: Some(agent.into()),
            session: sess.map(str::to_string),
            net_saved_tokens: Some(net),
            exit_code: 0,
            ..Default::default()
        }
    }

    #[test]
    fn splits_untagged_on_30_min_gap_and_groups_tagged() {
        let now = 1_700_000_000.0;
        let entries = vec![
            mk(now - 7200.0, None, "codex", 100),
            mk(now - 7000.0, None, "codex", 200),
            mk(now - 4000.0, None, "codex", 300),
            mk(now - 500.0, Some("s-1"), "codex", 500),
            mk(now - 400.0, Some("s-1"), "codex", 700),
            mk(now - 10.0 * 86_400.0, Some("old"), "codex", 999),
        ];
        let groups = sessionize(&entries, now);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].summary.calls, 2);
        assert_eq!(groups[0].summary.saved_tokens, 300);
        assert_eq!(groups[1].summary.calls, 1);
        assert_eq!(
            groups[1].summary.prev_delta,
            PrevDelta::SmallBase {
                prev_calls: 2,
                prev_saved: 300
            }
        );
        assert_eq!(groups[2].summary.id, "s-1");
        assert_eq!(groups[2].summary.saved_tokens, 1200);
    }

    #[test]
    fn delta_computes_pct_above_min_base() {
        let now = 1_700_000_000.0;
        let mut entries: Vec<UsageEntry> = (0..5)
            .map(|i| mk(now - 3600.0 + i as f64, Some("s1"), "codex", 200))
            .collect();
        entries.push(mk(now - 100.0, Some("s2"), "codex", 1500));
        let groups = sessionize(&entries, now);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups[1].summary.prev_delta,
            PrevDelta::Pct {
                pct: 50,
                better: true
            }
        );
    }
}
