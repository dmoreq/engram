//! Memories tab: KPI cards, search + ref-status filters, notes table, and resolved_refs detail pane.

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
    let broken_mod = notes
        .iter()
        .filter(|n| n.ref_status == "broken" || n.ref_status == "modified")
        .count();

    let cards = [
        KpiCard {
            label: "Notes Shown",
            value: fmt_num(notes.len()),
            sub: format!("total {}", fmt_num(mem.notes.len())),
            tone: KpiTone::Normal,
        },
        KpiCard {
            label: "Broken / Modified",
            value: fmt_num(broken_mod),
            sub: format!("filter: {}", state.ref_filter.label()),
            tone: if broken_mod > 0 {
                KpiTone::Err
            } else {
                KpiTone::Accent
            },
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

    let constraints = if state.detail_open && !notes.is_empty() {
        vec![
            Constraint::Length(5),
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(11),
        ]
    } else {
        vec![
            Constraint::Length(5),
            Constraint::Length(3),
            Constraint::Min(8),
        ]
    };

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
        Span::raw("   "),
        Span::styled(
            format!("[s] ref_status: {}", state.ref_filter.label()),
            theme.accent(),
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
    let header = Row::new(["Key", "Kind", "Scope", "Ref", "Store", "Recalls"]).style(theme.muted());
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
                let ref_style = match n.ref_status.as_str() {
                    "broken" => theme.err(),
                    "modified" | "unverified" => theme.warn(),
                    "valid" => theme.accent(),
                    _ => theme.muted(),
                };
                Row::new([
                    Cell::from(truncate(&n.key, 28)),
                    Cell::from(n.kind.as_str()),
                    Cell::from(n.scope.as_str()),
                    Cell::from(Span::styled(n.ref_status.as_str(), ref_style)),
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
            Constraint::Length(11),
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
    for r in &n.resolved_refs {
        let st = match r.status.as_str() {
            "broken" => theme.err(),
            "modified" | "unverified" => theme.warn(),
            "valid" => theme.accent(),
            _ => theme.muted(),
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  [{}] ", r.status), st),
            Span::raw(format!("{} ({}) {}", r.raw_ref, r.kind, r.location)),
        ]));
    }
    let p = Paragraph::new(lines)
        .block(boxed("Note & Resolved Refs", theme))
        .scroll((scroll, 0))
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}
