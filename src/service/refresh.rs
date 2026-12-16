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
    if !crate::autobuild::refresh_if_stale(target) {
        return None;
    }
    // The build wrote its counts into the armed entry; clear them so the retried
    // answer journals as one invocation.
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
    Some(run_with_judge(cmd, target, surface, judge))
}
