//! Shared TUI chrome (header, KPI cards, error banner, footer) and view dispatch.

pub mod memories;
pub mod overview;
pub mod reuse;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use super::state::{AppState, Tab};
use super::theme::{Theme, ASCII_BORDERS};

pub struct KpiCard<'a> {
    pub label: &'a str,
    pub value: String,
    pub sub: String,
    pub tone: KpiTone,
}

#[derive(Clone, Copy)]
pub enum KpiTone {
    Normal,
    Accent,
    Warn,
    Err,
}

pub fn render(frame: &mut Frame, state: &AppState) {
    let theme = Theme::resolve(state.dark, state.no_color);
    let area = frame.area();
    frame.render_widget(Block::default().style(theme.base()), area);

    let banner_msg = active_banner(state);
    let banner_h = if banner_msg.is_some() { 3 } else { 0 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(banner_h),
            Constraint::Min(8),
            Constraint::Length(2),
        ])
        .split(area);

    render_header(frame, chunks[0], state, &theme);
    if let Some(msg) = banner_msg {
        render_banner(frame, chunks[1], &msg, &theme);
    }

    match state.tab {
        Tab::Overview => overview::render(frame, chunks[2], state, &theme),
        Tab::Reuse => reuse::render(frame, chunks[2], state, &theme),
        Tab::Memories => memories::render(frame, chunks[2], state, &theme),
    }

    render_footer(frame, chunks[3], state, &theme);
}

fn active_banner(state: &AppState) -> Option<String> {
    if let Some(err) = &state.error_banner {
        return Some(format!("ERROR: {err}"));
    }
    let mut errs = Vec::new();
    for e in &state.snapshot.reuse.summary.errors {
        errs.push(format!("[reuse/{}] {}: {}", e.stage, e.source, e.message));
    }
    for e in &state.snapshot.memories.errors {
        errs.push(format!("[mem/{}] {}: {}", e.stage, e.source, e.message));
    }
    if errs.is_empty() {
        None
    } else {
        Some(format!("DEGRADED: {}", errs.join(" | ")))
    }
}

fn render_header(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let mode = if state.is_global { "global" } else { "local" };
    let mut spans = vec![
        Span::styled(" engram ", theme.accent()),
        Span::styled(
            format!("[{} | {mode}] ", state.snapshot.summary.window),
            theme.muted(),
        ),
    ];
    for tab in Tab::ALL {
        let active = tab == state.tab;
        let style = if active {
            theme.accent().add_modifier(Modifier::UNDERLINED)
        } else {
            theme.muted()
        };
        spans.push(Span::styled(format!(" {} ", tab.label()), style));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(
        format!(
            "| repo: {} | {} | {} ",
            state.active_repo_label(),
            if state.dark { "dark" } else { "light" },
            state.status_text
        ),
        theme.muted(),
    ));

    let block = boxed("", theme);
    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

fn render_banner(frame: &mut Frame, area: Rect, msg: &str, theme: &Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(ASCII_BORDERS)
        .border_style(theme.err())
        .style(theme.surface());
    let p = Paragraph::new(Span::styled(msg.to_string(), theme.err()))
        .block(block)
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}

fn render_footer(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let text = if state.search_mode {
        format!(
            " search: {}_   [Enter/Esc] done  [Backspace] erase",
            state.mem_search
        )
    } else {
        let extra = match state.tab {
            Tab::Overview => " [Enter] worktrees",
            Tab::Reuse => " [Enter] snippets  [d] detector",
            Tab::Memories => " [Enter] refs  [/] search  [g] global  [s] ref-status",
        };
        format!(
            " [1/2/3/Tab] view  [j/k] row{extra}  [f] repo  [c] clear  [r] refresh  [t] theme  [q] quit"
        )
    };
    frame.render_widget(Paragraph::new(Span::styled(text, theme.muted())), area);
}

pub fn render_kpis(frame: &mut Frame, area: Rect, cards: &[KpiCard<'_>], theme: &Theme) {
    if cards.is_empty() {
        return;
    }
    let constraints: Vec<Constraint> = cards
        .iter()
        .map(|_| Constraint::Ratio(1, cards.len() as u32))
        .collect();
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(constraints)
        .split(area);

    for (rect, card) in cols.iter().zip(cards.iter()) {
        let val_style = match card.tone {
            KpiTone::Normal => theme.surface().add_modifier(Modifier::BOLD),
            KpiTone::Accent => theme.accent(),
            KpiTone::Warn => theme.warn(),
            KpiTone::Err => theme.err(),
        };
        let lines = vec![
            Line::from(Span::styled(card.label, theme.muted())),
            Line::from(Span::styled(card.value.as_str(), val_style)),
            Line::from(Span::styled(card.sub.as_str(), theme.muted())),
        ];
        frame.render_widget(Paragraph::new(lines).block(boxed("", theme)), *rect);
    }
}

pub fn boxed<'a>(title: &'a str, theme: &Theme) -> Block<'a> {
    let mut b = Block::default()
        .borders(Borders::ALL)
        .border_set(ASCII_BORDERS)
        .border_style(theme.border())
        .style(theme.surface());
    if !title.is_empty() {
        b = b.title(Span::styled(format!(" {title} "), theme.accent()));
    }
    b
}
