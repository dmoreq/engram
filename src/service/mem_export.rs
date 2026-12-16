//! `mem export`: JSONL rendering.

use super::*;

pub(super) fn run_mem_export(global: bool, root_arg: Option<&Path>) -> Result<ArmOut> {
    let conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Query)?;
    let rows = crate::db::memory_current_rows(
        &conn,
        &crate::db::MemFilter {
            kind: None,
            now: crate::db::unix_now(),
        },
        None,
    )?;
    if rows.is_empty() {
        return Err(EgError::NoResults(
            "memory store has no notes to export".to_string(),
        ));
    }
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(rows.len()), false, 0);
    let mut stdout = String::new();
    for row in &rows {
        stdout.push_str(&render_jsonl_row(row));
    }
    let stderr = format!("{}\n", crate::memory::MEMORY_CAVEAT);
    Ok(ArmOut::plain(stdout, stderr))
}

fn render_jsonl_row(row: &crate::db::MemRow) -> String {
    let line = serde_json::json!({
        "key": row.key,
        "rev": row.rev,
        "kind": row.kind,
        "session": row.session,
        "body": row.body,
        "tags": row.tags,
        "refs": row.refs,
        "source": row.source,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
        "anchored_at": row.anchored_at,
    });
    format!("{line}\n")
}
