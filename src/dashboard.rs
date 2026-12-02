//! Interactive terminal telemetry, anti-reinvention, and memory dashboard.

pub mod data;
pub mod tui;

use std::path::Path;

use crate::error::Result;

pub fn run_dashboard(
    root: Option<&Path>,
    local: bool,
    refresh_ms: u64,
    no_color: bool,
) -> Result<()> {
    tui::run_tui(root, local, refresh_ms, no_color)
}
