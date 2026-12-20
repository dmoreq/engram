//! Read-only host activity ledger reader and `second_look` port matching
//! `integrations/shared/evidence.ts`.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::Deserialize;

pub const FOLLOW_UP: usize = 3;
pub const MIN_SAMPLE: usize = 3;
const LEDGER_MAX_LINES: usize = 2000;

const NAVIGATION: &[&str] = &[
    "search", "context", "callers", "callees", "symbols", "impact", "imports",
];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LedgerEntry {
    pub t: i64,
    pub ts_ms: Option<u64>,
    pub k: String,
    pub repo: Option<String>,
    pub n: Option<u64>,
    pub ms: Option<f64>,
    pub sym: Option<bool>,
    pub h: Option<bool>,
    pub code: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondLookStats {
    pub total: usize,
    pub followed: usize,
    pub pct: u64,
}

#[derive(Debug, Clone, Default)]
pub struct SecondLookResult {
    pub stats: Option<SecondLookStats>,
    pub discover_indices: HashSet<usize>,
}

fn is_navigation_entry(e: &LedgerEntry) -> bool {
    e.k.strip_prefix("eg:")
        .is_some_and(|tool| NAVIGATION.contains(&tool))
}

/// Port of `secondLook` from `integrations/shared/evidence.ts`.
/// A navigation call counts as "needed a second look" when a `discover`
/// entry follows within `FOLLOW_UP` entries. Trailing unsettled entries
/// are skipped until followed or `FOLLOW_UP` calls pass.
pub fn second_look(list: &[LedgerEntry]) -> SecondLookResult {
    let mut total = 0usize;
    let mut followed = 0usize;
    let mut discover_indices = HashSet::new();

    for (i, x) in list.iter().enumerate() {
        if !is_navigation_entry(x) {
            continue;
        }
        let end = (i + 1 + FOLLOW_UP).min(list.len());
        let after = &list[i + 1..end];
        let mut hit = false;
        for (offset, y) in after.iter().enumerate() {
            if y.k == "discover" {
                hit = true;
                discover_indices.insert(i + 1 + offset);
            }
        }
        if !hit && after.len() < FOLLOW_UP {
            continue;
        }
        total += 1;
        if hit {
            followed += 1;
        }
    }

    let stats = (total >= MIN_SAMPLE).then(|| {
        let pct = ((100.0 * followed as f64) / total as f64).round() as u64;
        SecondLookStats {
            total,
            followed,
            pct,
        }
    });

    SecondLookResult {
        stats,
        discover_indices,
    }
}

/// Strictly read-only lookup of `~/.engram/hook-state/<host>/<session>/ledger.jsonl`.
/// Returns `None` when no matching ledger exists or path validation fails.
pub fn read_session_ledger(session_id: &str) -> Option<Vec<LedgerEntry>> {
    if session_id.is_empty()
        || session_id.contains('/')
        || session_id.contains('\\')
        || session_id.contains("..")
    {
        return None;
    }
    let global_dir = crate::db::global_eg_dir().ok()?;
    let hook_state = global_dir.join("hook-state");
    read_session_ledger_under(&hook_state, session_id)
}

fn read_session_ledger_under(hook_state: &Path, session_id: &str) -> Option<Vec<LedgerEntry>> {
    if !hook_state.is_dir() || crate::db::reject_symlink(hook_state, "hook-state").is_err() {
        return None;
    }
    let hosts = fs::read_dir(hook_state).ok()?;
    for host in hosts.flatten() {
        let host_path = host.path();
        if !host_path.is_dir() || crate::db::reject_symlink(&host_path, "host ledger dir").is_err()
        {
            continue;
        }
        let ledger_path = host_path.join(session_id).join("ledger.jsonl");
        if !ledger_path.is_file()
            || crate::db::reject_symlink(&ledger_path, "ledger.jsonl").is_err()
        {
            continue;
        }
        return parse_ledger_file(&ledger_path);
    }
    None
}

fn parse_ledger_file(path: &Path) -> Option<Vec<LedgerEntry>> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let mut entries = Vec::new();
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<LedgerEntry>(trimmed) {
            entries.push(entry);
        }
    }
    if entries.len() > LEDGER_MAX_LINES {
        entries.drain(0..entries.len() - LEDGER_MAX_LINES);
    }
    (!entries.is_empty()).then_some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(t: i64, k: &str) -> LedgerEntry {
        LedgerEntry {
            t,
            k: k.to_string(),
            ..Default::default()
        }
    }

    /// Cross-check parity with `integrations/shared/evidence.test.ts:25-36`.
    #[test]
    fn second_look_matches_evidence_ts_fixture() {
        let list = vec![
            e(1, "eg:search"),
            e(2, "discover"),
            e(3, "edit"),
            e(4, "edit"),
            e(5, "eg:context"),
            e(6, "edit"),
            e(7, "edit"),
            e(8, "edit"),
            e(9, "eg:callers"),
            e(10, "edit"),
            e(11, "edit"),
            e(12, "edit"),
            e(13, "eg:search"),
        ];
        let res = second_look(&list);
        assert_eq!(
            res.stats,
            Some(SecondLookStats {
                total: 3,
                followed: 1,
                pct: 33
            })
        );
        assert!(res.discover_indices.contains(&1));
        assert_eq!(res.discover_indices.len(), 1);
    }

    #[test]
    fn second_look_hides_below_min_sample() {
        let list = vec![
            e(1, "eg:search"),
            e(2, "discover"),
            e(3, "edit"),
            e(4, "edit"),
            e(5, "eg:context"),
            e(6, "edit"),
            e(7, "edit"),
            e(8, "edit"),
        ];
        assert_eq!(second_look(&list).stats, None);
    }
}
