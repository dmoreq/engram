//! `mem export`: JSONL rendering, time windows, and the advisory
//! suspected-secret scan.

use super::mem_ops::open_mem_query_conn;
use super::*;

/// Current notes as JSONL on stdout; the caveat goes to stderr so pipelines
/// parse stdout directly.
pub(super) fn run_mem_export(
    req: &CommandRequest,
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<ArmOut> {
    let CommandRequest::MemExport {
        limit,
        global,
        since,
        until,
        scan,
    } = req
    else {
        unreachable!("run_mem_export called with a non-export request")
    };
    let window = crate::memory::TimeWindow {
        since: *since,
        until: *until,
    };
    crate::memory::validate_window(&window, "mem export")?;
    if matches!(limit, Some(0)) {
        return Err(EgError::Usage(
            "mem export: --limit must be at least 1".to_string(),
        ));
    }
    let conn = open_mem_query_conn(root_arg, *global, surface)?;
    let rows = crate::db::memory_current_rows(
        &conn,
        &crate::db::MemFilter {
            kind: None,
            scope: None,
            now: crate::db::unix_now(),
            include_superseded: false,
            window,
        },
        *limit,
    )?;
    if rows.is_empty() {
        return Err(EgError::NoResults(
            "memory store has no current notes to export".to_string(),
        ));
    }
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(rows.len()), false, 0);
    // stdout carries ONLY the payload; the caveat goes to stderr so restore
    // pipelines parse stdout directly (stream contract).
    let mut stdout = String::new();
    for row in &rows {
        stdout.push_str(&render_jsonl_row(row));
    }
    let mut stderr = format!("{}\n", crate::memory::MEMORY_CAVEAT);
    if *scan {
        let mut lines = Vec::new();
        let mut notes = 0usize;
        for row in &rows {
            let mut fields = Vec::new();
            if crate::memory::secret::suspected_secret(&row.key).is_some() {
                fields.push("key");
            }
            if crate::memory::secret::suspected_secret(&row.body).is_some() {
                fields.push("body");
            }
            if crate::memory::secret::suspected_secret(&row.tags).is_some() {
                fields.push("tags");
            }
            if crate::memory::secret::suspected_secret(&row.refs).is_some() {
                fields.push("refs");
            }
            if fields.is_empty() {
                continue;
            }
            notes += 1;
            let label = if fields.contains(&"key") {
                format!("row {}", row.id)
            } else {
                row.key.clone()
            };
            lines.push(format!("  {label}: {}", fields.join(", ")));
        }
        if notes == 1 {
            stderr.push_str("eg: scan: 1 note contains suspected secrets\n");
        } else if notes > 1 {
            stderr.push_str(&format!(
                "eg: scan: {notes} notes contain suspected secrets\n"
            ));
        }
        for line in lines {
            stderr.push_str(&line);
            stderr.push('\n');
        }
    }
    Ok(ArmOut::plain(stdout, stderr))
}

/// One JSONL export line (the shipped restore format).
fn render_jsonl_row(row: &crate::db::MemRow) -> String {
    let line = serde_json::json!({
        "key": row.key,
        "rev": row.rev,
        "kind": row.kind,
        "scope": row.scope,
        "session": row.session,
        "body": row.body,
        "tags": row.tags,
        "refs": row.refs,
        "source": row.source,
        "created_at": row.created_at,
        "expires_at": row.expires_at,
    });
    format!("{line}\n")
}
