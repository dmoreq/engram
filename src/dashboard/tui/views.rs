//! Shared TUI chrome (theme, formatters, header, KPI cards, table helper, footer) and view dispatch.

pub mod arch;
pub mod efficiency;
pub mod memories;
pub mod pulse;
pub mod reuse;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

pub(crate) use crate::journal::format_number_with_commas as fmt_num;

use super::state::{AppState, Tab};

pub const ASCII_BORDERS: border::Set<'static> = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub no_color: bool,
}

impl Theme {
    pub fn resolve(no_color: bool) -> Self {
        Self { no_color }
    }

    pub fn border(&self) -> Style {
        if self.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::DarkGray)
        }
    }

    pub fn muted(&self) -> Style {
        if self.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::Gray)
        }
    }

    pub fn accent(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        }
    }

    pub fn warn(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        }
    }

    pub fn err(&self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
        }
    }

    pub fn selected_row(&self) -> Style {
        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    }
}

pub fn fmt_pct(v: Option<f64>) -> String {
    v.map_or_else(|| "-".to_string(), |n| format!("{n:.1}%"))
}

pub fn fmt_ms(v: Option<f64>) -> String {
    v.map_or_else(|| "-".to_string(), |n| format!("{n:.1}"))
}

pub fn truncate(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
    if max >= 3 {
        out.push_str("...");
    }
    out
}

pub struct KpiCard<'a> {
    pub label: &'a str,
    pub value: String,
    pub sub: String,
    pub tone: KpiTone,
    pub sub_style: Option<Style>,
}

#[derive(Clone, Copy)]
pub enum KpiTone {
    Normal,
    Accent,
    Warn,
    Err,
}

pub fn render(frame: &mut Frame, state: &AppState) {
    let theme = Theme::resolve(state.no_color);
    let area = frame.area();
    frame.render_widget(Block::default(), area);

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
        Tab::Pulse => pulse::render(frame, chunks[2], state, &theme),
        Tab::Efficiency => efficiency::render(frame, chunks[2], state, &theme),
        Tab::Reuse => reuse::render(frame, chunks[2], state, &theme),
        Tab::Memories => memories::render(frame, chunks[2], state, &theme),
        Tab::Arch => arch::render(frame, chunks[2], state, &theme),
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
        Span::styled(format!("[{mode}] "), theme.muted()),
    ];
    for tab in Tab::ALL {
        let style = if tab == state.tab {
            theme.accent().add_modifier(Modifier::UNDERLINED)
        } else {
            theme.muted()
        };
        spans.push(Span::styled(format!(" {} ", tab.label()), style));
        spans.push(Span::raw(" "));
    }
    let agent = state.agent_filter.as_deref().unwrap_or("All");
    spans.push(Span::styled(
        format!(
            "| win: {} | repo: {} | agent: {agent} | surf: {} | {} ",
            state.window.label(),
            state.active_repo_label(),
            state.surface_filter.label(),
            state.status_text
        ),
        theme.muted(),
    ));

    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(boxed("", theme)),
        area,
    );
}

fn render_banner(frame: &mut Frame, area: Rect, msg: &str, theme: &Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(ASCII_BORDERS)
        .border_style(theme.err());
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
            Tab::Pulse => "  [m] metric",
            Tab::Efficiency => "",
            Tab::Reuse => "  [d] detector",
            Tab::Memories => "  [Enter] detail  [/] search  [g] global",
            Tab::Arch => "  [Enter] detail",
        };
        format!(
            " [1-5/Tab] view  [t] win({})  [f] repo  [a] agent  [s] surf  [j/k] row{extra}  [c] clear  [r] refresh  [q] quit",
            state.window.label()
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
            KpiTone::Normal => Style::default().add_modifier(Modifier::BOLD),
            KpiTone::Accent => theme.accent(),
            KpiTone::Warn => theme.warn(),
            KpiTone::Err => theme.err(),
        };
        let sub_style = card.sub_style.unwrap_or_else(|| theme.muted());
        let lines = vec![
            Line::from(Span::styled(card.label, theme.muted())),
            Line::from(Span::styled(card.value.as_str(), val_style)),
            Line::from(Span::styled(card.sub.as_str(), sub_style)),
        ];
        frame.render_widget(Paragraph::new(lines).block(boxed("", theme)), *rect);
    }
}

pub struct TableSpec<'a, I> {
    pub title: &'a str,
    pub headers: &'a [&'a str],
    pub rows: Vec<Row<'a>>,
    pub widths: I,
    pub selected: Option<usize>,
}

pub fn render_table<'a, I>(frame: &mut Frame, area: Rect, spec: TableSpec<'a, I>, theme: &Theme)
where
    I: IntoIterator<Item = Constraint>,
{
    let TableSpec {
        title,
        headers,
        rows,
        widths,
        selected,
    } = spec;
    let header = Row::new(headers.iter().copied()).style(theme.muted());
    let table = Table::new(rows, widths)
        .header(header)
        .block(boxed(title, theme));
    if let Some(sel) = selected {
        let mut ts = TableState::default();
        ts.select(Some(sel));
        frame.render_stateful_widget(
            table.row_highlight_style(theme.selected_row()),
            area,
            &mut ts,
        );
    } else {
        frame.render_widget(table, area);
    }
}

pub fn boxed<'a>(title: &'a str, theme: &Theme) -> Block<'a> {
    let mut b = Block::default()
        .borders(Borders::ALL)
        .border_set(ASCII_BORDERS)
        .border_style(theme.border());
    if !title.is_empty() {
        b = b.title(Span::styled(format!(" {title} "), theme.accent()));
    }
    b
}
