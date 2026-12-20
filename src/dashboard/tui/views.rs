//! Story TUI chrome (wordmark, 4-tab bar, check chip, rules, footer, help overlay)
//! and dispatch to the four story screens.

pub mod health;
pub mod memory;
pub mod recap;
pub mod replay;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

use super::charts::{fmt_duration, fmt_num_thin};
use super::glyphs::Glyphs;
use super::palette::Palette;
use super::state::{AppState, Screen};

pub fn render(frame: &mut Frame, state: &AppState) {
    let pal = Palette::resolve(state.no_color, state.theme_mode);
    let glyphs = Glyphs::detect(state.ascii_only);
    let area = frame.area();
    if area.width < 20 || area.height < 6 {
        return;
    }

    let banner = active_banner(state);
    let banner_h = if banner.is_some() { 3 } else { 0 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(banner_h),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    render_header(frame, chunks[0], state, &pal, &glyphs);
    render_rule(frame, chunks[1], &pal, &glyphs);
    if let Some(msg) = banner {
        render_banner(frame, chunks[2], &msg, &pal, &glyphs);
    }

    match state.screen {
        Screen::Recap => recap::render(frame, chunks[3], state, &pal, &glyphs),
        Screen::Replay => replay::render(frame, chunks[3], state, &pal, &glyphs),
        Screen::Memory => memory::render(frame, chunks[3], state, &pal, &glyphs),
        Screen::Health => health::render(frame, chunks[3], state, &pal, &glyphs),
    }

    render_rule(frame, chunks[4], &pal, &glyphs);
    render_footer(frame, chunks[5], state, &pal, &glyphs);

    if state.help_open {
        render_help_overlay(frame, area, state, &pal, &glyphs);
    }
}

fn active_banner(state: &AppState) -> Option<String> {
    if let Some(err) = &state.error_banner {
        return Some(format!("ERROR: {err}"));
    }
    let mut errs = Vec::new();
    for e in &state.snapshot.reuse.summary.errors {
        errs.push(format!("[reuse/{}] {}: {}", e.stage, e.source, e.message));
    }
    for e in &state.snapshot.memories.errors {
        errs.push(format!("[mem/{}] {}: {}", e.stage, e.source, e.message));
    }
    (!errs.is_empty()).then(|| format!("DEGRADED: {}", errs.join(" | ")))
}

fn render_rule(frame: &mut Frame, area: Rect, pal: &Palette, glyphs: &Glyphs) {
    let line = glyphs.rule.repeat(area.width as usize);
    frame.render_widget(Paragraph::new(Span::styled(line, pal.rule())), area);
}

fn render_banner(frame: &mut Frame, area: Rect, msg: &str, pal: &Palette, glyphs: &Glyphs) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(glyphs.borders)
        .border_style(pal.danger());
    let p = Paragraph::new(Span::styled(msg.to_string(), pal.danger()))
        .block(block)
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}

fn render_header(frame: &mut Frame, area: Rect, state: &AppState, pal: &Palette, _glyphs: &Glyphs) {
    let compact = area.width < 100;
    let mut left_spans = vec![
        Span::raw(" "),
        Span::styled("e", pal.logo()),
        Span::styled("ngram", pal.strong()),
        Span::raw(if compact { "  " } else { "   " }),
    ];
    for screen in Screen::ALL {
        let i = screen.index();
        let label = state.lang.tab_label(i, compact);
        let text = if compact {
            format!(" {label} ")
        } else {
            format!(" {} {label} ", i + 1)
        };
        let style = if screen == state.screen {
            pal.tab_on()
        } else {
            pal.muted()
        };
        left_spans.push(Span::styled(text, style));
        left_spans.push(Span::raw(if compact { " " } else { "  " }));
    }

    let check_n = state.story.health.check_count;
    let chip = if check_n > 0 {
        if compact {
            format!("! {check_n}")
        } else {
            state.lang.chip_to_check(check_n)
        }
    } else {
        String::new()
    };

    let ctx_text = if compact {
        String::new()
    } else if let Some(s) = &state.story.recap.summary {
        let dur_secs = (s.end_ts - s.start_ts).max(0.0) as u64;
        let dur = fmt_duration(dur_secs, state.lang);
        if state.is_global && !s.repo_display.is_empty() {
            format!("{} · {} · {dur}", s.repo_display, s.agent)
        } else {
            format!("{} · {dur}", s.agent)
        }
    } else {
        String::new()
    };

    let left_w: usize = left_spans.iter().map(|s| s.width()).sum();
    let right_w = ctx_text.chars().count()
        + if !ctx_text.is_empty() && !chip.is_empty() {
            2
        } else {
            0
        }
        + chip.chars().count()
        + 1;
    let gap = (area.width as usize).saturating_sub(left_w + right_w);

    left_spans.push(Span::raw(" ".repeat(gap)));
    if !ctx_text.is_empty() && gap > 0 {
        left_spans.push(Span::styled(ctx_text, pal.muted()));
        if !chip.is_empty() {
            left_spans.push(Span::raw("  "));
        }
    }
    if !chip.is_empty() {
        left_spans.push(Span::styled(chip, pal.warn()));
    }
    frame.render_widget(Paragraph::new(Line::from(left_spans)), area);
}

