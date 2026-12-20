//! Journaled argument lists per command family (`.engram/usage.log` `args`).

use super::*;
use crate::journal::JournalArgs;

pub(super) fn journal_args(cmd: &Cmd) -> JournalArgs {
    let mut out = Vec::new();
    match cmd {
        Cmd::Mem { action } => mem_args(action, &mut out),
        Cmd::Impact { .. } => impact_args(cmd, &mut out),
        Cmd::Reuse { .. } | Cmd::Unresolved { .. } => reuse_args(cmd, &mut out),
        Cmd::Search { .. }
        | Cmd::Arch { .. }
        | Cmd::Stats { .. }
        | Cmd::Usage { .. }
        | Cmd::Session { .. } => admin_args(cmd, &mut out),
        Cmd::Doctor { .. } | Cmd::Mcp { .. } | Cmd::Dashboard { .. } => {}
        _ => nav_args(cmd, &mut out),
    }
    for (_, val) in &mut out {
        *val = sanitize_journal_arg(val);
    }
    out
}

fn sanitize_journal_arg(raw: &str) -> String {
    if crate::memory::secret::suspected_secret(raw).is_some() {
        return "[REDACTED]".to_string();
    }
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    const MAX_ARG_BYTES: usize = 256;
    if cleaned.len() <= MAX_ARG_BYTES {
        return cleaned;
    }
    let hash = crate::hash::fnv1a64(cleaned.as_bytes());
    let suffix = format!("…#{hash:016x}");
    let budget = MAX_ARG_BYTES.saturating_sub(suffix.len());
    let mut end = budget.min(cleaned.len());
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{suffix}", &cleaned[..end])
}

/// Graph navigation commands.
fn nav_args(cmd: &Cmd, out: &mut JournalArgs) {
    match cmd {
        Cmd::Build { force, .. } => {
            out.push(("force", force.to_string()));
        }
        Cmd::Callers { name, limit, depth } | Cmd::Callees { name, limit, depth } => {
            out.push(("name", name.clone()));
            if *limit != 10 {
                out.push(("limit", limit.to_string()));
            }
            if *depth != 1 {
                out.push(("depth", depth.to_string()));
            }
        }
        Cmd::Context {
            names,
            limit,
            body,
            max_lines,
            max_bytes,
            hops,
        } => {
            out.push(("name", names.join(",")));
            if *limit != 10 {
                out.push(("limit", limit.to_string()));
            }
            if *body {
                out.push(("body", "true".to_string()));
            }
            if *max_lines != 120 {
                out.push(("max_lines", max_lines.to_string()));
            }
            if let Some(b) = max_bytes {
                out.push(("max_bytes", b.to_string()));
            }
            if *hops != 1 {
                out.push(("hops", hops.to_string()));
            }
        }
        Cmd::Imports { file, limit } => {
            out.push(("file", file.clone()));
            if *limit != 10 {
                out.push(("limit", limit.to_string()));
            }
        }
        Cmd::Symbols {
            file,
            outline,
            ranked,
            diff,
            seed,
            max_tokens,
            limit,
        } => {
            out.push(("file", file.clone()));
            if *outline {
                out.push(("outline", "true".to_string()));
            }
            if *ranked {
                out.push(("ranked", "true".to_string()));
            }
            if *diff {
                out.push(("diff", "true".to_string()));
            }
            if let Some(s) = seed {
                out.push(("seed", s.clone()));
            }
            if let Some(mt) = max_tokens {
                out.push(("max_tokens", mt.to_string()));
            }
            if *limit != 10 {
                out.push(("limit", limit.to_string()));
            }
        }
        _ => {}
    }
}

/// Search, stats, usage, and session commands.
fn admin_args(cmd: &Cmd, out: &mut JournalArgs) {
    match cmd {
        Cmd::Search {
            terms,
            limit,
            max_bytes,
            semantic,
        } => {
            out.push(("terms", terms.clone()));
            out.push(("limit", limit.to_string()));
            if let Some(b) = max_bytes {
                out.push(("max_bytes", b.to_string()));
            }
            if *semantic {
                out.push(("semantic", "true".to_string()));
            }
        }
        Cmd::Arch {
            focus,
            path,
            diff,
            level,
            ..
        } => {
            out.push(("focus", focus.clone()));
            if let Some(p) = path {
                out.push(("path", p.clone()));
            }
            if *diff {
                out.push(("diff", "true".to_string()));
            }
            if level != "package" {
                out.push(("level", level.clone()));
            }
        }
        Cmd::Stats { path } => out.push(("path", path.clone().unwrap_or_default())),
        Cmd::Usage { quality, global } => {
            out.push(("quality", quality.to_string()));
            out.push(("global", global.to_string()));
        }
        Cmd::Session { json, since, .. } => {
            out.push(("json", json.to_string()));
            out.push(("since", since.map(|s| s.to_string()).unwrap_or_default()));
        }
        _ => {}
    }
}

