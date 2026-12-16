//! Efficiency tab: outcome/surface funnel, tool efficiency matrix, agent scorecards, and recent feed.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::Span;
use ratatui::widgets::{Cell, Row};
use ratatui::Frame;

use super::super::charts::{ascii_bar, fmt_compact, render_outcome_funnel};
use super::super::state::AppState;
use super::{fmt_ms, fmt_num, fmt_pct, render_table, truncate, TableSpec, Theme};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Ratio(1, 2),
            Constraint::Ratio(1, 2),
        ])
        .split(area);

    render_outcome_funnel(frame, rows[0], &state.analytics.funnel, theme);
    render_tools_matrix(frame, rows[1], state, theme);

    let bot = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(rows[2]);
    render_agents(frame, bot[0], state, theme);
    render_recent(frame, bot[1], state, theme);
}

fn render_tools_matrix(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let sum = &state.analytics.summary;
    let mut tools: Vec<_> = sum.tool_aggs.iter().collect();
    tools.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));

    let total = sum.total_calls.max(1) as f64;
    let rows: Vec<Row> = if tools.is_empty() {
        vec![Row::new([Cell::from("No tool calls in window")])]
    } else {
        tools
            .iter()
            .map(|(name, t)| {
                let miss_style = if t.miss_rate_pct >= 40.0 {
                    theme.err()
                } else if t.miss_rate_pct >= 25.0 {
                    theme.warn()
                } else {
                    theme.muted()
                };
                let stale_style = if t.stale_rate_pct >= 20.0 {
                    theme.err()
                } else if t.stale_rate_pct >= 10.0 {
                    theme.warn()
                } else {
                    theme.muted()
                };
                Row::new([
                    Cell::from(truncate(name, 14)),
                    Cell::from(fmt_num(t.calls)),
                    Cell::from(ascii_bar(t.calls as f64 / total, 6)),
                    Cell::from(fmt_num(t.errors)),
                    Cell::from(Span::styled(fmt_pct(Some(t.miss_rate_pct)), miss_style)),
                    Cell::from(Span::styled(fmt_pct(Some(t.stale_rate_pct)), stale_style)),
                    Cell::from(fmt_ms(t.p50)),
                    Cell::from(fmt_ms(t.p95)),
                    Cell::from(fmt_compact(t.saved_tokens)),
                ])
            })
            .collect()
    };

    let selected = (!tools.is_empty()).then(|| state.selected[1].min(tools.len() - 1));
    render_table(
        frame,
        area,
        TableSpec {
            title: "Tool Efficiency Matrix",
            headers: &[
                "Tool", "Calls", "Share", "Err", "Miss%", "Stale%", "p50", "p95", "Saved",
            ],
            rows,
            widths: [
                Constraint::Min(12),
                Constraint::Length(6),
                Constraint::Length(8),
                Constraint::Length(4),
                Constraint::Length(6),
                Constraint::Length(6),
                Constraint::Length(6),
                Constraint::Length(6),
                Constraint::Length(7),
            ],
            selected,
        },
        theme,
    );
}

fn render_agents(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let mut agents: Vec<_> = state.analytics.summary.agent_aggs.iter().collect();
    agents.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));

    let rows: Vec<Row> = if agents.is_empty() {
        vec![Row::new([Cell::from("No agents in window")])]
    } else {
        agents
            .into_iter()
            .map(|(name, a)| {
                Row::new([
                    Cell::from(truncate(name, 14)),
                    Cell::from(fmt_num(a.calls)),
                    Cell::from(fmt_pct(Some(a.reliability_pct))),
                    Cell::from(fmt_pct(Some(a.miss_rate_pct))),
                    Cell::from(fmt_compact(a.saved_tokens)),
                ])
            })
            .collect()
    };

    render_table(
        frame,
        area,
        TableSpec {
            title: "Agent Scorecards",
            headers: &["Agent", "Calls", "Rel%", "Miss%", "Saved"],
            rows,
            widths: [
                Constraint::Min(10),
                Constraint::Length(6),
                Constraint::Length(6),
                Constraint::Length(6),
                Constraint::Length(7),
            ],
            selected: None,
        },
        theme,
    );
}

fn render_recent(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let recent = state.filtered_recent_queries();
    let rows: Vec<Row> = if recent.is_empty() {
        vec![Row::new([Cell::from("No recent graph queries")])]
    } else {
        recent
            .into_iter()
            .map(|q| {
                let repo_lbl = match &q.repo_main_name {
                    Some(main) => format!("{main}/{}", q.repo_name),
                    None => q.repo_name.clone(),
                };
                let (status, style) = if q.exit_code == 0 {
                    ("ok".to_string(), theme.accent())
                } else {
                    (format!("exit {}", q.exit_code), theme.err())
                };
                Row::new([
                    Cell::from(truncate(&q.tool, 10)),
                    Cell::from(truncate(&repo_lbl, 14)),
                    Cell::from(fmt_num(q.shown)),
                    Cell::from(fmt_ms(q.latency_ms)),
                    Cell::from(Span::styled(status, style)),
                ])
            })
            .collect()
    };

    render_table(
        frame,
        area,
        TableSpec {
            title: "Recent Graph Queries",
            headers: &["Tool", "Repo", "Shown", "ms", "Status"],
            rows,
            widths: [
                Constraint::Length(10),
                Constraint::Min(10),
                Constraint::Length(6),
                Constraint::Length(6),
                Constraint::Length(8),
            ],
            selected: None,
        },
        theme,
    );
}
