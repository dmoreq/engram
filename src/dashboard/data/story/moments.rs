//! Notable moment selection for Story Recap (top savings, empty runs, memory-before-edit).

use std::collections::HashSet;

use crate::dashboard::data::pillar::measured_entry_saved;
use crate::dashboard::data::story::chapters::{entry_arg, entry_target_dir};
use crate::error::ExitClass;
use crate::journal::UsageEntry;

pub const MAX_MOMENTS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MomentKind {
    TopSaving {
        tool: String,
        target: String,
        shown: usize,
        src_bytes: u64,
    },
    EmptyRun {
        tool: String,
        target: String,
        count: usize,
    },
    MemoryBeforeEdit {
        mem_key: String,
        dir: String,
    },
}

#[derive(Debug, Clone)]
pub struct Moment {
    pub ts: f64,
    pub is_warn: bool,
    pub saved_tokens: usize,
    pub kind: MomentKind,
}

/// Select up to 3 notable moments, deduplicated by `(tool, target)` and sorted by time.
pub(crate) fn select_moments(calls: &[&UsageEntry]) -> Vec<Moment> {
    let mut moments = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();

    // 1. Top 2 calls by measured saved tokens.
    let mut scored: Vec<(&UsageEntry, usize)> = calls
        .iter()
        .map(|e| (*e, measured_entry_saved(e).0))
        .filter(|(_, s)| *s > 0)
        .collect();
    scored.sort_by(|a, b| {
        b.1.cmp(&a.1).then_with(|| {
            a.0.ts
                .partial_cmp(&b.0.ts)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    for (e, saved) in scored {
        if moments.len() >= 2 {
            break;
        }
        let target = entry_arg(e);
        if seen.insert((e.tool.clone(), target.clone())) {
            let shown = e.shown.unwrap_or(e.result_count).max(0) as usize;
            moments.push(Moment {
                ts: e.ts.unwrap_or(0.0),
                is_warn: false,
                saved_tokens: saved,
                kind: MomentKind::TopSaving {
                    tool: e.tool.clone(),
                    target,
                    shown,
                    src_bytes: e.src_bytes,
                },
            });
        }
    }

    // 2. Any run of >= 3 consecutive empty/error results on the same (tool, target).
    let mut i = 0;
    while i < calls.len() {
        let cls = ExitClass::of(calls[i].exit_code);
        if cls != ExitClass::Empty && cls != ExitClass::Error {
            i += 1;
            continue;
        }
        let key = (calls[i].tool.clone(), entry_arg(calls[i]));
        let mut j = i + 1;
        while j < calls.len()
            && matches!(
                ExitClass::of(calls[j].exit_code),
                ExitClass::Empty | ExitClass::Error
            )
            && calls[j].tool == key.0
            && entry_arg(calls[j]) == key.1
        {
            j += 1;
        }
        let run_len = j - i;
        if run_len >= 3 && seen.insert(key.clone()) {
            moments.push(Moment {
                ts: calls[i].ts.unwrap_or(0.0),
                is_warn: true,
                saved_tokens: 0,
                kind: MomentKind::EmptyRun {
                    tool: key.0,
                    target: key.1,
                    count: run_len,
                },
            });
            break;
        }
        i = j;
    }

    // 3. First memory recall followed by build/reuse/path-bearing edit call within 5 calls.
    for (idx, e) in calls.iter().enumerate() {
        if !matches!(e.tool.as_str(), "mem_query" | "mem_get") || e.mem_keys.is_empty() {
            continue;
        }
        let after = &calls[(idx + 1).min(calls.len())..(idx + 6).min(calls.len())];
        if let Some(dir) = after.iter().find_map(|x| entry_target_dir(x)) {
            let mk = e.mem_keys[0].clone();
            if seen.insert((e.tool.clone(), mk.clone())) {
                moments.push(Moment {
                    ts: e.ts.unwrap_or(0.0),
                    is_warn: false,
                    saved_tokens: 0,
                    kind: MomentKind::MemoryBeforeEdit { mem_key: mk, dir },
                });
                break;
            }
        }
    }

    moments.sort_by(|a, b| a.ts.partial_cmp(&b.ts).unwrap_or(std::cmp::Ordering::Equal));
    moments.truncate(MAX_MOMENTS);
    moments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(ts: f64, tool: &str, arg: &str, exit: i64, net: u64) -> UsageEntry {
        UsageEntry {
            tool: tool.into(),
            ts: Some(ts),
            exit_code: exit,
            net_saved_tokens: Some(net),
            shown: Some(5),
            result_count: 5,
            args: Some(serde_json::json!({ "target": arg, "terms": arg })),
            ..Default::default()
        }
    }

    #[test]
    fn moments_detect_top_savings_and_empty_run() {
        let a = call(100.0, "search", "alpha", 0, 5000);
        let b = call(110.0, "impact", "Missing", 1, 0);
        let c = call(111.0, "impact", "Missing", 1, 0);
        let d = call(112.0, "impact", "Missing", 1, 0);
        let m = select_moments(&[&a, &b, &c, &d]);
        assert_eq!(m.len(), 2);
        assert!(!m[0].is_warn);
        assert!(m[1].is_warn);
    }
}
