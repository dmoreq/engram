//! Mutating memory operations: delete and touch.

use super::*;

/// Hard-delete every revision of one key.
pub(super) fn run_mem_delete(req: &CommandRequest, root_arg: Option<&Path>) -> Result<ArmOut> {
    let CommandRequest::MemDelete { key, global } = req else {
        unreachable!("run_mem_delete called with a non-delete request")
    };
    let mut conn = open_mem_conn(root_arg, *global, crate::db::StoreMode::Mutation)?;
    let Some(revs) = crate::db::memory_delete(&mut conn, key)? else {
        return Err(mem_unknown_key(key));
    };
    crate::journal::record_result(
        crate::journal::OutcomeCounts::uniform(revs.max(0) as usize),
        false,
        0,
    );
    Ok(ArmOut::plain(
        format!(
            "{}\ndeleted '{key}' revs={revs}\n",
            crate::memory::MEMORY_CAVEAT
        ),
        String::new(),
    ))
}

/// Refresh anchored_at (last verified) on the active revision, leaving
/// created_at (the last assertion date) untouched.
pub(super) fn run_mem_touch(req: &CommandRequest, root_arg: Option<&Path>) -> Result<ArmOut> {
    let CommandRequest::MemTouch { key, global } = req else {
        unreachable!("run_mem_touch called with a non-touch request")
    };
    let now = crate::db::unix_now();
    let mut conn = open_mem_conn(root_arg, *global, crate::db::StoreMode::Mutation)?;
    let rev = match crate::db::memory_touch(&mut conn, key, now)? {
        Some(rev) => rev,
        None => return Err(mem_unknown_key(key)),
    };
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(1), false, 0);
    Ok(ArmOut::plain(
        format!(
            "{}\nok: '{key}' rev {rev} touched\n",
            crate::memory::MEMORY_CAVEAT
        ),
        String::new(),
    ))
}