/// Impact analysis.
fn impact_args(cmd: &Cmd, out: &mut JournalArgs) {
    let Cmd::Impact {
        file,
        diff,
        staged,
        base,
        symbol,
        depth,
        edges,
        co_change,
        split_tests,
        limit,
        ..
    } = cmd
    else {
        return;
    };
    if let Some(f) = file {
        out.push(("file", f.clone()));
    }
    out.push(("diff", diff.to_string()));
    out.push(("staged", staged.to_string()));
    if let Some(b) = base {
        out.push(("base", b.clone()));
    }
    if let Some(sym) = symbol {
        out.push(("symbol", sym.clone()));
    }
    out.push(("depth", depth.to_string()));
    out.push(("edges", edges.clone()));
    out.push(("co_change", co_change.to_string()));
    out.push(("split_tests", split_tests.to_string()));
    out.push(("limit", limit.to_string()));
}

/// Reuse and unresolved-reference commands.
fn reuse_args(cmd: &Cmd, out: &mut JournalArgs) {
    match cmd {
        Cmd::Unresolved {
            names,
            internal,
            path,
            limit,
        } => {
            out.push(("names", names.to_string()));
            out.push(("internal", internal.to_string()));
            if let Some(p) = path {
                out.push(("path", p.clone()));
            }
            out.push(("limit", limit.to_string()));
        }
        Cmd::Reuse {
            paths,
            all,
            limit,
            min_confidence,
            explain,
            show_suppressed,
            deep,
        } => {
            out.push(("paths", paths.join(",")));
            out.push(("all", all.to_string()));
            out.push(("limit", limit.to_string()));
            out.push(("min_confidence", min_confidence.clone()));
            out.push(("explain", explain.to_string()));
            out.push(("show_suppressed", show_suppressed.to_string()));
            out.push(("deep", deep.to_string()));
        }
        _ => {}
    }
}

fn mem_args(action: &MemAction, out: &mut JournalArgs) {
    match action {
        MemAction::Write {
            key,
            body,
            kind,
            global,
            confirm,
            ..
        } => {
            out.push(("key", key.clone()));
            out.push(("body_len", body.len().to_string()));
            out.push(("kind", kind.clone()));
            out.push(("global", global.to_string()));
            out.push(("confirm", confirm.to_string()));
        }
        MemAction::Query { .. } => mem_query_args(action, out),
        MemAction::Touch { key, global }
        | MemAction::Delete { key, global }
        | MemAction::Get { key, global } => {
            out.push(("key", key.clone()));
            out.push(("global", global.to_string()));
        }
        MemAction::Export { global } => {
            out.push(("global", global.to_string()));
        }
        MemAction::Import {
            path,
            force,
            global,
        } => {
            out.push(("path", path.clone()));
            out.push(("force", force.to_string()));
            out.push(("global", global.to_string()));
        }
    }
}

fn mem_query_args(action: &MemAction, out: &mut JournalArgs) {
    let MemAction::Query {
        terms,
        all,
        kind,
        limit,
        global,
        local,
        reference,
        max_bytes,
        compact,
        stale,
    } = action
    else {
        return;
    };
    out.push(("terms", terms.join(" ")));
    out.push(("all", all.to_string()));
    if let Some(k) = kind {
        out.push(("kind", k.clone()));
    }
    out.push(("limit", limit.to_string()));
    out.push(("global", global.to_string()));
    out.push(("local", local.to_string()));
    if let Some(r) = reference {
        out.push(("ref", r.clone()));
    }
    if let Some(b) = max_bytes {
        out.push(("max_bytes", b.to_string()));
    }
    if *compact {
        out.push(("compact", "true".to_string()));
    }
    if *stale {
        out.push(("stale", "true".to_string()));
    }
}