fn render_footer(frame: &mut Frame, area: Rect, state: &AppState, pal: &Palette, _glyphs: &Glyphs) {
    let compact = area.width < 100;
    let left_text = if state.search_mode {
        format!(" / {}_", state.mem_search)
    } else if let Some(ticker) = state.active_ticker() {
        format!(" {ticker}")
    } else {
        let keys = match state.screen {
            Screen::Recap => state.lang.footer_keys_recap(compact),
            Screen::Replay => state.lang.footer_keys_replay(),
            Screen::Memory => state.lang.footer_keys_memory(),
            Screen::Health => state.lang.footer_keys_health(),
        };
        format!("  {keys}")
    };
    let left_style = if state.active_ticker().is_some() {
        pal.ok()
    } else {
        pal.subtle()
    };

    let syms = state
        .snapshot
        .engine
        .as_ref()
        .map(|e| e.symbols)
        .unwrap_or(0);
    let right_text = if compact {
        env!("CARGO_PKG_VERSION").to_string()
    } else if state.build_in_flight {
        "building...".to_string()
    } else {
        format!(
            "engram {} · {} symbols · {} ",
            env!("CARGO_PKG_VERSION"),
            fmt_num_thin(syms),
            state.lang.footer_live(state.paused)
        )
    };
    let gap = (area.width as usize)
        .saturating_sub(left_text.chars().count() + right_text.chars().count());
    let spans = vec![
        Span::styled(truncate(&left_text, area.width as usize), left_style),
        Span::raw(" ".repeat(gap)),
        Span::styled(right_text, pal.subtle()),
    ];
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_help_overlay(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    pal: &Palette,
    glyphs: &Glyphs,
) {
    let w = 62u16.min(area.width.saturating_sub(4));
    let h = 13u16.min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let rect = Rect::new(x, y, w, h);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .title(Span::styled(
            format!(" {} ", state.lang.help_title()),
            pal.strong(),
        ))
        .borders(Borders::ALL)
        .border_set(glyphs.borders)
        .border_style(pal.rule());
    let lines = vec![
        Line::from(Span::styled(
            " 1-4     Recap / Replay / Memory / Health",
            pal.text(),
        )),
        Line::from(Span::styled(" ← / →   Previous / next session", pal.text())),
        Line::from(Span::styled(
            " w       Window: session -> 1h -> 24h -> 7d",
            pal.text(),
        )),
        Line::from(Span::styled(" j / k   Move row selection", pal.text())),
        Line::from(Span::styled(
            " n / p   Replay: next / previous chapter",
            pal.text(),
        )),
        Line::from(Span::styled(
            " Enter   Open detail drawer / action",
            pal.text(),
        )),
        Line::from(Span::styled(
            " / , g   Memory: search / include global",
            pal.text(),
        )),
        Line::from(Span::styled(
            " b       Recap/Health: run eg build (.engram/ only)",
            pal.text(),
        )),
        Line::from(Span::styled(" r       Refresh now", pal.text())),
        Line::from(Span::styled(
            " Esc     Close drawer / back to Recap",
            pal.text(),
        )),
        Line::from(Span::styled(" q       Quit", pal.text())),
    ];
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}

pub fn boxed<'a>(title: &'a str, pal: &Palette, glyphs: &Glyphs) -> Block<'a> {
    let mut b = Block::default()
        .borders(Borders::ALL)
        .border_set(glyphs.borders)
        .border_style(pal.rule());
    if !title.is_empty() {
        b = b.title(Span::styled(format!(" {title} "), pal.strong()));
    }
    b
}

pub fn truncate(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn right_aligned_line(
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    width: usize,
) -> Line<'static> {
    let lw: usize = left.iter().map(|s| s.width()).sum();
    let rw: usize = right.iter().map(|s| s.width()).sum();
    let gap = width.saturating_sub(lw + rw).max(1);
    let mut spans = left;
    spans.push(Span::raw(" ".repeat(gap)));
    spans.extend(right);
    Line::from(spans)
}
