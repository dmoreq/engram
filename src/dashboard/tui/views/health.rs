//! Screen 4: Health ("What should I do next?")
//! Priority-sorted Do / Could do / Fine queue with inline Arch/Reuse/Diagnostic drawers.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::dashboard::data::story::{HealthDetail, HealthItem};
use crate::dashboard::tui::charts::{fmt_ms_thin, render_bar};
use crate::dashboard::tui::glyphs::Glyphs;
use crate::dashboard::tui::palette::Palette;
use crate::dashboard::tui::state::{AppState, Screen};
use crate::dashboard::tui::views::{boxed, right_aligned_line, truncate};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, pal: &Palette, glyphs: &Glyphs) {
    let h = &state.story.health;
    let w = area.width as usize;
    let inner_w = w.saturating_sub(4);

    let drawer_h = if state.health_drawer.is_some() { 9 } else { 0 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(drawer_h)])
        .split(area);

    let headline = state
        .lang
        .health_headline(h.do_items.len(), h.could_do_items.len());
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  {}", truncate(&headline, inner_w)),
            pal.strong(),
        )),
        Line::from(""),
    ];

    let sel = state.selected[Screen::Health.index()];
    let mut num = 1usize;
    let mut flat = 0usize;
    let mut sel_line = 0usize;

    if !h.do_items.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.health_do()),
            pal.strong(),
        )));
        for item in &h.do_items {
            if flat == sel {
                sel_line = lines.len();
            }
            push_health_item(&mut lines, num, item, flat == sel, w, pal, glyphs);
            num += 1;
            flat += 1;
        }
        lines.push(Line::from(""));
    }

    if !h.could_do_items.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.health_could_do()),
            pal.strong(),
        )));
        for item in &h.could_do_items {
            if flat == sel {
                sel_line = lines.len();
            }
            push_health_item(&mut lines, num, item, flat == sel, w, pal, glyphs);
            num += 1;
            flat += 1;
        }
        lines.push(Line::from(""));
    }

    // Fine summary row
    lines.push(Line::from(Span::styled(
        format!("  {}", state.lang.health_fine()),
        pal.strong(),
    )));
    let p95 = h
        .fine_p95_ms
        .map(fmt_ms_thin)
        .unwrap_or_else(|| "-".to_string());
    let mem_mb = h.fine_memory_db_bytes as f64 / (1024.0 * 1024.0);
    let cap_mb = (h.fine_memory_db_cap_bytes / (1024 * 1024)).max(1);
    let fine_line = Line::from(vec![
        Span::styled(format!("  {} ", glyphs.ok), pal.ok()),
        Span::styled(
            format!("reliability {:.1}%", h.fine_reliability_pct),
            pal.text(),
        ),
        Span::raw("      "),
        Span::styled(format!("{} ", glyphs.ok), pal.ok()),
        Span::styled(format!("p95 {p95}"), pal.text()),
        Span::raw("      "),
        Span::styled(format!("{} ", glyphs.ok), pal.ok()),
        Span::styled(
            format!("{} schema errors", h.fine_schema_errors),
            pal.text(),
        ),
        Span::raw("      "),
        Span::styled(format!("{} ", glyphs.ok), pal.ok()),
        Span::styled(
            format!("memory.db {mem_mb:.1} MB / {cap_mb} MB"),
            pal.text(),
        ),
    ]);
    lines.push(fine_line);

    let scroll_y = sel_line.saturating_sub(chunks[0].height.saturating_sub(1) as usize) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((scroll_y, 0)), chunks[0]);

    if let Some(ref detail) = state.health_drawer {
        render_drawer(frame, chunks[1], detail, pal, glyphs);
    }
}

fn push_health_item(
    lines: &mut Vec<Line<'static>>,
    num: usize,
    item: &HealthItem,
    selected: bool,
    width: usize,
    pal: &Palette,
    glyphs: &Glyphs,
) {
    let (glyph, gstyle) = if item.is_error {
        (glyphs.error, pal.danger())
    } else if item.is_warn {
        (glyphs.warn, pal.warn())
    } else {
        (glyphs.neutral, pal.muted())
    };
    let mut left = vec![
        Span::styled(format!("  {num} "), pal.subtle()),
        Span::styled(format!("{glyph} "), gstyle),
        Span::styled(
            truncate(&item.text, width.saturating_sub(28)),
            if selected { pal.strong() } else { pal.text() },
        ),
    ];
    if let Some(ref langs) = item.embed_progress {
        left.push(Span::raw("  "));
        for (lang, emb, elig) in langs.iter().take(2) {
            let ratio = (*emb as f64) / (*elig as f64).max(1.0);
            let pct = (ratio * 100.0).round() as usize;
            left.push(Span::styled(format!("{lang} "), pal.muted()));
            left.extend(render_bar(ratio, 14, glyphs, pal.ok(), pal.subtle()));
            left.push(Span::styled(format!(" {pct}%   "), pal.muted()));
        }
    }
    let right = if item.action_key.is_empty() {
        Vec::new()
    } else {
        vec![
            Span::styled(format!(" {} ", item.action_key), pal.key()),
            Span::styled(format!(" {}  ", item.action_label), pal.muted()),
        ]
    };
    let mut line = right_aligned_line(left, right, width);
    if selected {
        line = line.patch_style(pal.row_sel());
    }
    lines.push(line);

    if let Some(ref sub) = item.sub {
        lines.push(Line::from(Span::styled(
            format!("        {}", truncate(sub, width.saturating_sub(10))),
            pal.subtle(),
        )));
    }
}

fn render_drawer(
    frame: &mut Frame,
    area: Rect,
    detail: &HealthDetail,
    pal: &Palette,
    glyphs: &Glyphs,
) {
    let inner_w = area.width.saturating_sub(4) as usize;
    let (title, lines) = match detail {
        HealthDetail::Arch(rows) => (
            "Architecture findings".to_string(),
            rows.iter()
                .take(7)
                .map(|r| {
                    Line::from(Span::styled(
                        truncate(
                            &format!(
                                " {} {:<24} {}  {}",
                                r.category, r.target, r.metric, r.summary
                            ),
                            inner_w,
                        ),
                        pal.text(),
                    ))
                })
                .collect::<Vec<_>>(),
        ),
        HealthDetail::Reuse(cands) => (
            "Reuse candidates (overlap >= 80%)".to_string(),
            cands
                .iter()
                .take(7)
                .map(|c| {
                    Line::from(Span::styled(
                        truncate(
                            &format!(
                                " {} -> {} ({}% overlap, ~{}L)",
                                c.symbol,
                                c.canonical,
                                c.overlap_pct.unwrap_or(0),
                                c.loc_saving
                            ),
                            inner_w,
                        ),
                        pal.text(),
                    ))
                })
                .collect::<Vec<_>>(),
        ),
        HealthDetail::Diagnostic { title, lines } => (
            title.clone(),
            lines
                .iter()
                .take(7)
                .map(|l| {
                    Line::from(Span::styled(
                        format!(" {}", truncate(l, inner_w)),
                        pal.text(),
                    ))
                })
                .collect::<Vec<_>>(),
        ),
    };
    let block = boxed(&title, pal, glyphs);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}
