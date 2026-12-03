//! Memories tab: KPI cards, search + scope filters, notes table, and note detail pane.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use super::super::state::AppState;
use super::super::theme::{fmt_num, truncate, Theme};
use super::{boxed, render_kpis, KpiCard, KpiTone};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let mem = &state.snapshot.memories;
    let notes = state.filtered_notes();

    let cards = [
        KpiCard {
            label: "Notes Shown",
            value: fmt_num(notes.len()),
            sub: format!("total {}", fmt_num(mem.notes.len())),
            tone: KpiTone::Normal,
        },
        KpiCard {
            label: "Store Health",
            value: if mem.degraded { "degraded" } else { "ok" }.to_string(),
            sub: format!("{} errors", mem.errors.len()),
            tone: if mem.degraded {
                KpiTone::Err
            } else {
                KpiTone::Accent
            },
        },
    ];

    let mut constraints = vec![
        Constraint::Length(5),
        Constraint::Length(3),
        Constraint::Min(6),
    ];
    if state.detail_open && !notes.is_empty() {
        constraints.push(Constraint::Length(11));
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    render_kpis(frame, rows[0], &cards, theme);
    render_filter_bar(frame, rows[1], state, theme);
    render_notes_table(frame, rows[2], state, &notes, theme);

    if state.detail_open && !notes.is_empty() {
        let idx = state.selected[2].min(notes.len() - 1);
        render_note_detail(frame, rows[3], notes[idx], state.detail_scroll, theme);
    }
}

fn render_filter_bar(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let search_lbl = if state.search_mode {
        format!("[/{}_]", state.mem_search)
    } else if state.mem_search.is_empty() {
        "[/] search...".to_string()
    } else {
        format!("[/{}]", state.mem_search)
    };
    let global_lbl = if state.include_global {
        "[g] global: ON"
    } else {
        "[g] global: OFF"
    };
    let spans = vec![
        Span::raw(" "),
        Span::styled(
            search_lbl,
            if state.search_mode {
                theme.accent()
            } else {
                theme.muted()
            },
        ),
        Span::raw("   "),
        Span::styled(
            global_lbl,
            if state.include_global {
                theme.accent()
            } else {
                theme.muted()
            },
        ),
    ];
    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(boxed("", theme)),
        area,
    );
}

fn render_notes_table(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    notes: &[&crate::dashboard::data::types::MemoryNoteRow],
    theme: &Theme,
) {
    let header = Row::new(["Key", "Kind", "Scope", "Store", "Recalls"]).style(theme.muted());
    let rows: Vec<Row> = if notes.is_empty() {
        let msg = if state.snapshot.memories.notes.is_empty() {
            "No memory notes recorded"
        } else {
            "No matching memory notes (press c to clear)"
        };
        vec![Row::new([Cell::from(msg)])]
    } else {
        notes
            .iter()
            .map(|n| {
                Row::new([
                    Cell::from(truncate(&n.key, 28)),
                    Cell::from(n.kind.as_str()),
                    Cell::from(n.scope.as_str()),
                    Cell::from(format!("{} r{}", truncate(&n.store, 12), n.rev)),
                    Cell::from(fmt_num(n.recall_count)),
                ])
            })
            .collect()
    };

    let table = Table::new(
        rows,
        [
            Constraint::Min(18),
            Constraint::Length(10),
            Constraint::Length(8),
            Constraint::Length(16),
            Constraint::Length(8),
        ],
    )
    .header(header)
    .row_highlight_style(theme.selected_row())
    .block(boxed("Memory Notes", theme));

    let mut ts = TableState::default();
    if !notes.is_empty() {
        ts.select(Some(state.selected[2].min(notes.len() - 1)));
    }
    frame.render_stateful_widget(table, area, &mut ts);
}

fn render_note_detail(
    frame: &mut Frame,
    area: Rect,
    n: &crate::dashboard::data::types::MemoryNoteRow,
    scroll: u16,
    theme: &Theme,
) {
    let mut lines = vec![
        Line::from(Span::styled(
            format!(
                "{} (rev {}, {}, {}, tags: {})",
                n.key,
                n.rev,
                n.kind,
                n.store,
                if n.tags.is_empty() {
                    "-".to_string()
                } else {
                    n.tags.join(" ")
                }
            ),
            theme.accent(),
        )),
        Line::from(n.body.clone()),
    ];
    if !n.refs.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("refs: {}", n.refs.join(" ")),
            theme.muted(),
        )));
    }
    let p = Paragraph::new(lines)
        .block(boxed("Note Detail", theme))
        .scroll((scroll, 0))
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}
