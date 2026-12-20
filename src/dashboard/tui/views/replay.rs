//! Screen 2: Replay ("What happened, in order?")
//! Deterministic magenta chapter rails, interleaved host events, and boxed call detail drawer.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::dashboard::data::story::{ReplayRow, ReplayRowKind};
use crate::dashboard::tui::charts::{fmt_hhmm, fmt_ms_thin, fmt_tok_thin};
use crate::dashboard::tui::glyphs::Glyphs;
use crate::dashboard::tui::palette::Palette;
use crate::dashboard::tui::state::{AppState, Screen};
use crate::dashboard::tui::views::{boxed, right_aligned_line, truncate};
use crate::error::ExitClass;

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, pal: &Palette, glyphs: &Glyphs) {
    let replay = &state.story.replay;
    let w = area.width as usize;
    let inner_w = w.saturating_sub(4);

    if replay.chapters.is_empty() {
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

    let drawer_h = if state.replay_drawer_open { 5 } else { 0 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(drawer_h)])
        .split(area);

    let titles: Vec<String> = replay.chapters.iter().map(|c| c.title.clone()).collect();
    let headline = state.lang.replay_headline(replay.chapter_count, &titles);
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  {}", truncate(&headline, inner_w)),
            pal.strong(),
        )),
        Line::from(""),
    ];

    let sel = state.selected[Screen::Replay.index()];
    let mut sel_line = 0usize;
    let mut flat_idx = 0usize;
    let total_ch = replay.chapters.len();

    for (ci, ch) in replay.chapters.iter().enumerate() {
        let rail = if ci == 0 {
            glyphs.rail_top
        } else if ci + 1 == total_ch {
            glyphs.rail_end
        } else {
            glyphs.rail_mid
        };
        let label = state.lang.chapter_label(ch.index, &ch.title);
        let tok = if ch.saved_tokens > 0 {
            format!("{} call · {} tok", ch.calls, fmt_tok_thin(ch.saved_tokens))
        } else {
            format!("{} call", ch.calls)
        };
        let left = vec![
            Span::styled(format!("  {} ", fmt_hhmm(ch.start_ts)), pal.subtle()),
            Span::styled(format!("{rail} "), pal.chapter()),
            Span::styled(truncate(&label, inner_w.saturating_sub(32)), pal.strong()),
        ];
        let right = vec![Span::styled(format!("{tok}  "), pal.muted())];
        lines.push(right_aligned_line(left, right, w));

        for r in &ch.rows {
            let is_sel = flat_idx == sel;
            let mut row_line = render_row(r, pal, glyphs, w);
            if is_sel {
                sel_line = lines.len();
                row_line = row_line.patch_style(pal.row_sel());
            }
            lines.push(row_line);
            flat_idx += 1;
        }
    }

    let scroll_y = sel_line.saturating_sub(chunks[0].height.saturating_sub(1) as usize) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((scroll_y, 0)), chunks[0]);

    if state.replay_drawer_open {
        if let Some(row) = state.selected_replay_row() {
            render_drawer(frame, chunks[1], row, state, pal, glyphs);
        }
    }
}

fn render_row(r: &ReplayRow, pal: &Palette, glyphs: &Glyphs, width: usize) -> Line<'static> {
    let rail = Span::styled(format!("         {}  ", glyphs.rail_vert), pal.chapter());
    match r.kind {
        ReplayRowKind::HostDiscover { second_look } => {
            let glyph = if second_look {
                glyphs.second_look
            } else {
                glyphs.neutral
            };
            let gstyle = if second_look {
                pal.warn()
            } else {
                pal.subtle()
            };
            let left = vec![
                rail,
                Span::styled(format!("{} ", fmt_hhmm(r.ts)), pal.subtle()),
                Span::styled(format!("{glyph} "), gstyle),
                Span::styled(format!("{} {}", r.tool, r.arg), pal.text()),
            ];
            let right = if second_look {
                vec![Span::styled("second look  ", pal.warn())]
            } else {
                Vec::new()
            };
            right_aligned_line(left, right, width)
        }
        ReplayRowKind::HostEdit { count } => {
            let suffix = if count > 1 {
                format!(" ×{count}")
            } else {
                String::new()
            };
            Line::from(vec![
                rail,
                Span::styled(format!("{} ", fmt_hhmm(r.ts)), pal.subtle()),
                Span::styled(format!("{} ", glyphs.edit), pal.subtle()),
                Span::styled(
                    format!(
                        "edit {}{suffix}",
                        truncate(&r.arg, width.saturating_sub(26))
                    ),
                    pal.subtle(),
                ),
            ])
        }
        ReplayRowKind::Call => {
            let (glyph, gstyle) = match r.exit_class {
                ExitClass::Ok => (glyphs.ok, pal.ok()),
                ExitClass::Empty | ExitClass::Error => (glyphs.error, pal.danger()),
                ExitClass::Ambiguous => (glyphs.warn, pal.warn()),
            };
            let lat = r.latency_ms.map(fmt_ms_thin).unwrap_or_default();
            let tok = if r.saved_tokens > 0 {
                fmt_tok_thin(r.saved_tokens)
            } else {
                String::new()
            };
            let left = vec![
                rail,
                Span::styled(format!("{} ", fmt_hhmm(r.ts)), pal.subtle()),
                Span::styled(format!("{glyph} "), gstyle),
                Span::styled(format!("{:<10} ", truncate(&r.tool, 10)), pal.strong()),
                Span::styled(format!("{:<26} ", truncate(&r.arg, 26)), pal.text()),
                Span::styled(
                    format!("{:<10} ", truncate(&r.result_text, 10)),
                    pal.muted(),
                ),
                Span::styled(format!("{lat:>7}"), pal.subtle()),
            ];
            let right = if tok.is_empty() {
                Vec::new()
            } else {
                vec![Span::styled(format!("{tok}  "), pal.ok())]
            };
            right_aligned_line(left, right, width)
        }
    }
}

fn render_drawer(
    frame: &mut Frame,
    area: Rect,
    row: &ReplayRow,
    state: &AppState,
    pal: &Palette,
    glyphs: &Glyphs,
) {
    let title = state.lang.replay_drawer_title(&fmt_hhmm(row.ts), &row.tool);
    let block = boxed(&title, pal, glyphs);
    let lat = row
        .latency_ms
        .map(fmt_ms_thin)
        .unwrap_or_else(|| "-".to_string());
    let line1 = format!(
        " args={}  exit {}  latency {}  freshness {}  src {} B -> out {} B",
        if row.arg.is_empty() { "-" } else { &row.arg },
        row.exit_code,
        lat,
        if row.freshness.is_empty() {
            "ok"
        } else {
            &row.freshness
        },
        row.src_bytes,
        row.output_bytes
    );
    let mut lines = vec![Line::from(Span::styled(
        truncate(&line1, area.width.saturating_sub(3) as usize),
        pal.text(),
    ))];
    if let Some(ref hint) = state.replay_hint {
        lines.push(Line::from(Span::styled(
            format!(" {}", truncate(hint, area.width.saturating_sub(4) as usize)),
            pal.warn(),
        )));
    }
    frame.render_widget(Paragraph::new(lines).block(block), area);
}
