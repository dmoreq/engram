//! Reuse tab: anti-reinvention KPIs, detector pills, candidates, and pre-write feed.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row};
use ratatui::Frame;

use super::super::state::AppState;
use super::{
    boxed, fmt_ms, fmt_num, render_kpis, render_table, truncate, KpiCard, KpiTone, TableSpec, Theme,
};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let sum = &state.snapshot.reuse.summary;
    let cands = state.filtered_candidates();
    let filtered_loc: i64 = cands.iter().map(|c| c.loc_saving).sum();
    let high = cands.iter().filter(|c| c.confidence == "high").count();
    let med = cands.iter().filter(|c| c.confidence == "medium").count();
    let prov_low = cands.len().saturating_sub(high + med);

    let resolved: usize = state
        .snapshot
        .entries
        .iter()
        .map(|e| e.resolved_candidates)
        .sum();
    let prewrite_sub = if resolved > 0 {
        format!(
            "cache {} | {} resolved",
            if sum.cache_hit { "hit" } else { "scan" },
            fmt_num(resolved)
        )
    } else {
        format!("cache {}", if sum.cache_hit { "hit" } else { "scan" })
    };

    let cards = [
        KpiCard {
            label: "Candidates",
            value: fmt_num(cands.len()),
            sub: format!("high {high} med {med} low {prov_low}"),
            tone: if high > 0 {
                KpiTone::Err
            } else if cands.is_empty() {
                KpiTone::Accent
            } else {
                KpiTone::Warn
            },
            sub_style: None,
        },
        KpiCard {
            label: "Preventable LOC",
            value: fmt_num(filtered_loc.max(0) as usize),
            sub: format!(
                "top-25 LOC | all {} | {:.1}x",
                fmt_num(sum.total_candidates),
                sum.avg_callers
            ),
            tone: KpiTone::Normal,
            sub_style: None,
        },
        KpiCard {
            label: "Pre-Write Searches",
            value: fmt_num(sum.prewrite_count),
            sub: prewrite_sub,
            tone: KpiTone::Normal,
            sub_style: None,
        },
        KpiCard {
            label: "Judge / Health",
            value: format!("{}/{} rev", sum.judge.reviewed, sum.judge.runs),
            sub: if !sum.errors.is_empty() {
                format!("degraded ({} err)", sum.errors.len())
            } else {
                format!(
                    "rejected {} ({} LOC)",
                    sum.judge.rejected, sum.judge.rejected_loc
                )
            },
            tone: if !sum.errors.is_empty() {
                KpiTone::Err
            } else {
                KpiTone::Normal
            },
            sub_style: None,
        },
    ];

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(8),
        ])
        .split(area);

    render_kpis(frame, rows[0], &cards, theme);
    render_detector_bar(frame, rows[1], state, theme);
    render_candidates_table(frame, rows[2], state, &cands, theme);
    render_prewrite_table(frame, rows[3], state, theme);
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

fn detector_cell(detector: &str) -> &str {
    match detector {
        "YAGNI-ORPHAN" => "YAGNI-ORPH",
        "YAGNI-SINGLE-IMPL" => "YAGNI-1IMP",
        other => other,
    }
}

fn render_candidates_table(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    cands: &[&crate::dashboard::data::types::ReuseCandidateRow],
    theme: &Theme,
) {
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
                    Cell::from(detector_cell(c.detector.as_str())),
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

    let selected = (!cands.is_empty()).then(|| state.selected[2].min(cands.len() - 1));
    render_table(
        frame,
        area,
        TableSpec {
            title: "Duplicate & Anti-Reinvention Candidates",
            headers: &[
                "Conf",
                "Det",
                "Symbol",
                "Canonical",
                "Overlap",
                "LOC",
                "Repo",
                "Surfaced",
            ],
            rows,
            widths: [
                Constraint::Length(7),
                Constraint::Length(10),
                Constraint::Ratio(1, 3),
                Constraint::Ratio(1, 3),
                Constraint::Length(7),
                Constraint::Length(5),
                Constraint::Length(12),
                Constraint::Length(8),
            ],
            selected,
        },
        theme,
    );
}

fn render_prewrite_table(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let pre = state.filtered_prewrite();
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

    render_table(
        frame,
        area,
        TableSpec {
            title: "Recent Pre-Write Searches",
            headers: &["Tool", "Terms", "Repo", "Shown", "ms"],
            rows,
            widths: [
                Constraint::Length(8),
                Constraint::Min(20),
                Constraint::Length(14),
                Constraint::Length(6),
                Constraint::Length(7),
            ],
            selected: None,
        },
        theme,
    );
}
