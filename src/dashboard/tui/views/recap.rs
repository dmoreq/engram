//! Screen 1: Recap ("Was engram worth it this session?")
//! Responsive: compact (`< 100` cols), report A (`100..=159`), wide (`>= 160` with live feed + lanes).

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::dashboard::data::story::{Moment, MomentKind, RecapData};
use crate::dashboard::tui::charts::{
    fmt_hhmm, fmt_hhmmss, fmt_tok_thin, render_activity_lanes, render_bar, render_spark,
};
use crate::dashboard::tui::glyphs::Glyphs;
use crate::dashboard::tui::palette::Palette;
use crate::dashboard::tui::state::AppState;
use crate::dashboard::tui::views::{boxed, right_aligned_line, truncate};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, pal: &Palette, glyphs: &Glyphs) {
    let recap = &state.story.recap;
    if recap.empty {
        let lines = vec![
            Line::from(""),
            Line::from(Span::styled(
                format!("  {}", state.lang.empty_session()),
                pal.muted(),
            )),
        ];
        frame.render_widget(Paragraph::new(lines), area);
        return;
    }

    if area.width < 100 {
        render_compact(frame, area, state, recap, pal, glyphs);
    } else if area.width >= 160 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(100), Constraint::Length(54)])
            .split(area);
        render_report_a(frame, cols[0], state, recap, pal, glyphs, 18);
        render_wide_right(frame, cols[1], state, recap, pal, glyphs);
    } else {
        render_report_a(frame, area, state, recap, pal, glyphs, 26);
    }
}

