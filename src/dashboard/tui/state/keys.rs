//! Keyboard dispatch, drawer toggles, session stepping, and chapter jumping for Story TUI.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::dashboard::data::story::{HealthAction, StoryWindow};

use super::{AppState, KeyAction, Screen};

impl AppState {
    pub fn handle_key(&mut self, key: KeyEvent) -> KeyAction {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return KeyAction::Quit;
        }
        if self.search_mode {
            return self.handle_search_key(key);
        }
        if self.help_open {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q')
            ) {
                self.help_open = false;
            }
            return KeyAction::None;
        }
        match key.code {
            KeyCode::Char('q') => KeyAction::Quit,
            KeyCode::Char('?') => {
                self.help_open = !self.help_open;
                KeyAction::None
            }
            KeyCode::Char('1') => self.switch_screen(Screen::Recap),
            KeyCode::Char('2') => self.switch_screen(Screen::Replay),
            KeyCode::Char('3') => self.switch_screen(Screen::Memory),
            KeyCode::Char('4') => self.switch_screen(Screen::Health),
            KeyCode::Tab if self.screen == Screen::Recap => {
                self.wide_focus_feed = !self.wide_focus_feed;
                KeyAction::None
            }
            KeyCode::Left => self.step_session(-1),
            KeyCode::Right => self.step_session(1),
            KeyCode::Char('w') => {
                self.window = self.window.next();
                self.recompute_story();
                KeyAction::None
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.move_selection(1);
                self.replay_hint = None;
                KeyAction::None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.move_selection(-1);
                self.replay_hint = None;
                KeyAction::None
            }
            KeyCode::Char('n') if self.screen == Screen::Replay => {
                self.jump_chapter(1);
                KeyAction::None
            }
            KeyCode::Char('p') if self.screen == Screen::Replay => {
                self.jump_chapter(-1);
                KeyAction::None
            }
            KeyCode::Char('/') => {
                let act = self.switch_screen(Screen::Memory);
                self.search_mode = true;
                act
            }
            KeyCode::Char('g') if self.screen == Screen::Memory => {
                self.include_global = !self.include_global;
                self.recompute_story();
                KeyAction::None
            }
            KeyCode::Char('b') if matches!(self.screen, Screen::Recap | Screen::Health) => {
                if self.build_in_flight {
                    KeyAction::None
                } else {
                    self.build_in_flight = true;
                    self.status_text = "building...".to_string();
                    KeyAction::RunBuild
                }
            }
            KeyCode::Char('r') => {
                self.status_text = "refreshing...".to_string();
                KeyAction::Refresh
            }
            KeyCode::Enter => self.handle_enter(),
            KeyCode::Esc => self.handle_esc(),
            _ => KeyAction::None,
        }
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> KeyAction {
        match key.code {
            KeyCode::Esc | KeyCode::Enter => self.search_mode = false,
            KeyCode::Backspace => {
                self.mem_search.pop();
                self.recompute_story();
            }
            KeyCode::Char(c) => {
                self.mem_search.push(c);
                self.recompute_story();
            }
            _ => {}
        }
        KeyAction::None
    }

    fn switch_screen(&mut self, next: Screen) -> KeyAction {
        self.screen = next;
        self.replay_drawer_open = false;
        self.health_drawer = None;
        self.clamp_selection();
        if matches!(next, Screen::Memory | Screen::Health)
            && self.anchors.is_none()
            && !self.anchors_loading
        {
            self.anchors_loading = true;
            return KeyAction::LoadAnchors;
        }
        KeyAction::None
    }

    fn step_session(&mut self, delta: isize) -> KeyAction {
        if self.story.sessions.is_empty() {
            return KeyAction::None;
        }
        let max = self.story.sessions.len() - 1;
        let next = (self.session_idx as isize + delta).clamp(0, max as isize) as usize;
        self.session_idx = next;
        self.pinned_session_id = Some(self.story.sessions[next].id.clone());
        self.window = StoryWindow::Session;
        self.replay_drawer_open = false;
        self.recompute_story();
        KeyAction::None
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.current_list_len();
        if len == 0 {
            return;
        }
        let idx = self.screen.index();
        let cur = self.selected[idx] as isize;
        self.selected[idx] = (cur + delta).clamp(0, (len - 1) as isize) as usize;
    }

    fn jump_chapter(&mut self, delta: isize) {
        let chapters = &self.story.replay.chapters;
        if chapters.is_empty() {
            return;
        }
        let mut offsets = Vec::with_capacity(chapters.len());
        let mut acc = 0usize;
        for ch in chapters {
            offsets.push(acc);
            acc += ch.rows.len();
        }
        let cur = self.selected[Screen::Replay.index()];
        let ch_idx = offsets.iter().rposition(|&o| o <= cur).unwrap_or(0);
        let next = (ch_idx as isize + delta).clamp(0, (chapters.len() - 1) as isize) as usize;
        self.selected[Screen::Replay.index()] = offsets[next];
        self.replay_hint = None;
    }

    fn handle_enter(&mut self) -> KeyAction {
        match self.screen {
            Screen::Recap => {
                if !self.story.health.do_items.is_empty() {
                    self.selected[Screen::Health.index()] = self.selected[Screen::Recap.index()];
                    return self.switch_screen(Screen::Health);
                }
                self.switch_screen(Screen::Replay)
            }
            Screen::Replay => {
                self.replay_drawer_open = !self.replay_drawer_open;
                if self.replay_drawer_open {
                    if let Some(target) = self
                        .selected_replay_row()
                        .and_then(|r| r.target_hint.clone())
                    {
                        return KeyAction::LookupReplayHint { target };
                    }
                }
                KeyAction::None
            }
            Screen::Memory => {
                self.memory_drawer_open = !self.memory_drawer_open;
                KeyAction::None
            }
            Screen::Health => {
                let action = self.selected_health_item().map(|i| i.action.clone());
                match action {
                    Some(HealthAction::RunBuild) => {
                        if self.build_in_flight {
                            KeyAction::None
                        } else {
                            self.build_in_flight = true;
                            self.status_text = "building...".to_string();
                            KeyAction::RunBuild
                        }
                    }
                    Some(HealthAction::JumpReplayMiss { tool }) => {
                        self.replay_tool_filter = Some(tool);
                        let act = self.switch_screen(Screen::Replay);
                        self.recompute_story();
                        act
                    }
                    Some(HealthAction::JumpMemoryLost) => {
                        let act = self.switch_screen(Screen::Memory);
                        let base = self.story.memory.most_recalled.len()
                            + self.story.memory.written_this_week.len();
                        self.selected[Screen::Memory.index()] = base;
                        self.clamp_selection();
                        act
                    }
                    Some(HealthAction::OpenDrawer(detail)) => {
                        self.health_drawer = Some(detail);
                        KeyAction::None
                    }
                    _ => KeyAction::None,
                }
            }
        }
    }

    fn handle_esc(&mut self) -> KeyAction {
        if self.replay_drawer_open {
            self.replay_drawer_open = false;
        } else if self.memory_drawer_open {
            self.memory_drawer_open = false;
        } else if self.health_drawer.is_some() {
            self.health_drawer = None;
        } else if self.replay_tool_filter.is_some() {
            self.replay_tool_filter = None;
            self.recompute_story();
        } else if self.screen != Screen::Recap {
            return self.switch_screen(Screen::Recap);
        }
        KeyAction::None
    }
}
