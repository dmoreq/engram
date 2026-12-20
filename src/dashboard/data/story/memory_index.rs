//! Inverted `mem_keys` recall index, written-this-week check, 7-day note timeline,
//! and lazy read-only anchor health diagnostics.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::dashboard::data::types::MemoriesData;
use crate::db;
use crate::journal::UsageEntry;

pub const WEEK_SECS: f64 = 7.0 * 86_400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorStatus {
    Broken,
    Modified,
}

#[derive(Debug, Clone)]
pub struct AnchorIssue {
    pub key: String,
    pub status: AnchorStatus,
    pub ref_raw: String,
    pub fix_cmd: String,
}

#[derive(Debug, Clone)]
pub struct RecallEvent {
    pub ts: f64,
    pub session: String,
    pub tool: String,
}

#[derive(Debug, Clone)]
pub struct MostRecalledRow {
    pub key: String,
    pub kind: String,
    pub recalls: usize,
    pub sessions: usize,
    pub ratio: f64,
    pub daily: [(String, usize); 7],
    pub top_tool: String,
}

#[derive(Debug, Clone)]
pub struct WrittenWeekRow {
    pub key: String,
    pub created_at: i64,
    pub recalls_after: usize,
    pub last_recall_ts: Option<f64>,
}

pub type NoteTimeline = ([(String, usize); 7], usize, String);

#[derive(Debug, Clone, Default)]
pub struct MemoryStoryData {
    pub total_notes: usize,
    pub recalled_7d: usize,
    pub unused_count: usize,
    pub lost_anchors: Vec<AnchorIssue>,
    pub most_recalled: Vec<MostRecalledRow>,
    pub written_this_week: Vec<WrittenWeekRow>,
    pub note_timelines: HashMap<String, NoteTimeline>,
}

fn mmdd_utc(ts_secs: i64) -> String {
    let z = ts_secs.div_euclid(86_400) + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{m:02}/{d:02}")
}

fn build_recall_index(entries: &[UsageEntry]) -> HashMap<String, Vec<RecallEvent>> {
    let mut index: HashMap<String, Vec<RecallEvent>> = HashMap::new();
    for e in entries {
        if matches!(e.tool.as_str(), "mem_write" | "mem_touch" | "mem_delete") {
            continue;
        }
        let ts = e.ts.unwrap_or(0.0);
        let session = e
            .session
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("t:{}", (ts as i64) / 1800));
        for key in &e.mem_keys {
            index.entry(key.clone()).or_default().push(RecallEvent {
                ts,
                session: session.clone(),
                tool: e.tool.clone(),
            });
        }
    }
    index
}

fn build_daily_bins(
    events: &[RecallEvent],
    now_secs: f64,
) -> ([(String, usize); 7], usize, String) {
    let today = (now_secs as i64).div_euclid(86_400);
    let mut bins: [(String, usize); 7] = std::array::from_fn(|i| {
        let day = today - (6 - i as i64);
        (mmdd_utc(day * 86_400), 0)
    });
    let mut sessions = HashSet::new();
    let mut tool_counts: HashMap<&str, usize> = HashMap::new();
    for ev in events {
        let day = (ev.ts as i64).div_euclid(86_400);
        let offset = today - day;
        if (0..7).contains(&offset) {
            bins[6 - offset as usize].1 += 1;
            sessions.insert(ev.session.as_str());
            *tool_counts.entry(ev.tool.as_str()).or_default() += 1;
        }
    }
    let top_tool = tool_counts
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .map(|(t, _)| t.to_string())
        .unwrap_or_else(|| "mem_query".to_string());
    (bins, sessions.len(), top_tool)
}

pub(crate) fn build_memory_story(
    entries: &[UsageEntry],
    memories: &MemoriesData,
    anchors: Option<&[AnchorIssue]>,
    include_global: bool,
    search: &str,
    now_secs: f64,
) -> MemoryStoryData {
    let index = build_recall_index(entries);
    let q = search.trim().to_ascii_lowercase();
    let cutoff = now_secs - WEEK_SECS;

    let visible: Vec<_> = memories
        .notes
        .iter()
        .filter(|n| include_global || n.repo_path.is_some())
        .filter(|n| {
            q.is_empty()
                || n.key.to_ascii_lowercase().contains(&q)
                || n.kind.to_ascii_lowercase().contains(&q)
                || n.body.to_ascii_lowercase().contains(&q)
        })
        .collect();

    let mut recalled_7d = 0usize;
    let mut ranked: Vec<MostRecalledRow> = Vec::new();
    let mut written_this_week: Vec<WrittenWeekRow> = Vec::new();
    let mut note_timelines: HashMap<String, NoteTimeline> = HashMap::new();

    for n in &visible {
        let evs = index.get(&n.key).map(Vec::as_slice).unwrap_or(&[]);
        let recent_evs: Vec<&RecallEvent> = evs.iter().filter(|ev| ev.ts >= cutoff).collect();
        let (daily, sess_7d, top_tool) = build_daily_bins(evs, now_secs);
        note_timelines.insert(n.key.clone(), (daily.clone(), sess_7d, top_tool.clone()));
        if !recent_evs.is_empty() {
            recalled_7d += 1;
            ranked.push(MostRecalledRow {
                key: n.key.clone(),
                kind: n.kind.clone(),
                recalls: recent_evs.len(),
                sessions: sess_7d.max(1),
                ratio: 0.0,
                daily,
                top_tool,
            });
        }
        if n.created_at as f64 >= cutoff {
            let after: Vec<&RecallEvent> = evs
                .iter()
                .filter(|ev| ev.ts >= n.created_at as f64)
                .collect();
            let last_recall_ts = after.iter().map(|ev| ev.ts).reduce(f64::max);
            written_this_week.push(WrittenWeekRow {
                key: n.key.clone(),
                created_at: n.created_at,
                recalls_after: after.len(),
                last_recall_ts,
            });
        }
    }

    ranked.sort_by(|a, b| b.recalls.cmp(&a.recalls).then_with(|| a.key.cmp(&b.key)));
    ranked.truncate(5);
    let max_rec = ranked.first().map(|r| r.recalls).unwrap_or(1).max(1);
    for r in &mut ranked {
        r.ratio = r.recalls as f64 / max_rec as f64;
    }

    written_this_week.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.key.cmp(&b.key))
    });
    written_this_week.truncate(6);

    let total_notes = visible.len();
    let unused_count = total_notes.saturating_sub(recalled_7d);
    let lost_anchors = anchors.map(|a| a.to_vec()).unwrap_or_default();

    MemoryStoryData {
        total_notes,
        recalled_7d,
        unused_count,
        lost_anchors,
        most_recalled: ranked,
        written_this_week,
        note_timelines,
    }
}

