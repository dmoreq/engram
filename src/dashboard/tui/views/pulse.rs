//! Pulse tab: executive KPIs with period deltas, activity trend, pillar ROI, top repos, and anomalies.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::Span;
use ratatui::widgets::{Cell, Row};
use ratatui::Frame;

use super::super::charts::{ascii_bar, fmt_compact, fmt_delta, render_histogram};
use super::super::state::AppState;
use super::{
    fmt_ms, fmt_num, fmt_pct, render_kpis, render_table, truncate, KpiCard, KpiTone, TableSpec,
    Theme,
};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let a = &state.analytics;
    let cards = kpi_cards(state, theme);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Ratio(1, 2),
            Constraint::Ratio(1, 2),
        ])
        .split(area);

    render_kpis(frame, rows[0], &cards, theme);

    let mid = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(rows[1]);
    let bot = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(rows[2]);

    let hist_title = format!(
        "Activity Trend ({} {}) [m]",
        state.window.label(),
        state.hist_metric.label()
    );
    render_histogram(
        frame,
        mid[0],
        &hist_title,
        &a.buckets,
        state.hist_metric,
        theme,
    );
    render_pillars(frame, mid[1], state, theme);
    render_repos(frame, bot[0], state, theme);
    render_anomalies(frame, bot[1], state, theme);
}

fn kpi_cards<'a>(state: &AppState, theme: &Theme) -> [KpiCard<'a>; 5] {
    let a = &state.analytics;
    let s = &a.summary;
    let d = &a.deltas;

    let rel_tone = if s.reliability_pct < 90.0 {
        KpiTone::Err
    } else if s.reliability_pct < 98.0 {
        KpiTone::Warn
    } else {
        KpiTone::Accent
    };
    let fresh_pct = 100.0 - s.stale_rate_pct;
    let fresh_tone = if s.stale_rate_pct >= 20.0 {
        KpiTone::Err
    } else if s.stale_rate_pct >= 10.0 {
        KpiTone::Warn
    } else {
        KpiTone::Accent
    };

    let (calls_sub, calls_style) = fmt_delta(&d.calls, false, false, "", theme);
    let (rel_sub, rel_style) = fmt_delta(&d.reliability_pp, true, false, "", theme);
    let (p95_sub, p95_style) = if s.p95_ms.is_none() {
        ("-".to_string(), theme.muted())
    } else {
        fmt_delta(&d.p95_ms, false, true, "ms", theme)
    };
    let (tok_sub, tok_style) = fmt_delta(&d.saved_tokens, false, false, "", theme);
    let (stale_sub, stale_style) = fmt_delta(&d.stale_pp, true, true, "", theme);

    [
        KpiCard {
            label: "Total Calls",
            value: fmt_num(s.total_calls),
            sub: format!("{calls_sub} | err {}", s.error_count),
            tone: if s.error_count > 0 {
                KpiTone::Warn
            } else {
                KpiTone::Normal
            },
            sub_style: Some(calls_style),
        },
        KpiCard {
            label: "Reliability",
            value: fmt_pct(Some(s.reliability_pct)),
            sub: rel_sub,
            tone: rel_tone,
            sub_style: Some(rel_style),
        },
        KpiCard {
            label: "Latency p50 / p95",
            value: format!("{} / {} ms", fmt_ms(s.p50_ms), fmt_ms(s.p95_ms)),
            sub: p95_sub,
            tone: KpiTone::Normal,
            sub_style: Some(p95_style),
        },
        KpiCard {
            label: "Est. Saved Tokens",
            value: fmt_compact(s.saved_tokens),
            sub: format!("~${:.2} ({tok_sub})", s.saved_dollars),
            tone: KpiTone::Accent,
            sub_style: Some(tok_style),
        },
        KpiCard {
            label: "Index Freshness",
            value: fmt_pct(Some(fresh_pct)),
            sub: format!("stale {} | {stale_sub}", s.stale_count),
            tone: fresh_tone,
            sub_style: Some(stale_style),
        },
    ]
}

fn render_pillars(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let pillars = &state.analytics.pillars;
    let rows: Vec<Row> = if pillars.is_empty() {
        vec![Row::new([Cell::from("No token savings in window")])]
    } else {
        pillars
            .iter()
            .take(6)
            .map(|p| {
                Row::new([
                    Cell::from(p.pillar),
                    Cell::from(fmt_num(p.calls)),
                    Cell::from(fmt_compact(p.saved_tokens)),
                    Cell::from(format!("{:>4.1}%", p.share_pct)),
                    Cell::from(ascii_bar(p.share_pct / 100.0, 8)),
                    Cell::from(format!("${:.2}", p.dollars)),
                ])
            })
            .collect()
    };

    render_table(
        frame,
        area,
        TableSpec {
            title: "Pillar Token ROI",
            headers: &["Pillar", "Calls", "Tokens", "Share", "Dist", "Est.$"],
            rows,
            widths: [
                Constraint::Length(8),
                Constraint::Length(6),
                Constraint::Length(8),
                Constraint::Length(6),
                Constraint::Length(10),
                Constraint::Min(6),
            ],
            selected: None,
        },
        theme,
    );
}

fn render_repos(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let repos = state.filtered_repos();
    let sel_idx = state.selected[0];

    let rows: Vec<Row> = if repos.is_empty() {
        vec![Row::new([Cell::from("No repositories in window")])]
    } else {
        repos
            .iter()
            .map(|(_, r)| {
                Row::new([
                    Cell::from(truncate(&r.display, 14)),
                    Cell::from(fmt_num(r.calls)),
                    Cell::from(ascii_bar(r.share_pct / 100.0, 6)),
                    Cell::from(fmt_pct(Some(r.reliability_pct))),
                    Cell::from(fmt_pct(Some(r.stale_rate_pct))),
                    Cell::from(fmt_compact(r.saved_tokens)),
                ])
            })
            .collect()
    };

    let selected = (!repos.is_empty()).then(|| sel_idx.min(repos.len() - 1));
    render_table(
        frame,
        area,
        TableSpec {
            title: "Repositories",
            headers: &["Repo", "Calls", "Share", "Rel%", "Stale%", "Saved"],
            rows,
            widths: [
                Constraint::Min(10),
                Constraint::Length(6),
                Constraint::Length(8),
                Constraint::Length(6),
                Constraint::Length(6),
                Constraint::Length(7),
            ],
            selected,
        },
        theme,
    );
}

fn render_anomalies(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    let anomalies = &state.analytics.anomalies;
    let rows: Vec<Row> = if anomalies.is_empty() {
        vec![Row::new([
            Cell::from(Span::styled("OK", theme.accent())),
            Cell::from("All healthy - 0 threshold breaches"),
            Cell::from("-"),
        ])]
    } else {
        anomalies
            .iter()
            .map(|a| {
                let style = if a.severity == "ERR" {
                    theme.err()
                } else {
                    theme.warn()
                };
                Row::new([
                    Cell::from(Span::styled(a.severity, style)),
                    Cell::from(truncate(&a.signal, 28)),
                    Cell::from(truncate(&a.action, 22)),
                ])
            })
            .collect()
    };

    render_table(
        frame,
        area,
        TableSpec {
            title: "Anomalies & Recommended Actions",
            headers: &["Sev", "Signal", "Action"],
            rows,
            widths: [
                Constraint::Length(5),
                Constraint::Ratio(3, 5),
                Constraint::Ratio(2, 5),
            ],
            selected: None,
        },
        theme,
    );
}
