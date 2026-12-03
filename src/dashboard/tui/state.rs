//! Interactive TUI state, filters, and keyboard navigation.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::dashboard::data::types::{
    DashboardSnapshot, MemoryNoteRow, PrewriteSearchRow, RecentQueryRow, RepoAggRow,
    ReuseCandidateRow,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Reuse,
    Memories,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Overview, Tab::Reuse, Tab::Memories];

    pub fn index(self) -> usize {
        match self {
            Tab::Overview => 0,
            Tab::Reuse => 1,
            Tab::Memories => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tab::Overview => "1 Overview",
            Tab::Reuse => "2 Reuse",
            Tab::Memories => "3 Memories",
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
    pub repo_filter: Option<String>,
    pub detector_filter: Option<String>,
    pub include_global: bool,
    pub mem_search: String,
    pub search_mode: bool,
    pub detail_open: bool,
    pub no_color: bool,
    pub status_text: String,
    pub error_banner: Option<String>,
    pub snapshot: DashboardSnapshot,
    pub selected: [usize; 3],
    pub detail_scroll: u16,
}

impl AppState {
    pub fn new(is_global: bool, no_color: bool) -> Self {
        Self {
            tab: Tab::Overview,
            is_global,
            repo_filter: None,
            detector_filter: None,
            include_global: true,
            mem_search: String::new(),
            search_mode: false,
            detail_open: false,
            no_color,
            status_text: "loading...".to_string(),
            error_banner: None,
            snapshot: DashboardSnapshot::default(),
            selected: [0, 0, 0],
            detail_scroll: 0,
        }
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

    pub fn active_repo_label(&self) -> String {
        match &self.repo_filter {
            None => "All repositories".to_string(),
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
        let mut rows: Vec<_> = self
            .snapshot
            .summary
            .repo_aggs
            .iter()
            .filter(|(k, _)| self.repo_filter.as_ref().is_none_or(|rf| rf == *k))
            .collect();
        rows.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));
        rows
    }

    pub fn filtered_recent_queries(&self) -> Vec<&RecentQueryRow> {
        self.snapshot
            .summary
            .recent_graph_queries
            .iter()
            .filter(|q| {
                self.repo_filter
                    .as_ref()
                    .is_none_or(|rf| &q.repo == rf || q.repo_main.as_ref() == Some(rf))
            })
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
            Tab::Overview => self.filtered_repos().len(),
            Tab::Reuse => self.filtered_candidates().len(),
            Tab::Memories => self.filtered_notes().len(),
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
            KeyCode::Char('1') => self.switch_tab(Tab::Overview),
            KeyCode::Char('2') => self.switch_tab(Tab::Reuse),
            KeyCode::Char('3') => self.switch_tab(Tab::Memories),
            KeyCode::Tab => self.switch_tab(self.tab.next()),
            KeyCode::BackTab => self.switch_tab(self.tab.prev()),
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::Enter | KeyCode::Char(' ') if self.tab == Tab::Memories => {
                self.detail_open = !self.detail_open;
                self.detail_scroll = 0;
            }
            KeyCode::PageDown => self.detail_scroll = self.detail_scroll.saturating_add(4),
            KeyCode::PageUp => self.detail_scroll = self.detail_scroll.saturating_sub(4),
            KeyCode::Char('f') => {
                let choices: Vec<String> =
                    self.repo_choices().into_iter().map(|(k, _)| k).collect();
                Self::cycle_opt(&mut self.repo_filter, &choices);
                self.detail_scroll = 0;
                self.clamp_selection();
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
                self.detector_filter = None;
                self.include_global = true;
                self.mem_search.clear();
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