/// Lazy read-only anchor health scan called only when Memory or Health opens.
pub fn collect_anchor_issues(root: Option<&Path>) -> Vec<AnchorIssue> {
    let Ok(root) = crate::walk::discover_root(root) else {
        return Vec::new();
    };
    let Ok(mem_conn) = db::open_memory(db::StoreLocation::Local(&root), db::StoreMode::Query)
    else {
        return Vec::new();
    };
    let Ok(index_conn) = db::try_open_index(&root) else {
        return Vec::new();
    };
    let filter = db::MemFilter {
        kind: None,
        now: db::unix_now(),
    };
    let Ok(rows) = db::memory_current_rows_with_refs(&mem_conn, &filter, None, true) else {
        return Vec::new();
    };
    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    let refs_map = db::memory_refs_for_ids(&mem_conn, &ids).unwrap_or_default();
    let canon_root = std::fs::canonicalize(&root).ok();

    let mut issues = Vec::new();
    for row in &rows {
        let Some(records) = refs_map.get(&row.id) else {
            continue;
        };
        let mut first_modified: Option<AnchorIssue> = None;
        let mut found_broken = false;
        for rec in records {
            match db::resolve_ref_v6(
                Some(&index_conn),
                Some(&root),
                canon_root.as_deref(),
                rec,
                false,
            ) {
                db::RefStatus::Broken => {
                    issues.push(AnchorIssue {
                        key: row.key.clone(),
                        status: AnchorStatus::Broken,
                        ref_raw: rec.ref_raw.clone(),
                        fix_cmd: format!(
                            "eg mem write {} --kind {} --refs <new-ref> --body <body>",
                            row.key, row.kind
                        ),
                    });
                    found_broken = true;
                    break;
                }
                db::RefStatus::Modified if first_modified.is_none() => {
                    first_modified = Some(AnchorIssue {
                        key: row.key.clone(),
                        status: AnchorStatus::Modified,
                        ref_raw: rec.ref_raw.clone(),
                        fix_cmd: format!("eg mem touch {}", row.key),
                    });
                }
                db::RefStatus::Modified | db::RefStatus::Valid | db::RefStatus::Unverified => {}
            }
        }
        if !found_broken {
            if let Some(m) = first_modified {
                issues.push(m);
            }
        }
    }
    issues.sort_by(|a, b| a.key.cmp(&b.key));
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::data::types::MemoryNoteRow;

    #[test]
    fn excludes_mem_write_and_mem_touch_from_recalls() {
        let now = 1_700_000_000.0;
        let entries = vec![
            UsageEntry {
                tool: "mem_write".into(),
                ts: Some(now - 100.0),
                mem_keys: vec!["k1".into()],
                ..Default::default()
            },
            UsageEntry {
                tool: "mem_touch".into(),
                ts: Some(now - 90.0),
                mem_keys: vec!["k1".into()],
                ..Default::default()
            },
            UsageEntry {
                tool: "mem_query".into(),
                ts: Some(now - 80.0),
                session: Some("s1".into()),
                mem_keys: vec!["k1".into()],
                ..Default::default()
            },
        ];
        let mem = MemoriesData {
            notes: vec![MemoryNoteRow {
                store: "local".into(),
                repo_path: Some("/r".into()),
                key: "k1".into(),
                rev: 1,
                kind: "gotcha".into(),
                body: "b".into(),
                tags: vec![],
                refs: vec![],
                recall_count: 1,
                created_at: (now - 1000.0) as i64,
                updated_at: (now - 1000.0) as i64,
                anchored_at: 0,
            }],
            errors: vec![],
        };
        let story = build_memory_story(&entries, &mem, None, true, "", now);
        assert_eq!(story.recalled_7d, 1);
        assert_eq!(story.most_recalled[0].recalls, 1);
        assert_eq!(story.written_this_week[0].recalls_after, 1);
    }
}
