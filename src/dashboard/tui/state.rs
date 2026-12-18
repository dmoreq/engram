//! Interactive TUI state, cross-filters, and keyboard navigation.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::dashboard::data::analytics::compute_analytics;
use crate::dashboard::data::types::{
    AnalyticsFilter, AnalyticsView, DashboardSnapshot, HistMetric, MemoryNoteRow,
    PrewriteSearchRow, RecentQueryRow, RepoAggRow, ReuseCandidateRow, SurfaceFilter, TimeWindow,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Pulse,
    Efficiency,
    Reuse,
    Memories,
    Arch,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Pulse,
        Tab::Efficiency,
        Tab::Reuse,
        Tab::Memories,
        Tab::Arch,
    ];

    pub fn index(self) -> usize {
        match self {
            Tab::Pulse => 0,
            Tab::Efficiency => 1,
            Tab::Reuse => 2,
            Tab::Memories => 3,
            Tab::Arch => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tab::Pulse => "1 Pulse",
            Tab::Efficiency => "2 Efficiency",
            Tab::Reuse => "3 Reuse",
            Tab::Memories => "4 Memories",
            Tab::Arch => "5 Arch",
        }
    }

    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    None,
    Refresh,
    Quit,
}

#[derive(Debug)]
pub struct AppState {
    pub tab: Tab,
    pub is_global: bool,
    pub window: TimeWindow,
    pub repo_filter: Option<String>,
    pub agent_filter: Option<String>,
    pub surface_filter: SurfaceFilter,
    pub hist_metric: HistMetric,
    pub detector_filter: Option<String>,
    pub include_global: bool,
    pub mem_search: String,
    pub search_mode: bool,
    pub detail_open: bool,
    pub no_color: bool,
    pub status_text: String,
    pub error_banner: Option<String>,
    pub snapshot: DashboardSnapshot,
    pub analytics: AnalyticsView,
    pub selected: [usize; 5],
    pub detail_scroll: u16,
}

impl AppState {
    pub fn new(is_global: bool, no_color: bool) -> Self {
        Self {
            tab: Tab::Pulse,
            is_global,
            window: TimeWindow::Days7,
            repo_filter: None,
            agent_filter: None,
            surface_filter: SurfaceFilter::All,
            hist_metric: HistMetric::Calls,
            detector_filter: None,
            include_global: true,
            mem_search: String::new(),
            search_mode: false,
            detail_open: false,
            no_color,
            status_text: "loading...".to_string(),
            error_banner: None,
            snapshot: DashboardSnapshot::default(),
            analytics: AnalyticsView::default(),
            selected: [0; 5],
            detail_scroll: 0,
        }
    }

    pub fn analytics_filter(&self) -> AnalyticsFilter {
        AnalyticsFilter {
            window: self.window,
            repo: self.repo_filter.clone(),
            agent: self.agent_filter.clone(),
            surface: self.surface_filter,
        }
    }

    pub fn recompute_analytics(&mut self) {
        let now = crate::db::unix_now() as f64;
        self.analytics = compute_analytics(&self.snapshot.entries, &self.analytics_filter(), now);
    }

    pub fn apply_snapshot(&mut self, snap: DashboardSnapshot, status: String) {
        self.snapshot = snap;
        self.status_text = status;
        self.error_banner = None;
        if let Some(ref rf) = self.repo_filter {
            if !self.snapshot.summary.repo_aggs.contains_key(rf) {
                self.repo_filter = None;
            }
        }
        if let Some(ref af) = self.agent_filter {
            if !self.snapshot.summary.agent_aggs.contains_key(af) {
                self.agent_filter = None;
            }
        }
        self.recompute_analytics();
        self.clamp_selection();
    }

    pub fn repo_choices(&self) -> Vec<(String, String)> {
        let mut items: Vec<(String, String)> = self
            .snapshot
            .summary
            .repo_aggs
            .iter()
            .map(|(k, v)| (k.clone(), v.display.clone()))
            .collect();
        items.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        items
    }

