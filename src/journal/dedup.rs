//! Intra-session duplicate query detection on the active index snapshot.

use std::fs;
use std::path::Path;

use super::{entry, usage_log_path, PENDING};

/// Advisory emitted on stderr when a session repeats an identical index query
/// on the same index snapshot.
pub const DUPLICATE_QUERY_NOTE: &str =
    "eg: session-note: identical query already executed on current index snapshot\n";

pub(super) fn is_index_query_tool(tool: &str) -> bool {
    matches!(
        tool,
        "callers"
            | "callees"
            | "context"
            | "imports"
            | "impact"
            | "unresolved"
            | "symbols"
            | "reuse"
            | "search"
    )
}

pub(super) fn index_snapshot_tag(root: &Path) -> Option<String> {
    let meta = fs::metadata(crate::db::db_path(root)).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let len = meta.len();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(format!("{mtime:x}-{len:x}-{:x}", meta.ino()))
    }
    #[cfg(not(unix))]
    {
        Some(format!("{mtime:x}-{len:x}"))
    }
}

fn query_arg_pairs(
    map: &serde_json::Map<String, serde_json::Value>,
) -> impl Iterator<Item = (&String, &serde_json::Value)> {
    map.iter().filter(|(k, _)| k.as_str() != "candidates")
}

fn same_query_args(
    prev: Option<&serde_json::Value>,
    cur: &serde_json::Map<String, serde_json::Value>,
) -> bool {
    let Some(prev_map) = prev.and_then(serde_json::Value::as_object) else {
        return query_arg_pairs(cur).next().is_none();
    };
    query_arg_pairs(prev_map).count() == query_arg_pairs(cur).count()
        && query_arg_pairs(cur).all(|(k, v)| prev_map.get(k) == Some(v))
}

/// Return the intra-session duplicate-query advisory when the pending query
/// already succeeded in the same session on the current index snapshot.
pub(crate) fn duplicate_query_note(root: &Path) -> Option<&'static str> {
    let (tool, session, args) = PENDING.with(|p| {
        let borrow = p.borrow();
        let pending = borrow.as_ref()?;
        if !is_index_query_tool(&pending.tool) || pending.session.is_empty() {
            return None;
        }
        Some((
            pending.tool.clone(),
            pending.session.clone(),
            pending.args.clone(),
        ))
    })?;
    let snapshot = index_snapshot_tag(root)?;
    let entries = entry::read_usage_log_tail(&usage_log_path(root), 256 * 1024, 200);
    for e in &entries {
        if e.tool == "build" && e.exit_code == 0 {
            if e.index_snapshot.as_deref() != Some(snapshot.as_str()) {
                break;
            }
            continue;
        }
        if e.exit_code == 0
            && e.tool == tool
            && e.session.as_deref() == Some(session.as_str())
            && e.index_snapshot.as_deref() == Some(snapshot.as_str())
            && same_query_args(e.args.as_ref(), &args)
        {
            super::set_dup(true);
            return Some(DUPLICATE_QUERY_NOTE);
        }
    }
    None
}

/// Return recent surfaced `(symbol, canonical)` reuse pairs from the repo's local `usage.log`.
pub fn recent_surfaced_reuse_pairs(root: &Path) -> Vec<(String, String)> {
    let entries = entry::read_usage_log_tail(&usage_log_path(root), 256 * 1024, 200);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for e in &entries {
        if e.tool != "reuse" {
            continue;
        }
        let Some(list) = e
            .args
            .as_ref()
            .and_then(|a| a.get("candidates"))
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        for pair in list.split('\n').filter(|p| !p.is_empty()) {
            if let Some((sym, canon)) = pair.split_once("->") {
                if seen.insert((sym.to_string(), canon.to_string())) {
                    out.push((sym.to_string(), canon.to_string()));
                }
            }
        }
        if out.len() >= 100 {
            break;
        }
    }
    out
}
