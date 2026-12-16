//! Memories tab: KPI cards, search + scope filters, notes table, and note detail pane.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Wrap};
use ratatui::Frame;

use super::super::state::AppState;
use super::{
    boxed, fmt_num, render_kpis, render_table, truncate, KpiCard, KpiTone, TableSpec, Theme,
};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let mem = &state.snapshot.memories;
    let notes = state.filtered_notes();
    let count_kind = |k: &str| notes.iter().filter(|n| n.kind == k).count();
    let directive_count = count_kind("directive");
    let recalled = notes.iter().filter(|n| n.recall_count > 0).count();
    let cold = notes.len().saturating_sub(recalled);
    let recall_pct = if notes.is_empty() {
        0.0
    } else {
        100.0 * recalled as f64 / notes.len() as f64
    };

    let cards = [
        KpiCard {
            label: "Notes Shown",
            value: fmt_num(notes.len()),
            sub: format!("directives {directive_count}"),
            tone: KpiTone::Normal,
            sub_style: None,
        },
        KpiCard {
            label: "Recall Utilization",
            value: format!("{recall_pct:.1}%"),
            sub: format!("recalled {recalled} | cold {cold}"),
            tone: if recalled > 0 {
                KpiTone::Accent
            } else {
                KpiTone::Normal
            },
            sub_style: None,
        },
        KpiCard {
            label: "Kind Mix",
            value: format!("d:{} g:{}", count_kind("decision"), count_kind("gotcha")),
            sub: format!(
                "conv:{} fact:{}",
                count_kind("convention"),
                count_kind("fact")
            ),
            tone: KpiTone::Normal,
            sub_style: None,
        },
        KpiCard {
            label: "Store Health",
            value: if !mem.errors.is_empty() {
                "degraded"
            } else {
                "ok"
            }
            .to_string(),
            sub: format!("{} errors (total {})", mem.errors.len(), mem.notes.len()),
            tone: if !mem.errors.is_empty() {
                KpiTone::Err
            } else {
                KpiTone::Accent
            },
            sub_style: None,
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
        let idx = state.selected[3].min(notes.len() - 1);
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
    let now = crate::db::unix_now();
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
                let age_days = now.saturating_sub(n.created_at).max(0) / 86_400;
                let age = if age_days == 0 {
                    "today".to_string()
                } else {
                    format!("{age_days}d")
                };
                Row::new([
                    Cell::from(truncate(&n.key, 26)),
                    Cell::from(n.kind.as_str()),
                    Cell::from(truncate(&n.store, 12)),
                    Cell::from(format!("r{}", n.rev)),
                    Cell::from(age),
                    Cell::from(fmt_num(n.recall_count)),
                ])
            })
            .collect()
    };

    let selected = (!notes.is_empty()).then(|| state.selected[3].min(notes.len() - 1));
    render_table(
        frame,
        area,
        TableSpec {
            title: "Memory Notes",
            headers: &["Key", "Kind", "Store", "Rev", "Age", "Recalls"],
            rows,
            widths: [
                Constraint::Min(16),
                Constraint::Length(10),
                Constraint::Length(8),
                Constraint::Length(14),
                Constraint::Length(6),
                Constraint::Length(8),
            ],
            selected,
        },
        theme,
    );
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
