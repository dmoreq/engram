//! Pure, deterministic Story derivation layer over journal, engine, memory, and host ledger.

pub mod chapters;
pub mod health;
pub mod ledger;
pub mod memory_index;
pub mod moments;
pub mod sessionize;

use std::path::Path;

use crate::dashboard::data::pillar::{measured_entry_saved, StoryPillar};
use crate::dashboard::data::types::{AnalyticsView, DashboardSnapshot};
use crate::journal::UsageEntry;

pub use chapters::{Chapter, ReplayRow, ReplayRowKind};
pub use health::{HealthAction, HealthData, HealthDetail, HealthItem};
pub use ledger::{LedgerEntry, SecondLookStats};
pub use memory_index::{AnchorIssue, AnchorStatus, MemoryStoryData};
pub use moments::{Moment, MomentKind};
pub use sessionize::{PrevDelta, SessionSummary};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoryWindow {
    #[default]
    Session,
    Hour1,
    Hours24,
    Days7,
}

impl StoryWindow {
    pub fn next(self) -> Self {
        match self {
            Self::Session => Self::Hour1,
            Self::Hour1 => Self::Hours24,
            Self::Hours24 => Self::Days7,
            Self::Days7 => Self::Session,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PillarShare {
    pub pillar: StoryPillar,
    pub tokens: usize,
    pub pct: u64,
}

#[derive(Debug, Clone)]
pub struct FeedRow {
    pub ts: f64,
    pub tool: String,
    pub arg: String,
    pub saved_tokens: usize,
    pub exit_code: i64,
    pub is_host: bool,
    pub second_look: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RecapData {
    pub empty: bool,
    pub summary: Option<SessionSummary>,
    pub second_looks: Option<SecondLookStats>,
    pub has_ledger: bool,
    pub spark: Vec<usize>,
    pub pillars: Vec<PillarShare>,
    pub moments: Vec<Moment>,
    pub recent_sessions: Vec<(usize, SessionSummary)>,
    pub feed: Vec<FeedRow>,
    pub lane_engram: Vec<bool>,       // true = ok, false = err/empty
    pub lane_grep: Vec<Option<bool>>, // Some(true) = second look, Some(false) = neutral, None = empty
    pub lane_edit: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct ReplayData {
    pub chapters: Vec<Chapter>,
    pub total_calls: usize,
    pub chapter_count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct StoryView {
    pub sessions: Vec<SessionSummary>,
    pub session_idx: usize,
    pub recap: RecapData,
    pub replay: ReplayData,
    pub memory: MemoryStoryData,
    pub health: HealthData,
}

pub struct StoryQuery<'a> {
    pub window: StoryWindow,
    pub session_idx: usize,
    pub include_global_mem: bool,
    pub mem_search: &'a str,
    pub replay_tool_filter: Option<&'a str>,
}

/// Build the complete Story view model deterministically from a collected snapshot.
pub fn build_story(
    snap: &DashboardSnapshot,
    analytics: &AnalyticsView,
    query: &StoryQuery<'_>,
    anchors: Option<&[AnchorIssue]>,
    now_secs: f64,
) -> StoryView {
    let groups = sessionize::sessionize(&snap.entries, now_secs);
    let sessions: Vec<SessionSummary> = groups.iter().map(|g| g.summary.clone()).collect();
    let idx = if sessions.is_empty() {
        0
    } else {
        query.session_idx.min(sessions.len() - 1)
    };

    let active_group = groups.get(idx);
    let window_cutoff = match query.window {
        StoryWindow::Session => None,
        StoryWindow::Hour1 => Some(now_secs - 3600.0),
        StoryWindow::Hours24 => Some(now_secs - 86_400.0),
        StoryWindow::Days7 => Some(now_secs - 7.0 * 86_400.0),
    };
    let mut scoped_calls: Vec<&UsageEntry> = if let Some(cut) = window_cutoff {
        snap.entries
            .iter()
            .filter(|e| e.ts.is_some_and(|t| t >= cut))
            .collect()
    } else {
        active_group.map(|g| g.entries.clone()).unwrap_or_default()
    };
    scoped_calls.sort_by(|a, b| a.ts.unwrap_or(0.0).total_cmp(&b.ts.unwrap_or(0.0)));

    let ledger_data = active_group
        .filter(|g| g.summary.tagged)
        .and_then(|g| ledger::read_session_ledger(&g.summary.id));
    let sl_res = ledger_data
        .as_deref()
        .map(ledger::second_look)
        .unwrap_or_default();

    let recap = build_recap(
        &groups,
        idx,
        &scoped_calls,
        ledger_data.as_deref(),
        &sl_res,
        &snap.rollups,
    );

    let replay_calls: Vec<&UsageEntry> = if let Some(tool) = query.replay_tool_filter {
        scoped_calls
            .iter()
            .copied()
            .filter(|e| e.tool == tool)
            .collect()
    } else {
        scoped_calls.clone()
    };
    let chapters = chapters::build_chapters(
        &replay_calls,
        ledger_data.as_deref(),
        &sl_res.discover_indices,
    );
    let chapter_count = chapters.len();
    let replay = ReplayData {
        total_calls: replay_calls.len(),
        chapter_count,
        chapters,
    };

    let memory = memory_index::build_memory_story(
        &snap.entries,
        &snap.memories,
        anchors,
        query.include_global_mem,
        query.mem_search,
        now_secs,
    );

    let anchor_slice = anchors.unwrap_or(&[]);
    let health = health::build_health(
        analytics,
        snap.engine.as_ref(),
        snap.arch.as_ref(),
        &snap.reuse,
        anchor_slice,
        &snap.entries,
    );

    StoryView {
        sessions,
        session_idx: idx,
        recap,
        replay,
        memory,
        health,
    }
}

fn build_recap(
    groups: &[sessionize::SessionGroup<'_>],
    idx: usize,
    calls: &[&UsageEntry],
    ledger: Option<&[LedgerEntry]>,
    sl_res: &ledger::SecondLookResult,
    rollups: &[crate::journal::rollup::RollupBucket],
) -> RecapData {
    let summary = groups
        .get(idx)
        .map(|g| g.summary.clone())
        .or_else(|| sessionize::rollup_daily_fallback(rollups));
    if summary.is_none() && calls.is_empty() {
        return RecapData {
            empty: true,
            ..Default::default()
        };
    }

    let mut spark = Vec::with_capacity(calls.len());
    let mut running = 0usize;
    let mut pillar_tok = [0usize; 3];
    for e in calls {
        let (tok, _) = measured_entry_saved(e);
        running += tok;
        spark.push(running);
        if let Some(p) = crate::dashboard::data::pillar::story_pillar(&e.tool) {
            let slot = match p {
                StoryPillar::Graph => 0,
                StoryPillar::Reuse => 1,
                StoryPillar::Memory => 2,
            };
            pillar_tok[slot] += tok;
        }
    }
    let pillar_total: usize = pillar_tok.iter().sum();
    let pillars: Vec<PillarShare> = StoryPillar::ALL
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let pct = if pillar_total > 0 {
                ((pillar_tok[i] as f64 / pillar_total as f64) * 100.0).round() as u64
            } else {
                0
            };
            PillarShare {
                pillar: p,
                tokens: pillar_tok[i],
                pct,
            }
        })
        .collect();

    let moments = moments::select_moments(calls);
    let recent_start = idx.saturating_sub(2);
    let recent_sessions: Vec<(usize, SessionSummary)> = groups
        [recent_start..=idx.min(groups.len().saturating_sub(1))]
        .iter()
        .enumerate()
        .filter(|_| !groups.is_empty())
        .map(|(offset, g)| (recent_start + offset, g.summary.clone()))
        .collect();

    let mut feed: Vec<FeedRow> = calls
        .iter()
        .rev()
        .take(14)
        .map(|e| FeedRow {
            ts: e.ts.unwrap_or(0.0),
            tool: e.tool.clone(),
            arg: chapters::entry_arg(e),
            saved_tokens: measured_entry_saved(e).0,
            exit_code: e.exit_code,
            is_host: false,
            second_look: false,
        })
        .collect();
    if let Some(list) = ledger {
        for (i, le) in list.iter().enumerate() {
            if le.k == "discover" {
                feed.push(FeedRow {
                    ts: le.t as f64,
                    tool: "rg/grep".into(),
                    arg: "(host)".into(),
                    saved_tokens: 0,
                    exit_code: 0,
                    is_host: true,
                    second_look: sl_res.discover_indices.contains(&i),
                });
            }
        }
        feed.sort_by(|a, b| b.ts.partial_cmp(&a.ts).unwrap_or(std::cmp::Ordering::Equal));
        feed.truncate(14);
    }

    let lane_engram: Vec<bool> = calls
        .iter()
        .rev()
        .take(30)
        .rev()
        .map(|e| e.exit_code == 0)
        .collect();
    let lane_grep: Vec<Option<bool>> = ledger
        .map(|list| {
            list.iter()
                .enumerate()
                .rev()
                .take(30)
                .rev()
                .map(|(i, le)| (le.k == "discover").then(|| sl_res.discover_indices.contains(&i)))
                .collect()
        })
        .unwrap_or_default();
    let lane_edit: Vec<usize> = ledger
        .map(|list| {
            list.iter()
                .rev()
                .take(30)
                .rev()
                .map(|le| usize::from(le.k == "edit"))
                .collect()
        })
        .unwrap_or_default();

    RecapData {
        empty: false,
        summary,
        second_looks: sl_res.stats.clone(),
        has_ledger: ledger.is_some(),
        spark,
        pillars,
        moments,
        recent_sessions,
        feed,
        lane_engram,
        lane_grep,
        lane_edit,
    }
}

/// Read-only lookup for Replay drawer hint when an empty call used a short symbol name.
pub fn lookup_empty_call_hint(root: Option<&Path>, target: &str) -> Option<String> {
    if target.is_empty() || target.len() > 128 {
        return None;
    }
    let root = crate::walk::discover_root(root).ok()?;
    let conn = crate::db::try_open_index(&root).ok()?;
    let mut stmt = conn
        .prepare(
            "SELECT file_path, qualname FROM symbols
             WHERE name = ?1 OR qualname LIKE ?2 ESCAPE '\\'
             ORDER BY (name = ?1) DESC, file_path ASC, qualname ASC LIMIT 1",
        )
        .ok()?;
    let like = format!("%{}", crate::db::like_escape(target));
    stmt.query_row(rusqlite::params![target, like], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })
    .ok()
    .map(|(file, qname)| format!("symbol is in {file}, full name {qname}"))
}
