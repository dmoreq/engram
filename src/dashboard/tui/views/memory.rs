//! Screen 3: Memory ("Which notes actually helped?")
//! Top-5 most recalled bars, written-this-week recall check, lost anchors, and 7-day note timeline drawer.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::dashboard::tui::charts::{fmt_hhmm, render_bar};
use crate::dashboard::tui::glyphs::Glyphs;
use crate::dashboard::tui::palette::Palette;
use crate::dashboard::tui::state::{AppState, Screen};
use crate::dashboard::tui::views::{boxed, right_aligned_line, truncate};

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, pal: &Palette, glyphs: &Glyphs) {
    let mem = &state.story.memory;
    let w = area.width as usize;
    let inner_w = w.saturating_sub(4);

    let drawer_h = if state.memory_drawer_open && state.selected_memory_key().is_some() {
        4
    } else {
        0
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(drawer_h)])
        .split(area);

    let headline = state.lang.memory_headline(
        mem.total_notes,
        mem.recalled_7d,
        mem.unused_count,
        mem.lost_anchors.len(),
    );
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  {}", truncate(&headline, inner_w)),
            pal.strong(),
        )),
        Line::from(""),
    ];

    let sel = state.selected[Screen::Memory.index()];
    let mut sel_line = 0usize;
    let mut flat = 0usize;

    // Section 1: Most recalled
    if !mem.most_recalled.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.memory_most_recalled()),
            pal.strong(),
        )));
        let bar_w = 24.min(w.saturating_sub(62)).max(8);
        for row in &mem.most_recalled {
            let is_sel = flat == sel;
            let mut spans = vec![
                Span::styled(
                    format!("  {:<36} ", truncate(&row.key, 36)),
                    if is_sel { pal.strong() } else { pal.text() },
                ),
                Span::styled(format!("{:<10} ", truncate(&row.kind, 10)), pal.muted()),
            ];
            spans.extend(render_bar(row.ratio, bar_w, glyphs, pal.ok(), pal.subtle()));
            spans.push(Span::styled(
                format!("  {:>2}× · {} sess", row.recalls, row.sessions),
                pal.muted(),
            ));
            let mut l = Line::from(spans);
            if is_sel {
                sel_line = lines.len();
                l = l.patch_style(pal.row_sel());
            }
            lines.push(l);
            flat += 1;
        }
        lines.push(Line::from(""));
    }

    // Section 2: Written this week
    if !mem.written_this_week.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.memory_written_week()),
            pal.strong(),
        )));
        for row in &mem.written_this_week {
            let is_sel = flat == sel;
            let (glyph, gstyle) = if row.recalls_after > 0 {
                (glyphs.ok, pal.ok())
            } else {
                (glyphs.neutral, pal.subtle())
            };
            let status = if row.recalls_after > 0 {
                match row.last_recall_ts {
                    Some(ts) => format!("recalled {}×, last {}", row.recalls_after, fmt_hhmm(ts)),
                    None => format!("recalled {}×", row.recalls_after),
                }
            } else {
                "unused".to_string()
            };
            let mut l = Line::from(vec![
                Span::styled(format!("  {glyph} "), gstyle),
                Span::styled(
                    format!("{:<38} ", truncate(&row.key, 38)),
                    if is_sel { pal.strong() } else { pal.text() },
                ),
                Span::styled(status, pal.muted()),
            ]);
            if is_sel {
                sel_line = lines.len();
                l = l.patch_style(pal.row_sel());
            }
            lines.push(l);
            flat += 1;
        }
        lines.push(Line::from(""));
    }

    // Section 3: Lost anchor (L)
    if !mem.lost_anchors.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(
                "  {}",
                state.lang.memory_lost_anchor(mem.lost_anchors.len())
            ),
            pal.strong(),
        )));
        for a in &mem.lost_anchors {
            let is_sel = flat == sel;
            let msg = state.lang.anchor_status_text(a.status, &a.ref_raw);
            let left = vec![
                Span::styled(format!("  {} ", glyphs.warn), pal.warn()),
                Span::styled(
                    format!("{:<34} ", truncate(&a.key, 34)),
                    if is_sel { pal.strong() } else { pal.text() },
                ),
                Span::styled(truncate(&msg, inner_w.saturating_sub(54)), pal.muted()),
            ];
            let right = vec![
                Span::styled(format!(" {} ", glyphs.enter), pal.key()),
                Span::styled(" fix  ", pal.muted()),
            ];
            let mut l = right_aligned_line(left, right, w);
            if is_sel {
                sel_line = lines.len();
                l = l.patch_style(pal.row_sel());
            }
            lines.push(l);
            flat += 1;
        }
    }

    if mem.total_notes == 0 {
        lines.push(Line::from(Span::styled(
            format!("  {}", state.lang.empty_session()),
            pal.muted(),
        )));
    }

    let scroll_y = sel_line.saturating_sub(chunks[0].height.saturating_sub(1) as usize) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((scroll_y, 0)), chunks[0]);

    if state.memory_drawer_open {
        if let Some(key) = state.selected_memory_key() {
            render_timeline_drawer(frame, chunks[1], &key, state, pal, glyphs);
        }
    }
}

fn render_timeline_drawer(
    frame: &mut Frame,
    area: Rect,
    key: &str,
    state: &AppState,
    pal: &Palette,
    glyphs: &Glyphs,
) {
    if let Some(anchor) = state
        .story
        .memory
        .lost_anchors
        .iter()
        .find(|a| a.key == key)
    {
        let title = format!("{key} · fix");
        let block = boxed(&title, pal, glyphs);
        let text = format!(
            " {} -> run: {}",
            state
                .lang
                .anchor_status_text(anchor.status, &anchor.ref_raw),
            anchor.fix_cmd
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate(&text, area.width.saturating_sub(3) as usize),
                pal.warn(),
            )))
            .block(block),
            area,
        );
        return;
    }

    let title = format!("{key} · 7d timeline");
    let block = boxed(&title, pal, glyphs);
    let mut header = String::from(" ");
    let mut dots = String::from(" ");
    let mut footer = String::new();
    if let Some((daily, sess, top_tool)) = state.story.memory.note_timelines.get(key) {
        for (day, count) in daily {
            let col_w = (*count).max(5) + 2;
            header.push_str(&format!("{day:<col_w$}"));
            let marks = glyphs.engram_call.repeat((*count).min(8));
            dots.push_str(&format!("{marks:<col_w$}"));
        }
        footer = format!("  via {top_tool} in {sess} sessions");
    }
    let lines = vec![
        Line::from(Span::styled(
            truncate(&header, area.width.saturating_sub(3) as usize),
            pal.subtle(),
        )),
        Line::from(vec![
            Span::styled(
                truncate(&dots, area.width.saturating_sub(28) as usize),
                pal.ok(),
            ),
            Span::styled(footer, pal.muted()),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines).block(block), area);
}
