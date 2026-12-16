//! Directive collection and formatting for Channel 1 (`mem query`) and
//! Channel 2 (MCP session-first delivery).

use std::collections::HashSet;
use std::path::Path;

use rusqlite::Connection;

use crate::db::{memory_directive_rows, open_memory, MemRow, StoreLocation, StoreMode};
use crate::memory::directive::{
    detect_domains, directive_domains, directive_is_always, render_directive_card,
};

pub(super) const DEFAULT_DIRECTIVE_BUDGET: usize = 768;

/// Collect pinned directives from local (first, shadowing global by key) and
/// global stores matching `always` or any domain detected in `(text, tool_name)`.
///
/// Returns `(rendered_block_without_trailing_newline, domain_matched_count)`.
/// `domain_matched_count` counts kept directives whose tags match at least one
/// detected domain (regardless of `always`), used to preserve `exit 0` on
/// domain-only `mem query` hits when FTS/ref search returns 0 notes.
pub(super) fn collect_pinned_directives(
    local_conn: Option<&Connection>,
    global_conn: Option<&Connection>,
    text: &str,
    tool_name: &str,
    exclude_keys: &HashSet<String>,
    max_bytes: usize,
    indent: &str,
) -> (String, usize) {
    let mut rows: Vec<MemRow> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    if let Some(conn) = local_conn {
        if let Ok(local_rows) = memory_directive_rows(conn) {
            for row in local_rows {
                seen_keys.insert(row.key.clone());
                rows.push(row);
            }
        }
    }
    if let Some(conn) = global_conn {
        if let Ok(global_rows) = memory_directive_rows(conn) {
            for row in global_rows {
                if seen_keys.insert(row.key.clone()) {
                    rows.push(row);
                }
            }
        }
    }

    if rows.is_empty() {
        return (String::new(), 0);
    }

    let tool_opt = (!tool_name.is_empty()).then_some(tool_name);
    let domains = detect_domains(text, tool_opt);

    let mut domain_matched_count = 0usize;
    let mut cards: Vec<String> = Vec::new();

    for row in &rows {
        let row_domains = directive_domains(&row.tags);
        let domain_hit = row_domains.iter().any(|d| domains.contains(d));
        let always = directive_is_always(&row.tags);
        if !always && !domain_hit {
            continue;
        }
        if domain_hit {
            domain_matched_count += 1;
        }
        if exclude_keys.contains(&row.key) {
            continue;
        }
        let card = render_directive_card(row);
        cards.push(format!("{indent}  {card}"));
    }

    if cards.is_empty() {
        return (String::new(), domain_matched_count);
    }

    let mut kept = 0usize;
    let mut body_bytes = 0usize;
    for (idx, card) in cards.iter().enumerate() {
        let count = idx + 1;
        let header_len = format!("{indent}directives ({count}):").len();
        let next_body = body_bytes + 1 + card.len();
        if header_len + next_body <= max_bytes {
            body_bytes = next_body;
            kept = count;
        } else {
            break;
        }
    }

    if kept == 0 {
        return (String::new(), domain_matched_count);
    }

    let mut out = format!("{indent}directives ({kept}):");
    for card in &cards[..kept] {
        out.push('\n');
        out.push_str(card);
    }
    (out, domain_matched_count)
}

pub(crate) fn mcp_first_call_directives(
    sent_roots: &mut HashSet<std::path::PathBuf>,
    active_root: &Path,
    tool_name: &str,
    arguments: &serde_json::Value,
    is_error: bool,
) -> String {
    if is_error || tool_name == "mem_write" {
        return String::new();
    }
    let root_key = std::fs::canonicalize(active_root).unwrap_or_else(|_| active_root.to_path_buf());
    if sent_roots.contains(&root_key) {
        return String::new();
    }
    if tool_name == "mem_query" {
        let stale = arguments
            .get("stale")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let has_ref = arguments
            .get("ref")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        let has_kind = arguments
            .get("kind")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        if !stale && !has_ref && !has_kind {
            sent_roots.insert(root_key);
        }
        return String::new();
    }
    let dirs = render_session_directives(active_root, tool_name, DEFAULT_DIRECTIVE_BUDGET);
    sent_roots.insert(root_key);
    dirs
}

/// Best-effort read-only directive block for MCP session-first injection.
pub(crate) fn render_session_directives(root: &Path, tool_name: &str, max_bytes: usize) -> String {
    let local = open_memory(StoreLocation::Local(root), StoreMode::Query).ok();
    let global = open_memory(StoreLocation::Global, StoreMode::Query).ok();
    if local.is_none() && global.is_none() {
        return String::new();
    }
    collect_pinned_directives(
        local.as_ref(),
        global.as_ref(),
        "",
        tool_name,
        &HashSet::new(),
        max_bytes,
        "",
    )
    .0
}