fn render_compact(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    recap: &RecapData,
    pal: &Palette,
    glyphs: &Glyphs,
) {
    let w = area.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let Some(s) = &recap.summary else {
        return;
    };

    let (h1, h2) =
        state
            .lang
            .recap_headline(s, recap.second_looks.as_ref().map(|x| x.followed), glyphs);
    lines.push(Line::from(Span::styled(
        format!(" {}", truncate(&h1, w.saturating_sub(2))),
        pal.strong(),
    )));
    if !h2.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(" {}", truncate(&h2, w.saturating_sub(2))),
            pal.muted(),
        )));
    }
    lines.push(Line::from(""));

    let mut row = vec![Span::raw(" ")];
    row.extend(render_spark(&recap.spark, 22.min(w / 3), glyphs, pal));
    row.push(Span::raw("  "));
    let p_str = recap
        .pillars
        .iter()
        .map(|p| format!("{} {}%", p.pillar.label(), p.pct))
        .collect::<Vec<_>>()
        .join(" · ");
    row.push(Span::styled(p_str, pal.muted()));
    lines.push(Line::from(row));
    lines.push(Line::from(""));

    for m in recap.moments.iter().take(3) {
        lines.push(moment_line(m, state, pal, glyphs, w.saturating_sub(2)));
    }
    if !state.story.health.do_items.is_empty() {
        lines.push(Line::from(""));
        for item in state.story.health.do_items.iter().take(3) {
            let left = vec![
                Span::styled(format!(" {} ", glyphs.warn), pal.warn()),
                Span::styled(truncate(&item.text, w.saturating_sub(18)), pal.text()),
            ];
            let right = vec![
                Span::styled(format!("[{}]", item.action_key), pal.key()),
                Span::styled(format!(" {} ", item.action_label), pal.muted()),
            ];
            lines.push(right_aligned_line(left, right, w));
        }
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn render_report_a(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    recap: &RecapData,
    pal: &Palette,
    glyphs: &Glyphs,
    bar_w: usize,
) {
    let w = area.width as usize;
    let inner_w = w.saturating_sub(4);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let Some(s) = &recap.summary else {
        return;
    };

    // Blank row + 2-line headline + blank row
    lines.push(Line::from(""));
    let (h1, h2) =
        state
            .lang
            .recap_headline(s, recap.second_looks.as_ref().map(|x| x.followed), glyphs);
    lines.push(Line::from(Span::styled(
        format!("  {}", truncate(&h1, inner_w)),
        pal.strong(),
    )));
    if !h2.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", truncate(&h2, inner_w)),
            pal.muted(),
        )));
    }
    lines.push(Line::from(""));

    // Side-by-side: Cumulative savings (left) | Where savings came from (right)
    let left_col = (w / 2).max(34);
    let mut header_left = format!("  {}", state.lang.cumulative_title());
    if header_left.chars().count() < left_col {
        header_left.push_str(&" ".repeat(left_col - header_left.chars().count()));
    }
    lines.push(Line::from(vec![
        Span::styled(header_left, pal.strong()),
        Span::styled(state.lang.pillars_title(), pal.strong()),
    ]));

    let spark_w = (left_col.saturating_sub(14)).clamp(12, 28);
    let mut r0_spans = vec![Span::raw("  ")];
    r0_spans.extend(render_spark(&recap.spark, spark_w, glyphs, pal));
    let total_tok = format!("  {}", fmt_tok_thin(s.saved_tokens));
    r0_spans.push(Span::styled(total_tok, pal.ok()));
    pad_to_col(&mut r0_spans, left_col);
    if let Some(p0) = recap.pillars.first() {
        push_pillar_spans(
            &mut r0_spans,
            p0.pillar.label(),
            p0.pct,
            p0.tokens,
            bar_w,
            glyphs,
            pal,
        );
    }
    lines.push(Line::from(r0_spans));

    let t_start = fmt_hhmm(s.start_ts);
    let t_end = fmt_hhmm(s.end_ts);
    let axis_gap = spark_w.saturating_sub(t_start.len() + t_end.len()).max(1);
    let mut r1_spans = vec![Span::styled(
        format!("  {t_start}{}{t_end}", " ".repeat(axis_gap)),
        pal.subtle(),
    )];
    pad_to_col(&mut r1_spans, left_col);
    if let Some(p1) = recap.pillars.get(1) {
        push_pillar_spans(
            &mut r1_spans,
            p1.pillar.label(),
            p1.pct,
            p1.tokens,
            bar_w,
            glyphs,
            pal,
        );
    }
    lines.push(Line::from(r1_spans));

    let mut r2_spans = Vec::new();
    pad_to_col(&mut r2_spans, left_col);
    if let Some(p2) = recap.pillars.get(2) {
        push_pillar_spans(
            &mut r2_spans,
            p2.pillar.label(),
            p2.pct,
            p2.tokens,
            bar_w,
            glyphs,
            pal,
        );
    }
    lines.push(Line::from(r2_spans));
    lines.push(Line::from(""));

    // Notable moments (<= 3 rows)
    if !recap.moments.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.moments_title()),
            pal.strong(),
        )));
        for m in recap.moments.iter().take(3) {
            lines.push(moment_line(m, state, pal, glyphs, inner_w));
        }
        lines.push(Line::from(""));
    }

    // To check (N) — hidden at 0
    let checks = &state.story.health.do_items;
    if !checks.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.checks_title(checks.len())),
            pal.strong(),
        )));
        for (i, item) in checks.iter().take(3).enumerate() {
            let selected = i == state.selected[0];
            let left = vec![
                Span::styled(format!("  {} ", glyphs.warn), pal.warn()),
                Span::styled(
                    truncate(&item.text, inner_w.saturating_sub(24)),
                    if selected { pal.strong() } else { pal.text() },
                ),
            ];
            let right = vec![
                Span::styled(format!(" {} ", item.action_key), pal.key()),
                Span::styled(format!(" {}  ", item.action_label), pal.muted()),
            ];
            let mut l = right_aligned_line(left, right, w);
            if selected {
                l = l.patch_style(pal.row_sel());
            }
            lines.push(l);
        }
        lines.push(Line::from(""));
    }

    // Recent sessions row
    if !recap.recent_sessions.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.sessions_title()),
            pal.strong(),
        )));
        let mut s_spans = vec![Span::raw("  ")];
        for (idx, sess) in &recap.recent_sessions {
            let is_cur = *idx == state.story.session_idx;
            if is_cur {
                s_spans.push(Span::styled(
                    format!(
                        "{} {} · {}   ",
                        glyphs.engram_call,
                        fmt_hhmm(sess.start_ts),
                        state.lang.now_label()
                    ),
                    pal.ok(),
                ));
            } else {
                s_spans.push(Span::styled(
                    format!(
                        "{} {} · {} · {} call · {}   ",
                        glyphs.prev_session,
                        fmt_hhmm(sess.start_ts),
                        sess.agent,
                        sess.calls,
                        fmt_tok_thin(sess.saved_tokens)
                    ),
                    pal.muted(),
                ));
            }
        }
        lines.push(Line::from(s_spans));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn render_wide_right(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    recap: &RecapData,
    pal: &Palette,
    glyphs: &Glyphs,
) {
    let lanes_h = if recap.has_ledger { 5 } else { 3 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(16),
            Constraint::Length(1),
            Constraint::Length(lanes_h),
            Constraint::Min(0),
        ])
        .split(area);

    let feed_block = boxed(state.lang.feed_title(), pal, glyphs);
    let inner_w = chunks[1].width.saturating_sub(4) as usize;
    let mut feed_lines = Vec::new();
    for row in recap.feed.iter().take(14) {
        let (glyph, gstyle) = if row.is_host {
            if row.second_look {
                (glyphs.second_look, pal.warn())
            } else {
                (glyphs.neutral, pal.subtle())
            }
        } else if row.exit_code == 0 {
            (glyphs.ok, pal.ok())
        } else {
            (glyphs.error, pal.danger())
        };
        let tok = if row.saved_tokens > 0 {
            fmt_tok_thin(row.saved_tokens)
        } else if row.exit_code == 1 {
            "empty".to_string()
        } else {
            String::new()
        };
        let left = vec![
            Span::styled(format!("{} ", fmt_hhmmss(row.ts)), pal.subtle()),
            Span::styled(format!("{glyph} "), gstyle),
            Span::styled(format!("{:<10} ", truncate(&row.tool, 10)), pal.strong()),
            Span::styled(truncate(&row.arg, inner_w.saturating_sub(28)), pal.muted()),
        ];
        let right = vec![Span::styled(
            if row.second_look {
                "second look".to_string()
            } else {
                tok
            },
            if row.second_look {
                pal.warn()
            } else {
                pal.ok()
            },
        )];
        feed_lines.push(right_aligned_line(
            left,
            right,
            chunks[1].width.saturating_sub(2) as usize,
        ));
    }
    frame.render_widget(Paragraph::new(feed_lines).block(feed_block), chunks[1]);

    let lanes_block = boxed(state.lang.lanes_title(), pal, glyphs);
    let lane_lines = render_activity_lanes(
        &recap.lane_engram,
        &recap.lane_grep,
        &recap.lane_edit,
        recap.has_ledger,
        glyphs,
        pal,
    );
    frame.render_widget(Paragraph::new(lane_lines).block(lanes_block), chunks[3]);
}

