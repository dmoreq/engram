//! Opt-in lazy index build: one synchronous [`crate::build::run_build`] when a
//! query finds no `.engram/index.db`. Gated by `EG_AUTO_BUILD` so a human shell
//! never writes state implicitly, and bounded by `EG_AUTO_BUILD_MAX_FILES` so a
//! pathological tree cannot turn a query into a long indexing job.
//!
//! Contract: the caller only invokes this after an [`EgError::NoIndex`] failure,
//! the attempt happens once per invocation, and every build failure is swallowed
//! (the original exit-1 answer stands). No daemon, no watcher, no hook: the
//! build is synchronous and makes no network access.

use std::path::Path;

use crate::error::Result;

/// Opt-in gate. Unset, `0`, empty, or any other value keeps today's behaviour.
const GATE_ENV: &str = "EG_AUTO_BUILD";

/// Upper bound on indexed files for a lazy build. Larger trees keep the
/// fast exit-1 answer instead of paying an unbounded indexing cost.
const CAP_ENV: &str = "EG_AUTO_BUILD_MAX_FILES";

const DEFAULT_FILE_CAP: usize = 50_000;

/// Parse-error-rate abort identical to the CLI default, so an auto-build cannot
/// publish an index a manual `eg build` would have rejected.
const MAX_PARSE_ERROR_RATE: f64 = 0.05;

fn gate_value(raw: Option<&str>) -> bool {
    matches!(raw, Some("1") | Some("true"))
}

fn cap_value(raw: Option<&str>) -> usize {
    raw.and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_FILE_CAP)
}

/// True when the process was started with the lazy-build gate enabled.
pub fn enabled() -> bool {
    gate_value(std::env::var(GATE_ENV).ok().as_deref())
}

fn file_cap() -> usize {
    cap_value(std::env::var(CAP_ENV).ok().as_deref())
}

/// Build the index for `root_arg` when it is missing, inside the size cap.
///
/// Returns `true` only when a fresh index is on disk and the caller should retry
/// its query. Every other outcome (gate off, root unresolved, tree too large,
/// lock busy, build failure) returns `false` without touching stdout/stderr.
pub fn build_if_missing(root_arg: Option<&Path>) -> bool {
    if !enabled() {
        return false;
    }
    let Ok(root) = crate::walk::discover_root(root_arg) else {
        return false;
    };
    // Cheap pre-check: a concurrent process may have published the index since
    // the failed query, and a present-but-skewed index must stay exit 5.
    if crate::db::db_path(&root).exists() {
        return false;
    }
    let Ok(stats) = crate::walk::walk(&root, &crate::walk::source_exts()) else {
        return false;
    };
    if stats.files.len() > file_cap() {
        return false;
    }
    let Ok(()) = build(&root) else {
        return false;
    };
    true
}

fn build(root: &Path) -> Result<()> {
    crate::build::run_build(Some(root), false, MAX_PARSE_ERROR_RATE)?;
    // The MCP process caches read-only connections; drop any entry stamped
    // before this build so the retry opens the new file.
    crate::db::evict_mcp_cache(Some(root));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_accepts_only_the_documented_values() {
        assert!(gate_value(Some("1")));
        assert!(gate_value(Some("true")));
        assert!(!gate_value(None));
        assert!(!gate_value(Some("0")));
        assert!(!gate_value(Some("yes")));
        assert!(!gate_value(Some("")));
    }

    #[test]
    fn cap_falls_back_on_absent_or_invalid_values() {
        assert_eq!(cap_value(None), DEFAULT_FILE_CAP);
        assert_eq!(cap_value(Some("10")), 10);
        assert_eq!(cap_value(Some(" 7 ")), 7);
        assert_eq!(cap_value(Some("0")), DEFAULT_FILE_CAP);
        assert_eq!(cap_value(Some("-3")), DEFAULT_FILE_CAP);
        assert_eq!(cap_value(Some("many")), DEFAULT_FILE_CAP);
    }
}
