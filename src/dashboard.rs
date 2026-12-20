//! Interactive terminal telemetry, replay, memory, and health dashboard.

pub mod data;
pub mod tui;

use crate::error::Result;
pub use tui::i18n::Lang;
pub use tui::palette::ThemeMode;
pub use tui::DashboardOpts;

pub fn run_dashboard(opts: &DashboardOpts<'_>) -> Result<()> {
    if opts.recap {
        let out = tui::recap_print::render_recap_text(
            opts.root,
            opts.local,
            opts.no_color,
            opts.lang,
            opts.theme,
            None,
        )?;
        use std::io::Write;
        let mut stdout = std::io::stdout().lock();
        if let Err(e) = stdout
            .write_all(out.as_bytes())
            .and_then(|()| stdout.flush())
        {
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                return Err(crate::error::EgError::Internal(format!(
                    "stdout write failed: {e}"
                )));
            }
        }
        return Ok(());
    }
    tui::run_tui(opts)
}