fn moment_line(
    m: &Moment,
    state: &AppState,
    pal: &Palette,
    glyphs: &Glyphs,
    width: usize,
) -> Line<'static> {
    let (glyph, gstyle) = if m.is_warn {
        (glyphs.warn, pal.warn())
    } else {
        (glyphs.ok, pal.ok())
    };
    let head = match &m.kind {
        MomentKind::TopSaving { tool, target, .. } => {
            format!("{tool} \"{}\"", truncate(target, 22))
        }
        MomentKind::EmptyRun {
            tool,
            target,
            count,
        } => {
            format!("{tool} \"{}\" ×{count}", truncate(target, 18))
        }
        MomentKind::MemoryBeforeEdit { .. } => "mem_query".to_string(),
    };
    let desc = state.lang.moment_text(m);
    let tok = if m.saved_tokens > 0 {
        format!("{} tok", fmt_tok_thin(m.saved_tokens))
    } else {
        String::new()
    };
    let left = vec![
        Span::styled(format!("  {glyph} "), gstyle),
        Span::styled(format!("{}  ", fmt_hhmm(m.ts)), pal.subtle()),
        Span::styled(format!("{head:<28} "), pal.strong()),
        Span::styled(truncate(&desc, width.saturating_sub(48)), pal.text()),
    ];
    let right = if tok.is_empty() {
        Vec::new()
    } else {
        vec![Span::styled(format!("{tok}  "), pal.ok())]
    };
    right_aligned_line(left, right, width + 2)
}

fn pad_to_col(spans: &mut Vec<Span<'static>>, target_col: usize) {
    let cur: usize = spans.iter().map(|s| s.width()).sum();
    if cur < target_col {
        spans.push(Span::raw(" ".repeat(target_col - cur)));
    }
}

fn push_pillar_spans(
    spans: &mut Vec<Span<'static>>,
    label: &str,
    pct: u64,
    tokens: usize,
    bar_w: usize,
    glyphs: &Glyphs,
    pal: &Palette,
) {
    spans.push(Span::styled(format!("{label:<7} "), pal.text()));
    spans.extend(render_bar(
        pct as f64 / 100.0,
        bar_w,
        glyphs,
        pal.ok(),
        pal.subtle(),
    ));
    spans.push(Span::styled(format!(" {pct:>3}%  "), pal.text()));
    spans.push(Span::styled(
        format!("{:>5}", fmt_tok_thin(tokens)),
        pal.muted(),
    ));
}
