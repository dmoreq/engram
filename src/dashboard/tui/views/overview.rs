//! Overview tab: 5 KPI cards and 4 operational telemetry tables.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::Span;
use ratatui::widgets::{Cell, Row};
use ratatui::Frame;

use super::super::state::AppState;
use super::{
    fmt_ms, fmt_num, fmt_pct, render_kpis, render_table, truncate, KpiCard, KpiTone, Theme,
};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let s = &state.snapshot.summary;
    let rel_tone = if s.reliability_pct < 90.0 {
        KpiTone::Err
    } else if s.reliability_pct < 98.0 {
        KpiTone::Warn
    } else {
        KpiTone::Accent
    };
    let cards = [
        KpiCard {
            label: "Total Calls",
            value: fmt_num(s.total_calls),
            sub: format!("err {}", fmt_num(s.error_count)),
            tone: if s.error_count > 0 {
                KpiTone::Warn
            } else {
                KpiTone::Normal
            },
        },
        KpiCard {
            label: "Reliability",
            value: fmt_pct(Some(s.reliability_pct)),
            sub: format!("graph {}", fmt_pct(Some(s.graph_reliability_pct))),
            tone: rel_tone,
        },
        KpiCard {
            label: "Latency p50 / p95",
            value: format!("{} / {} ms", fmt_ms(s.p50_ms), fmt_ms(s.p95_ms)),
            sub: format!("avg {} ms", fmt_ms(s.avg_ms)),
            tone: KpiTone::Normal,
        },
        KpiCard {
            label: "Est. Saved Tokens",
            value: fmt_num(s.saved_tokens),
            sub: format!(
                "~${:.2} (${:.2}-${:.2} cache)",
                s.saved_dollars, s.cache_weighted_dollars_low, s.cache_weighted_dollars_high
            ),
            tone: KpiTone::Accent,
        },
        KpiCard {
            label: "Session Recall",
            value: if s.session_count < 5 {
                format!("{}/{}", s.memory_session_count, s.session_count)
            } else {
                fmt_pct(Some(s.session_recall_pct))
            },
            sub: format!(
                "{}/{} sessions",
                fmt_num(s.memory_session_count),
                fmt_num(s.session_count)
            ),
            tone: KpiTone::Normal,
        },
    ];

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Ratio(1, 2),
            Constraint::Ratio(1, 2),
        ])
        .split(area);

    render_kpis(frame, rows[0], &cards, theme);

    let top = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(rows[1]);
    let bot = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(rows[2]);

    render_tools(frame, top[0], state, theme);
    render_repos_area(frame, top[1], state, theme);
    render_agents(frame, bot[0], state, theme);
    render_recent(frame, bot[1], state, theme);
}

fn render_tools(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let mut tools: Vec<_> = state.snapshot.summary.tool_aggs.iter().collect();
    tools.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));

    let rows: Vec<Row> = if tools.is_empty() {
        vec![Row::new([Cell::from("No tool calls recorded")])]
    } else {
        tools
            .into_iter()
            .map(|(name, t)| {
                Row::new([
                    Cell::from(truncate(name, 16)),
                    Cell::from(fmt_num(t.calls)),
                    Cell::from(fmt_num(t.errors)),
                    Cell::from(fmt_ms(t.p50)),
                    Cell::from(fmt_ms(t.p95)),
                    Cell::from(fmt_num(t.saved_tokens)),
                ])
            })
            .collect()
    };

    render_table(
        frame,
        area,
        "Tools",
        &["Tool", "Calls", "Err", "p50", "p95", "Saved"],
        rows,
        [
            Constraint::Min(12),
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(8),
        ],
        None,
        theme,
    );
}

fn render_repos_area(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let repos = state.filtered_repos();
    let sel_idx = state.selected[0];

    let rows: Vec<Row> = if repos.is_empty() {
        vec![Row::new([Cell::from("No repositories recorded")])]
    } else {
        repos
            .iter()
            .map(|(_, r)| {
                Row::new([
                    Cell::from(truncate(&r.display, 16)),
                    Cell::from(fmt_num(r.calls)),
                    Cell::from(fmt_pct(Some(r.reliability_pct))),
                    Cell::from(fmt_pct(r.search_hit_rate_pct)),
                    Cell::from(fmt_pct(r.memory_read_hit_rate_pct)),
                    Cell::from(fmt_num(r.saved_tokens)),
                ])
            })
            .collect()
    };

    let selected = (!repos.is_empty()).then(|| sel_idx.min(repos.len() - 1));
    render_table(
        frame,
        area,
        "Repositories",
        &["Repo", "Calls", "Rel%", "Hit%", "Mem%", "Saved"],
        rows,
        [
            Constraint::Min(12),
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(8),
        ],
        selected,
        theme,
    );
}

fn render_agents(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let mut agents: Vec<_> = state.snapshot.summary.agent_aggs.iter().collect();
    agents.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));

    let rows: Vec<Row> = if agents.is_empty() {
        vec![Row::new([Cell::from("No agents recorded")])]
    } else {
        agents
            .into_iter()
            .map(|(name, a)| {
                Row::new([
                    Cell::from(truncate(name, 16)),
                    Cell::from(fmt_num(a.calls)),
                    Cell::from(fmt_num(a.errors)),
                    Cell::from(fmt_pct(Some(a.reliability_pct))),
                    Cell::from(fmt_num(a.saved_tokens)),
                ])
            })
            .collect()
    };

    render_table(
        frame,
        area,
        "Agents",
        &["Agent", "Calls", "Err", "Rel%", "Saved"],
        rows,
        [
            Constraint::Min(12),
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Length(7),
            Constraint::Length(8),
        ],
        None,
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
                    Cell::from(truncate(&repo_lbl, 16)),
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
        "Recent Graph Queries",
        &["Tool", "Repo", "Shown", "ms", "Status"],
        rows,
        [
            Constraint::Length(10),
            Constraint::Min(10),
            Constraint::Length(6),
            Constraint::Length(7),
            Constraint::Length(8),
        ],
        None,
        theme,
    );
}
