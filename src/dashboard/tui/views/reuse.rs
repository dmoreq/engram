//! Reuse tab: anti-reinvention KPIs, detector pills, candidates, split snippets, and pre-write feed.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use super::super::state::AppState;
use super::super::theme::{fmt_ms, fmt_num, truncate, Theme};
use super::{boxed, render_kpis, KpiCard, KpiTone};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let sum = &state.snapshot.reuse.summary;
    let cands = state.filtered_candidates();
    let cards = [
        KpiCard {
            label: "Candidates",
            value: fmt_num(cands.len()),
            sub: format!(
                "corpus {} | resolved {}/{}",
                fmt_num(sum.total_candidates),
                sum.resolved_twins.resolved,
                sum.resolved_twins.surfaced
            ),
            tone: if cands.is_empty() {
                KpiTone::Accent
            } else {
                KpiTone::Warn
            },
        },
        KpiCard {
            label: "Preventable LOC",
            value: fmt_num(sum.preventable_loc.max(0) as usize),
            sub: format!("avg callers {:.1}", sum.avg_callers),
            tone: KpiTone::Normal,
        },
        KpiCard {
            label: "Pre-Write Searches",
            value: fmt_num(sum.prewrite_count),
            sub: format!("cache {}", if sum.cache_hit { "hit" } else { "scan" }),
            tone: KpiTone::Normal,
        },
        KpiCard {
            label: "Judge / Health",
            value: format!("{}/{} rev", sum.judge.reviewed, sum.judge.runs),
            sub: if sum.degraded {
                format!("degraded ({} err)", sum.errors.len())
            } else {
                format!("rejected {}", sum.judge.rejected)
            },
            tone: if sum.degraded {
                KpiTone::Err
            } else {
                KpiTone::Normal
            },
        },
    ];

    let body_constraints = if state.detail_open && !cands.is_empty() {
        vec![
            Constraint::Length(5),
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(12),
        ]
    } else {
        vec![
            Constraint::Length(5),
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(8),
        ]
    };

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(body_constraints)
        .split(area);

    render_kpis(frame, rows[0], &cards, theme);
    render_detector_bar(frame, rows[1], state, theme);
    render_candidates_table(frame, rows[2], state, &cands, theme);

    if state.detail_open && !cands.is_empty() {
        let idx = state.selected[1].min(cands.len() - 1);
        render_snippet_detail(frame, rows[3], cands[idx], state.detail_scroll, theme);
    } else {
        render_prewrite_table(frame, rows[3], state, theme);
    }
}

fn render_detector_bar(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let mut spans = vec![Span::styled(" Detectors: ", theme.muted())];
    let all_style = if state.detector_filter.is_none() {
        theme.accent()
    } else {
        theme.muted()
    };
    spans.push(Span::styled("[All] ", all_style));

    for (det, count) in &state.snapshot.reuse.summary.detector_counts {
        let active = state.detector_filter.as_deref() == Some(det.as_str());
        let style = if active {
            theme.accent()
        } else {
            theme.muted()
        };
        spans.push(Span::styled(format!("[{det}:{count}] "), style));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(boxed("", theme)),
        area,
    );
}

fn render_candidates_table(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    cands: &[&crate::dashboard::data::types::ReuseCandidateRow],
    theme: &Theme,
) {
    let header = Row::new([
        "Conf",
        "Det",
        "Symbol",
        "Canonical",
        "Overlap",
        "LOC",
        "Repo",
        "Surfaced",
    ])
    .style(theme.muted());

    let rows: Vec<Row> = if cands.is_empty() {
        let msg = if state.snapshot.reuse.candidates.is_empty() {
            "No duplicate candidates"
        } else {
            "No candidates match active filters (press c to clear)"
        };
        vec![Row::new([Cell::from(msg)])]
    } else {
        cands
            .iter()
            .map(|c| {
                let conf_style = match c.confidence.as_str() {
                    "high" => theme.err(),
                    "medium" => theme.warn(),
                    _ => theme.muted(),
                };
                let overlap = c
                    .overlap_pct
                    .map(|v| format!("{v}%"))
                    .unwrap_or_else(|| "-".to_string());
                Row::new([
                    Cell::from(Span::styled(c.confidence.as_str(), conf_style)),
                    Cell::from(c.detector.as_str()),
                    Cell::from(truncate(&c.symbol, 26)),
                    Cell::from(format!(
                        "{} [{}]",
                        truncate(&c.canonical, 22),
                        c.canonical_callers
                    )),
                    Cell::from(overlap),
                    Cell::from(c.loc_saving.to_string()),
                    Cell::from(truncate(&c.repo, 12)),
                    Cell::from(format!("{}x", c.reuse_count)),
                ])
            })
            .collect()
    };

    let table = Table::new(
        rows,
        [
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Ratio(1, 3),
            Constraint::Ratio(1, 3),
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Length(12),
            Constraint::Length(8),
        ],
    )
    .header(header)
    .row_highlight_style(theme.selected_row())
    .block(boxed("Duplicate & Anti-Reinvention Candidates", theme));

    let mut ts = TableState::default();
    if !cands.is_empty() {
        ts.select(Some(state.selected[1].min(cands.len() - 1)));
    }
    frame.render_stateful_widget(table, area, &mut ts);
}

fn render_snippet_detail(
    frame: &mut Frame,
    area: Rect,
    c: &crate::dashboard::data::types::ReuseCandidateRow,
    scroll: u16,
    theme: &Theme,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(area);

    let left_title = format!(
        "Candidate: {}:{}",
        truncate(&c.candidate_info.file, 28),
        c.candidate_info.line_start
    );
    let left_body = if c.candidate_snippet.is_empty() {
        format!("{}\n{}", c.prevention_narrative, c.shared_evidence)
    } else {
        format!("{}\n\n{}", c.shared_evidence, c.candidate_snippet)
    };
    let left = Paragraph::new(left_body)
        .block(boxed(&left_title, theme))
        .scroll((scroll, 0))
        .wrap(Wrap { trim: false });
    frame.render_widget(left, cols[0]);

    let right_title = format!(
        "Canonical: {}:{}",
        truncate(&c.canonical_info.file, 28),
        c.canonical_info.line_start
    );
    let right_body = if c.canonical_snippet.is_empty() {
        c.prevention_narrative.clone()
    } else {
        c.canonical_snippet.clone()
    };
    let right = Paragraph::new(right_body)
        .block(boxed(&right_title, theme))
        .scroll((scroll, 0))
        .wrap(Wrap { trim: false });
    frame.render_widget(right, cols[1]);
}

fn render_prewrite_table(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let pre = state.filtered_prewrite();
    let header = Row::new(["Tool", "Terms", "Repo", "Shown", "ms"]).style(theme.muted());
    let rows: Vec<Row> = if pre.is_empty() {
        vec![Row::new([Cell::from("No pre-write searches")])]
    } else {
        pre.into_iter()
            .map(|p| {
                Row::new([
                    Cell::from(p.tool.as_str()),
                    Cell::from(truncate(&p.terms, 36)),
                    Cell::from(truncate(&p.repo_name, 14)),
                    Cell::from(fmt_num(p.shown)),
                    Cell::from(fmt_ms(p.latency_ms)),
                ])
            })
            .collect()
    };

    let table = Table::new(
        rows,
        [
            Constraint::Length(8),
            Constraint::Min(20),
            Constraint::Length(14),
            Constraint::Length(6),
            Constraint::Length(7),
        ],
    )
    .header(header)
    .block(boxed("Recent Pre-Write Searches", theme));
    frame.render_widget(table, area);
}