    pub fn agent_choices(&self) -> Vec<String> {
        self.snapshot.summary.agent_aggs.keys().cloned().collect()
    }

    pub fn active_repo_label(&self) -> String {
        match &self.repo_filter {
            None => "All".to_string(),
            Some(k) => self
                .snapshot
                .summary
                .repo_aggs
                .get(k)
                .map(|r| r.display.clone())
                .unwrap_or_else(|| k.clone()),
        }
    }

    pub fn filtered_repos(&self) -> Vec<(&String, &RepoAggRow)> {
        let mut rows: Vec<_> = self.analytics.summary.repo_aggs.iter().collect();
        rows.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));
        rows
    }

    pub fn filtered_recent_queries(&self) -> Vec<&RecentQueryRow> {
        self.analytics
            .summary
            .recent_graph_queries
            .iter()
            .take(20)
            .collect()
    }

    pub fn detector_choices(&self) -> Vec<String> {
        self.snapshot
            .reuse
            .summary
            .detector_counts
            .keys()
            .cloned()
            .collect()
    }

    pub fn filtered_candidates(&self) -> Vec<&ReuseCandidateRow> {
        self.snapshot
            .reuse
            .candidates
            .iter()
            .filter(|c| {
                self.repo_filter
                    .as_ref()
                    .is_none_or(|rf| &c.repo_path == rf)
            })
            .filter(|c| {
                self.detector_filter
                    .as_ref()
                    .is_none_or(|df| &c.detector == df)
            })
            .collect()
    }

    pub fn filtered_prewrite(&self) -> Vec<&PrewriteSearchRow> {
        self.snapshot
            .reuse
            .prewrite_searches
            .iter()
            .filter(|p| {
                self.repo_filter
                    .as_ref()
                    .is_none_or(|rf| p.repo.as_ref() == Some(rf))
            })
            .take(20)
            .collect()
    }

    pub fn filtered_notes(&self) -> Vec<&MemoryNoteRow> {
        let q = self.mem_search.trim().to_ascii_lowercase();
        self.snapshot
            .memories
            .notes
            .iter()
            .filter(|n| match &self.repo_filter {
                None => true,
                Some(rf) => {
                    n.repo_path.as_ref() == Some(rf)
                        || (self.include_global && n.repo_path.is_none())
                }
            })
            .filter(|n| {
                if q.is_empty() {
                    return true;
                }
                n.key.to_ascii_lowercase().contains(&q)
                    || n.kind.to_ascii_lowercase().contains(&q)
                    || n.body.to_ascii_lowercase().contains(&q)
                    || n.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q))
                    || n.refs.iter().any(|r| r.to_ascii_lowercase().contains(&q))
            })
            .collect()
    }

    fn current_list_len(&self) -> usize {
        match self.tab {
            Tab::Pulse => self.filtered_repos().len(),
            Tab::Efficiency => self.analytics.summary.tool_aggs.len(),
            Tab::Reuse => self.filtered_candidates().len(),
            Tab::Memories => self.filtered_notes().len(),
            Tab::Arch => self.snapshot.arch.as_ref().map_or(0, |a| a.rows.len()),
        }
    }

    pub fn clamp_selection(&mut self) {
        let len = self.current_list_len();
        let idx = self.tab.index();
        if len == 0 {
            self.selected[idx] = 0;
        } else if self.selected[idx] >= len {
            self.selected[idx] = len - 1;
        }
    }

    fn cycle_opt(current: &mut Option<String>, choices: &[String]) {
        *current = if choices.is_empty() {
            None
        } else {
            match current {
                None => Some(choices[0].clone()),
                Some(cur) => choices
                    .iter()
                    .position(|x| x == cur)
                    .and_then(|i| choices.get(i + 1))
                    .cloned(),
            }
        };
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> KeyAction {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return KeyAction::Quit;
        }
        if self.search_mode {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => self.search_mode = false,
                KeyCode::Backspace => {
                    self.mem_search.pop();
                    self.selected[Tab::Memories.index()] = 0;
                    self.clamp_selection();
                }
                KeyCode::Char(c) => {
                    self.mem_search.push(c);
                    self.selected[Tab::Memories.index()] = 0;
                    self.clamp_selection();
                }
                _ => {}
            }
            return KeyAction::None;
        }

        match key.code {
            KeyCode::Char('q') => return KeyAction::Quit,
            KeyCode::Char('1') => self.switch_tab(Tab::Pulse),
            KeyCode::Char('2') => self.switch_tab(Tab::Efficiency),
            KeyCode::Char('3') => self.switch_tab(Tab::Reuse),
            KeyCode::Char('4') => self.switch_tab(Tab::Memories),
            KeyCode::Char('5') => self.switch_tab(Tab::Arch),
            KeyCode::Tab => self.switch_tab(self.tab.next()),
            KeyCode::BackTab => self.switch_tab(self.tab.prev()),
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::Enter | KeyCode::Char(' ')
                if matches!(self.tab, Tab::Memories | Tab::Arch) =>
            {
                self.detail_open = !self.detail_open;
                self.detail_scroll = 0;
            }
            KeyCode::PageDown => self.detail_scroll = self.detail_scroll.saturating_add(4),
            KeyCode::PageUp => self.detail_scroll = self.detail_scroll.saturating_sub(4),
            KeyCode::Char('t') => {
                self.window = self.window.next();
                self.recompute_analytics();
                self.clamp_selection();
            }
            KeyCode::Char('f') => {
                let choices: Vec<String> =
                    self.repo_choices().into_iter().map(|(k, _)| k).collect();
                Self::cycle_opt(&mut self.repo_filter, &choices);
                self.detail_scroll = 0;
                self.recompute_analytics();
                self.clamp_selection();
            }
            KeyCode::Char('a') => {
                let choices = self.agent_choices();
                Self::cycle_opt(&mut self.agent_filter, &choices);
                self.recompute_analytics();
                self.clamp_selection();
            }
            KeyCode::Char('s') => {
                self.surface_filter = self.surface_filter.next();
                self.recompute_analytics();
                self.clamp_selection();
            }
            KeyCode::Char('m') => {
                self.hist_metric = self.hist_metric.toggle();
            }
            KeyCode::Char('d') if self.tab == Tab::Reuse => {
                let choices = self.detector_choices();
                Self::cycle_opt(&mut self.detector_filter, &choices);
                self.detail_scroll = 0;
                self.clamp_selection();
            }
            KeyCode::Char('g') if self.tab == Tab::Memories => {
                self.include_global = !self.include_global;
                self.clamp_selection();
            }
            KeyCode::Char('/') => {
                self.tab = Tab::Memories;
                self.search_mode = true;
            }
            KeyCode::Char('c') => {
                self.repo_filter = None;
                self.agent_filter = None;
                self.surface_filter = SurfaceFilter::All;
                self.detector_filter = None;
                self.include_global = true;
                self.mem_search.clear();
                self.recompute_analytics();
                self.clamp_selection();
            }
            KeyCode::Char('r') => {
                self.status_text = "refreshing...".to_string();
                return KeyAction::Refresh;
            }
            _ => {}
        }
        KeyAction::None
    }

    fn switch_tab(&mut self, next: Tab) {
        self.tab = next;
        self.detail_scroll = 0;
        self.clamp_selection();
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.current_list_len();
        if len == 0 {
            return;
        }
        let idx = self.tab.index();
        let cur = self.selected[idx] as isize;
        self.selected[idx] = (cur + delta).clamp(0, len.saturating_sub(1) as isize) as usize;
        self.detail_scroll = 0;
    }
}
