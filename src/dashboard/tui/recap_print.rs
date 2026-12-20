//! Non-interactive `eg dashboard --recap` printer.
//! Renders Screen 1 (Recap) via Ratatui `TestBackend` without alternate screen or raw mode.

use std::io::IsTerminal;
use std::path::Path;

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use crate::dashboard::data;
use crate::error::Result;

use super::i18n::Lang;
use super::palette::ThemeMode;
use super::resolve_dashboard_context;
use super::state::AppState;
use super::views;

/// Render the session recap once to stdout as plain text (no ANSI unless stdout is a TTY and `!no_color`).
pub fn render_recap_text(
    root: Option<&Path>,
    local: bool,
    no_color: bool,
    lang: Option<Lang>,
    theme_mode: ThemeMode,
    width_override: Option<u16>,
) -> Result<String> {
    let ctx = resolve_dashboard_context(root, local)?;
    let snap = data::collect_snapshot(ctx.root_path.as_deref(), &ctx.log_path, ctx.is_global);
    let resolved_lang = Lang::resolve(lang);
    let use_no_color = no_color || !std::io::stdout().is_terminal();

    let mut state = AppState::new(
        ctx.is_global,
        use_no_color,
        resolved_lang,
        theme_mode,
        false,
    );
    state.apply_snapshot(snap, "recap".to_string());

    let cols = width_override
        .or_else(|| {
            std::env::var("COLUMNS")
                .ok()
                .and_then(|v| v.parse::<u16>().ok())
        })
        .unwrap_or(100)
        .clamp(80, 200);
    let rows = if cols < 100 { 16 } else { 22 };

    let mut term = Terminal::new(TestBackend::new(cols, rows))
        .map_err(|e| crate::error::EgError::Internal(format!("recap render init failed: {e}")))?;
    term.draw(|f| views::render(f, &state))
        .map_err(|e| crate::error::EgError::Internal(format!("recap render failed: {e}")))?;

    let buf = term.backend().buffer();
    let mut lines = Vec::with_capacity(buf.area.height as usize);
    for y in 0..buf.area.height {
        let mut line = String::with_capacity(buf.area.width as usize);
        for x in 0..buf.area.width {
            line.push_str(buf[(x, y)].symbol());
        }
        lines.push(line.trim_end().to_string());
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    Ok(lines.join("\n") + "\n")
}
