//! Architecture Health tab (`5 Arch`): KPI strip, findings table, and detail drawer.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::Span;
use ratatui::widgets::{Cell, Paragraph, Row, Wrap};
use ratatui::Frame;

use super::super::state::AppState;
use super::{
    boxed, fmt_num, render_kpis, render_table, truncate, KpiCard, KpiTone, TableSpec, Theme,
};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let Some(arch) = &state.snapshot.arch else {
        let msg = Paragraph::new(Span::styled(
            " No local .engram/index.db found — run `eg build` in a repository to view architecture health.",
            theme.muted(),
        ))
        .block(boxed(" Architecture Health ", theme))
        .wrap(Wrap { trim: true });
        frame.render_widget(msg, area);
        return;
    };

    let cards = [
        KpiCard {
            label: "Subsystem Cycles",
            value: fmt_num(arch.cycle_count),
            sub: format!("{} prod files", fmt_num(arch.prod_files)),
            tone: if arch.cycle_count == 0 {
                KpiTone::Accent
            } else {
                KpiTone::Err
            },
            sub_style: None,
        },
        KpiCard {
            label: "Crossing Hotspots",
            value: fmt_num(arch.hotspot_count),
            sub: "max_cc * churn * deg".to_string(),
            tone: if arch.hotspot_count > 0 {
                KpiTone::Warn
            } else {
                KpiTone::Accent
            },
            sub_style: None,
        },
        KpiCard {
            label: "Hubs / Unstable",
            value: format!("{} / {}", arch.hub_count, arch.unstable_count),
            sub: "Ca+Ce coupling".to_string(),
            tone: if arch.unstable_count > 0 {
                KpiTone::Warn
            } else {
                KpiTone::Normal
            },
            sub_style: None,
        },
        KpiCard {
            label: "Slim Potential",
            value: format!("{} LOC", fmt_num(arch.potential_cut_loc.max(0) as usize)),
            sub: format!("{} candidates", fmt_num(arch.slim_count)),
            tone: KpiTone::Normal,
            sub_style: None,
        },
    ];

    let constraints = if state.detail_open {
        vec![
            Constraint::Length(5),
            Constraint::Min(8),
            Constraint::Length(7),
        ]
    } else {
        vec![Constraint::Length(5), Constraint::Min(10)]
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    render_kpis(frame, chunks[0], &cards, theme);

    let sel = state.selected[state.tab.index()];
    let rows: Vec<Row<'_>> = arch
        .rows
        .iter()
        .map(|r| {
            Row::new(vec![
                Cell::from(truncate(&r.category, 16)),
                Cell::from(truncate(&r.target, 38)),
                Cell::from(truncate(&r.metric, 18)),
                Cell::from(truncate(&r.summary, 36)),
            ])
        })
        .collect();
    render_table(
        frame,
        chunks[1],
        TableSpec {
            title: " Architectural Findings & Slimming Candidates ",
            headers: &["Kind", "Target", "Metric", "Summary"],
            widths: [
                Constraint::Length(17),
                Constraint::Percentage(38),
                Constraint::Length(19),
                Constraint::Percentage(34),
            ],
            rows,
            selected: Some(sel),
        },
        theme,
    );

    if state.detail_open {
        let detail = arch
            .rows
            .get(sel)
            .map(|r| format!("{}: {}\n{}", r.category, r.target, r.detail))
            .unwrap_or_else(|| "No row selected".to_string());
        let p = Paragraph::new(detail)
            .block(boxed(" Detail ", theme))
            .scroll((state.detail_scroll, 0))
            .wrap(Wrap { trim: false });
        frame.render_widget(p, chunks[2]);
    }
}
