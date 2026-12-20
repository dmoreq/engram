//! Story TUI state, 4-screen navigation, keyboard dispatch, drawers, and 5s live ticker.

use std::time::{Duration, Instant};

mod keys;

use crate::dashboard::data::analytics::compute_analytics;
use crate::dashboard::data::story::{
    build_story, AnchorIssue, HealthDetail, StoryQuery, StoryView, StoryWindow,
};
use crate::dashboard::data::types::{
    AnalyticsFilter, AnalyticsView, DashboardSnapshot, TimeWindow,
};

use super::charts::fmt_tok_thin;
use super::i18n::Lang;
use super::palette::ThemeMode;

pub const TICKER_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Recap,
    Replay,
    Memory,
    Health,
}

impl Screen {
    pub const ALL: [Screen; 4] = [
        Screen::Recap,
        Screen::Replay,
        Screen::Memory,
        Screen::Health,
    ];

    pub fn index(self) -> usize {
        match self {
            Screen::Recap => 0,
            Screen::Replay => 1,
            Screen::Memory => 2,
            Screen::Health => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    None,
    Refresh,
    RunBuild,
    LoadAnchors,
    LookupReplayHint { target: String },
    Quit,
}

#[derive(Debug)]
pub struct AppState {
    pub screen: Screen,
    pub lang: Lang,
    pub theme_mode: ThemeMode,
    pub no_color: bool,
    pub ascii_only: bool,
    pub is_global: bool,
    pub window: StoryWindow,
    pub session_idx: usize,
    pub selected: [usize; 4],
    pub wide_focus_feed: bool,
    pub replay_drawer_open: bool,
    pub replay_hint: Option<String>,
    pub replay_tool_filter: Option<String>,
    pub memory_drawer_open: bool,
    pub mem_search: String,
    pub search_mode: bool,
    pub include_global: bool,
    pub health_drawer: Option<HealthDetail>,
    pub help_open: bool,
    pub status_text: String,
    pub paused: bool,
    pub error_banner: Option<String>,
    pub ticker: Option<(String, Instant)>,
    pub build_in_flight: bool,
    pub anchors: Option<Vec<AnchorIssue>>,
    pub anchors_loading: bool,
    pub snapshot: DashboardSnapshot,
    pub analytics: AnalyticsView,
    pub story: StoryView,
    last_entry_count: usize,
    pinned_session_id: Option<String>,
}

impl AppState {
    pub fn new(
        is_global: bool,
        no_color: bool,
        lang: Lang,
        theme_mode: ThemeMode,
        ascii_only: bool,
    ) -> Self {
        Self {
            screen: Screen::Recap,
            lang,
            theme_mode,
            no_color,
            ascii_only,
            is_global,
            window: StoryWindow::Session,
            session_idx: 0,
            selected: [0; 4],
            wide_focus_feed: false,
            replay_drawer_open: false,
            replay_hint: None,
            replay_tool_filter: None,
            memory_drawer_open: false,
            mem_search: String::new(),
            search_mode: false,
            include_global: true,
            health_drawer: None,
            help_open: false,
            status_text: "loading...".to_string(),
            paused: false,
            error_banner: None,
            ticker: None,
            build_in_flight: false,
            anchors: None,
            anchors_loading: false,
            snapshot: DashboardSnapshot::default(),
            analytics: AnalyticsView::default(),
            story: StoryView::default(),
            last_entry_count: 0,
            pinned_session_id: None,
        }
    }

    pub fn active_ticker(&self) -> Option<&str> {
        self.ticker
            .as_ref()
            .filter(|(_, at)| at.elapsed() < TICKER_TTL)
            .map(|(msg, _)| msg.as_str())
    }

    pub fn recompute_story(&mut self) {
        let now = crate::db::unix_now() as f64;
        let filter = AnalyticsFilter {
            window: TimeWindow::Days7,
            ..Default::default()
        };
        self.analytics = compute_analytics(&self.snapshot.entries, &filter, now);
        self.story = build_story(
            &self.snapshot,
            &self.analytics,
            &StoryQuery {
                window: self.window,
                session_idx: self.session_idx,
                include_global_mem: self.include_global,
                mem_search: &self.mem_search,
                replay_tool_filter: self.replay_tool_filter.as_deref(),
            },
            self.anchors.as_deref(),
            now,
        );
        if let Some(ref pinned) = self.pinned_session_id {
            if let Some(pos) = self.story.sessions.iter().position(|s| &s.id == pinned) {
                self.session_idx = pos;
                self.story.session_idx = pos;
            } else if !self.story.sessions.is_empty() {
                self.session_idx = self.story.sessions.len() - 1;
                self.story.session_idx = self.session_idx;
            }
        } else if !self.story.sessions.is_empty() {
            self.session_idx = self.story.sessions.len() - 1;
            self.story.session_idx = self.session_idx;
            self.story = build_story(
                &self.snapshot,
                &self.analytics,
                &StoryQuery {
                    window: self.window,
                    session_idx: self.session_idx,
                    include_global_mem: self.include_global,
                    mem_search: &self.mem_search,
                    replay_tool_filter: self.replay_tool_filter.as_deref(),
                },
                self.anchors.as_deref(),
                now,
            );
        }
        self.clamp_selection();
    }

    pub fn apply_snapshot(&mut self, snap: DashboardSnapshot, status: String) {
        let prev_count = self.last_entry_count;
        let new_count = snap.entries.len();
        if prev_count > 0 && new_count > prev_count {
            if let Some(newest) = snap.entries.last() {
                let (tok, _) = crate::dashboard::data::pillar::measured_entry_saved(newest);
                let msg = if tok > 0 {
                    format!("+{} tok · {} just now", fmt_tok_thin(tok), newest.tool)
                } else {
                    format!("{} just now", newest.tool)
                };
                self.ticker = Some((msg, Instant::now()));
            }
        }
        self.last_entry_count = new_count;
        self.snapshot = snap;
        self.status_text = status;
        self.error_banner = None;
        self.recompute_story();
    }

    pub fn apply_anchors(&mut self, issues: Vec<AnchorIssue>) {
        self.anchors = Some(issues);
        self.anchors_loading = false;
        self.recompute_story();
    }

    pub fn replay_row_count(&self) -> usize {
        self.story
            .replay
            .chapters
            .iter()
            .map(|c| c.rows.len())
            .sum()
    }

    fn current_list_len(&self) -> usize {
        match self.screen {
            Screen::Recap => self.story.health.do_items.len().min(3),
            Screen::Replay => self.replay_row_count(),
            Screen::Memory => {
                self.story.memory.most_recalled.len()
                    + self.story.memory.written_this_week.len()
                    + self.story.memory.lost_anchors.len()
            }
            Screen::Health => {
                self.story.health.do_items.len() + self.story.health.could_do_items.len()
            }
        }
    }

    pub fn clamp_selection(&mut self) {
        let len = self.current_list_len();
        let idx = self.screen.index();
        if len == 0 {
            self.selected[idx] = 0;
        } else if self.selected[idx] >= len {
            self.selected[idx] = len - 1;
        }
    }

    pub fn selected_replay_row(&self) -> Option<&crate::dashboard::data::story::ReplayRow> {
        let target = self.selected[Screen::Replay.index()];
        let mut cur = 0usize;
        for ch in &self.story.replay.chapters {
            for r in &ch.rows {
                if cur == target {
                    return Some(r);
                }
                cur += 1;
            }
        }
        None
    }

    pub fn selected_memory_key(&self) -> Option<String> {
        let idx = self.selected[Screen::Memory.index()];
        let m = &self.story.memory;
        if idx < m.most_recalled.len() {
            return Some(m.most_recalled[idx].key.clone());
        }
        let idx2 = idx.saturating_sub(m.most_recalled.len());
        if idx2 < m.written_this_week.len() {
            return Some(m.written_this_week[idx2].key.clone());
        }
        let idx3 = idx2.saturating_sub(m.written_this_week.len());
        m.lost_anchors.get(idx3).map(|a| a.key.clone())
    }

    pub fn selected_health_item(&self) -> Option<&crate::dashboard::data::story::HealthItem> {
        let idx = self.selected[Screen::Health.index()];
        let h = &self.story.health;
        if idx < h.do_items.len() {
            h.do_items.get(idx)
        } else {
            h.could_do_items.get(idx - h.do_items.len())
        }
    }
}
