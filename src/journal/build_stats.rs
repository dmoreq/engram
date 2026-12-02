//! Build telemetry carried on the `build` usage line.
//!
//! The `build` object lets `eg usage` and `eg dashboard` evaluate each build shape against its own
//! latency budget instead of averaging a no-op rebuild with a full one. `mode`
//! is `"noop"` (nothing to do), `"delta"` (a cloned-database delta commit), or
//! `"full"` (whole-index replacement).

/// One build's delta shape and phase timings, in milliseconds.
#[derive(Debug, Clone, Copy)]
pub struct BuildJournalStats {
    pub mode: &'static str,
    /// Files re-extracted in this build (disk changes plus propagated files).
    pub delta_files: usize,
    /// Files pulled in by interface propagation or gap healing.
    pub propagated_files: usize,
    /// Files whose previous rows were carried forward untouched.
    pub carried_files: usize,
    pub walk_ms: f64,
    pub parse_ms: f64,
    pub resolve_ms: f64,
    pub db_ms: f64,
}

impl BuildJournalStats {
    /// Journal shape. Every numeric field is finite and non-negative: a clock
    /// that could not be read reports `0.0` rather than a JSON `null`.
    pub(crate) fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode,
            "delta_files": self.delta_files,
            "propagated_files": self.propagated_files,
            "carried_files": self.carried_files,
            "walk_ms": sane(self.walk_ms),
            "parse_ms": sane(self.parse_ms),
            "resolve_ms": sane(self.resolve_ms),
            "db_ms": sane(self.db_ms),
        })
    }
}

fn sane(value: f64) -> f64 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        0.0
    }
}
