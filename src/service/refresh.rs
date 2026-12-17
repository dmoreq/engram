//! Opt-in index refresh for the service dispatcher: the commands that may be
//! repaired and the single retry after one incremental build.

use super::*;

/// Commands whose answers come from the index and may be refreshed. `build`
/// and `doctor` must report or mutate on their own terms.
pub(super) fn refreshable(cmd: &Cmd) -> bool {
    !matches!(cmd, Cmd::Doctor { .. } | Cmd::Build { .. })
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

/// Repair a missing or schema-skewed `.engram/index.db` once when `EG_AUTO_BUILD=1`.
pub(super) fn repair_and_retry(
    cmd: &Cmd,
    target: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
    missing: bool,
) -> Option<crate::error::Result<ArmOut>> {
    let t0 = std::time::Instant::now();
    let repaired = if missing {
        crate::autobuild::build_if_missing(target)
    } else {
        crate::autobuild::rebuild_if_skewed(target)
    };
    if !repaired {
        return None;
    }
    let us = t0.elapsed().as_micros() as u64;
    crate::journal::set_autobuild(us, if missing { "missing" } else { "skew" });
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
    Some(run_with_judge(cmd, target, surface, judge))
}
