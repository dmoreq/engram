//! Opt-in index refresh for the service dispatcher: the commands that may be
//! repaired and the single retry after one incremental build.

use super::*;

use crate::cli::Cmd;

/// Commands whose answers come from the index and may be refreshed. `build`
/// and `doctor` must report or mutate on their own terms.
pub(super) fn refreshable(cmd: &Cmd) -> bool {
    !matches!(cmd, Cmd::Doctor { .. } | Cmd::Build { .. })
}

/// Commands that query `.engram/index.db` and should trigger the proactive TTL
/// staleness check before running.
pub(super) fn is_index_query(cmd: &Cmd) -> bool {
    match cmd {
        Cmd::Callers { .. }
        | Cmd::Callees { .. }
        | Cmd::Context { .. }
        | Cmd::Imports { .. }
        | Cmd::Impact { .. }
        | Cmd::Unresolved { .. }
        | Cmd::Symbols { .. }
        | Cmd::Reuse { .. }
        | Cmd::Search { .. }
        | Cmd::Arch { .. }
        | Cmd::Stats { .. } => true,
        Cmd::Build { .. }
        | Cmd::Doctor { .. }
        | Cmd::Usage { .. }
        | Cmd::Session { .. }
        | Cmd::Mem { .. }
        | Cmd::Mcp { .. }
        | Cmd::Dashboard { .. } => false,
    }
}

/// Run a fast incremental refresh before an index query when the last build
/// timestamp is older than `EG_AUTO_BUILD_TTL_SECS`.
pub(super) fn maybe_ttl_refresh(cmd: &Cmd, target: Option<&Path>) {
    if !is_index_query(cmd) {
        return;
    }
    let t0 = std::time::Instant::now();
    if crate::autobuild::refresh_if_expired(target) {
        let us = t0.elapsed().as_micros() as u64;
        crate::journal::set_autobuild(us, "ttl");
        crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
    }
}

/// One incremental build, then the same arm again. `None` when no refresh
/// happened (gate off, no index, build failed), so the caller keeps its answer.
pub(super) fn refresh_and_retry(
    cmd: &Cmd,
    root_arg: Option<&Path>,
    resolved_root: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Option<crate::error::Result<ArmOut>> {
    let target = resolved_root.or(root_arg);
    let t0 = std::time::Instant::now();
    if !crate::autobuild::refresh_if_stale(target) {
        return None;
    }
    let us = t0.elapsed().as_micros() as u64;
    crate::journal::set_autobuild(us, "stale");
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
    Some(run_with_judge(cmd, target, surface, judge))
}

#[derive(Clone, Copy)]
pub(super) enum IndexRepairKind {
    Missing,
    Skew,
    Corrupt,
}

/// Repair a missing, schema-skewed, or corrupt `.engram/index.db` once when
/// `EG_AUTO_BUILD` / agent context is active.
pub(super) fn repair_and_retry(
    cmd: &Cmd,
    target: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
    kind: IndexRepairKind,
) -> Option<crate::error::Result<ArmOut>> {
    let t0 = std::time::Instant::now();
    let repaired = match kind {
        IndexRepairKind::Missing => crate::autobuild::build_if_missing(target),
        IndexRepairKind::Skew | IndexRepairKind::Corrupt => {
            crate::autobuild::rebuild_index_force(target)
        }
    };
    if !repaired {
        return None;
    }
    let us = t0.elapsed().as_micros() as u64;
    let why = match kind {
        IndexRepairKind::Missing => "missing",
        IndexRepairKind::Skew => "skew",
        IndexRepairKind::Corrupt => "corrupt",
    };
    crate::journal::set_autobuild(us, why);
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
    Some(run_with_judge(cmd, target, surface, judge))
}

/// Archive a corrupt or older-schema `memory.db` to `.bak.<epoch>` and re-init
/// a fresh store when agent auto-repair is enabled, then retry the command.
pub(super) fn repair_memory_and_retry(
    cmd: &Cmd,
    target: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
    mem_path: &Path,
) -> Option<(crate::error::Result<ArmOut>, String)> {
    if !crate::autobuild::enabled() {
        return None;
    }
    let t0 = std::time::Instant::now();
    let backup = crate::db::archive_and_reinit_memory_db(mem_path).ok()?;
    let us = t0.elapsed().as_micros() as u64;
    crate::journal::set_autobuild(us, "mem_reset");
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
    let notice = format!(
        "eg: archived incompatible memory.db to {} and initialized fresh store\n",
        backup.display()
    );
    Some((run_with_judge(cmd, target, surface, judge), notice))
}
