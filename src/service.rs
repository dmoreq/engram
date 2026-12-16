//! Unified command dispatch shared by the CLI and MCP surfaces: one place
//! resolves the repo root, opens the index, journals the invocation, renders
//! stdout/stderr, and maps errors to exit codes.

use std::path::Path;
use std::time::Instant;

use crate::cli::{Cmd, MemAction};
use crate::error::{EgError, Result};
use crate::journal::JournalArgs;

/// Which surface is dispatching; journaled as `surface` in `.engram/usage.log`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Cli,
    Mcp,
}

impl Surface {
    fn as_str(self) -> &'static str {
        match self {
            Surface::Cli => "cli",
            Surface::Mcp => "mcp",
        }
    }
}

/// Rendered command outcome: everything the caller prints, plus the exit code
/// and the arm's displayed-item count (the MCP KPI footer's structural input).
pub struct ExecutionResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    /// Displayed result items the arm reported; `None` on the error path and
    /// for arms without an item count.
    pub shown: Option<usize>,
}

/// Journal one QueryOutput and render it exactly as the CLI prints it:
/// stdout keeps the header, pointers, and cap line; the cap notice goes to
/// stderr.
fn emit(out: crate::query::QueryOutput) -> Result<ArmOut> {
    let ambiguous = out.pointers.iter().filter(|p| !p.tag.is_empty()).count();
    let stderr = crate::query::journal_output(&out, ambiguous);
    Ok(ArmOut {
        shown: Some(out.shown),
        stdout: crate::query::render_output(&out),
        stderr,
    })
}

/// Join report lines into stdout bytes (one trailing newline per line).
fn join_lines(lines: Vec<String>) -> String {
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// Dispatch one command. Journaling (begin/record/finalize) is owned here so
/// both surfaces produce the same `.engram/usage.log` line. On the error path the
/// caveat and ambiguous candidates land on stdout (the dead caveat contract
/// and CUJ4) and the diagnostic on stderr.
pub fn execute(
    cmd: &Cmd,
    root_arg: Option<&Path>,
    surface: Surface,
    journal: bool,
) -> ExecutionResult {
    let mut judge = None;
    execute_with_judge(cmd, root_arg, surface, journal, &mut judge)
}

pub fn execute_with_judge(
    cmd: &Cmd,
    root_arg: Option<&Path>,
    surface: Surface,
    journal: bool,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> ExecutionResult {
    if journal {
        crate::journal::begin(surface.as_str(), tool_name(cmd), &journal_args(cmd));
    }
    let started = Instant::now();
    let resolved_repo = crate::repo::RepoRef::resolve(root_arg).ok();
    let resolved_root = resolved_repo.as_ref().map(|r| r.root().to_path_buf());
    let outcome = run_with_judge(cmd, resolved_root.as_deref().or(root_arg), surface, judge);
    // Opt-in lazy build: a missing index is the one error a query may repair
    // itself. The retry re-runs the same arm once; journaling below stays
    // single-shot, so the invocation is recorded once with the build included.
    // `doctor` is excluded: a diagnostic must report, never mutate the repo.
    let outcome = match outcome {
        Err(e) if e.is_no_index() && !matches!(cmd, Cmd::Doctor { .. }) => {
            let target = resolved_root.as_deref().or(root_arg);
            if crate::autobuild::build_if_missing(target) {
                // The build wrote its indexed-file count into the armed entry;
                // clear it so a retried miss does not journal as having results.
                crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
                run_with_judge(cmd, resolved_root.as_deref().or(root_arg), surface, judge)
            } else {
                Err(e)
            }
        }
        other => other,
    };
    // Opt-in refresh: an answer that shows a stale index, or a new source file or
    // symbol the index has not seen, is repaired by one incremental build and one retry.
    let outcome = match outcome {
        Ok(arm)
            if refreshable(cmd) && crate::autobuild::answer_is_stale(&arm.stdout, &arm.stderr) =>
        {
            refresh_and_retry(cmd, root_arg, resolved_root.as_deref(), surface, judge)
                .unwrap_or(Ok(arm))
        }
        Err(e) if refreshable(cmd) && crate::autobuild::is_refreshable_miss(&e) => {
            refresh_and_retry(cmd, root_arg, resolved_root.as_deref(), surface, judge)
                .unwrap_or(Err(e))
        }
        other => other,
    };
    let latency_us = started.elapsed().as_micros() as u64;
    let (stdout, stderr, exit_code, shown) = match outcome {
        Ok(arm) => {
            if journal {
                // record_result for the query shapes ran inside the arm.
                crate::journal::finalize_repo(resolved_repo.as_ref(), 0, latency_us);
            }
            (arm.stdout, arm.stderr, 0, arm.shown)
        }
        Err(e) => {
            let mut stdout = String::new();
            if let EgError::NoResultsCaveated { caveat, .. } = &e {
                stdout.push_str(caveat);
                stdout.push('\n');
            }
            if let EgError::Ambiguous {
                candidates, total, ..
            } = &e
            {
                for (path, line, qualname) in candidates {
                    stdout.push_str(&format!(
                        "{}:{line} {}\n",
                        crate::query::sanitize(path),
                        crate::query::sanitize(qualname)
                    ));
                }
                // Journal the ambiguity on the error path too; otherwise an
                // exit-2 call is recorded as a plain miss with ambiguous=0.
                crate::journal::set_outcome("ambiguous");
                crate::journal::record_result(
                    crate::journal::OutcomeCounts::of(0, *total),
                    false,
                    *total,
                );
            }
            let stderr = format!("{e}\n");
            if journal {
                crate::journal::finalize_repo(resolved_repo.as_ref(), e.exit_code(), latency_us);
            }
            (stdout, stderr, e.exit_code(), None)
        }
    };
    ExecutionResult {
        stdout,
        stderr,
        exit_code,
        shown,
    }
}

/// Arm output: stdout bytes plus any stderr note the arm itself produced
/// (query cap notices are emitted here; diagnostics come from the error path),
/// and the displayed-item count the arm journaled. The MCP KPI footer reads
/// `shown` structurally instead of re-parsing rendered stdout; arms without
/// an item count (diagnostics, memory commands) carry `None`.
pub struct ArmOut {
    pub stdout: String,
    pub stderr: String,
    pub shown: Option<usize>,
}

impl ArmOut {
    /// Arm output with no item count.
    fn plain(stdout: String, stderr: String) -> ArmOut {
        ArmOut {
            stdout,
            stderr,
            shown: None,
        }
    }

    /// Arm output from a line-rendered query: joined stdout lines, the
    /// stderr cap notice, and the shown count.
    fn from_line_query(out: crate::query::LineQuery) -> ArmOut {
        ArmOut {
            shown: Some(out.shown),
            stdout: join_lines(out.lines),
            stderr: out.stderr,
        }
    }
}

mod args;
mod explain;
mod mem_export;
mod mem_import;
mod mem_ops;
mod mem_query;
mod mem_write;
mod refresh;
mod run;
mod session;
mod tools;

use mem_export::*;
use mem_import::*;
use mem_ops::*;
use mem_query::*;
use mem_write::*;
use refresh::{refresh_and_retry, refreshable};
use run::*;

pub(crate) use args::from_tool_args;
pub use tools::{ParamKind, ParamSpec, ToolSpec, MAX_STR_ARRAY_ITEMS, TOOL_SPECS};

pub(crate) fn tool_name(cmd: &Cmd) -> &'static str {
    match cmd {
        Cmd::Build { .. } => "build",
        Cmd::Callers { .. } => "callers",
        Cmd::Callees { .. } => "callees",
        Cmd::Context { .. } => "context",
        Cmd::Imports { .. } => "imports",
        Cmd::Impact { .. } => "impact",
        Cmd::Unresolved { .. } => "unresolved",
        Cmd::Symbols { .. } => "symbols",
        Cmd::Reuse { .. } => "reuse",
        Cmd::Search { .. } => "search",
        Cmd::Stats { .. } => "stats",
        Cmd::Usage { .. } => "usage",
        Cmd::Session { .. } => "session",
        Cmd::Doctor { .. } => "doctor",
        Cmd::Mcp { .. } => "mcp",
        Cmd::Dashboard { .. } => "dashboard",
        Cmd::Mem { action } => match action {
            MemAction::Write { .. } => "mem_write",
            MemAction::Query { .. } => "mem_query",
            MemAction::Touch { .. } => "mem_touch",
            MemAction::Get { .. } => "mem_get",
            MemAction::Delete { .. } => "mem_delete",
            MemAction::Gc { .. } => "mem_gc",
            MemAction::Export { .. } => "mem_export",
            MemAction::Import { .. } => "mem_import",
        },
    }
}

fn push_time_bound(out: &mut JournalArgs, key: &'static str, command: &str, flag: &str, raw: &str) {
    let val = crate::memory::parse_time_bound(raw, command, flag)
        .map(|t| t.to_string())
        .unwrap_or_else(|_| raw.to_string());
    out.push((key, val));
}

fn journal_args(cmd: &Cmd) -> JournalArgs {
    let mut out = Vec::new();
    match cmd {
        Cmd::Build { force, embed, .. } => {
            out.push(("force", force.to_string()));
            out.push(("embed", embed.to_string()));
        }
        Cmd::Callers { name, limit, depth } | Cmd::Callees { name, limit, depth } => {
            out.push(("name", name.clone()));
            out.push(("limit", limit.to_string()));
            out.push(("depth", depth.to_string()));
        }
        Cmd::Context {
            names,
            limit,
            body,
            max_lines,
            max_bytes,
        } => {
            out.push(("name", names.join(",")));
            out.push(("limit", limit.to_string()));
            out.push(("body", body.to_string()));
            out.push(("max_lines", max_lines.to_string()));
            if let Some(b) = max_bytes {
                out.push(("max_bytes", b.to_string()));
            }
        }
        Cmd::Imports { file, limit } => {
            out.push(("file", file.clone()));
            out.push(("limit", limit.to_string()));
        }
        Cmd::Impact {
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
        } => {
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
        Cmd::Symbols {
            file,
            outline,
            limit,
        } => {
            out.push(("file", file.clone()));
            out.push(("outline", outline.to_string()));
            out.push(("limit", limit.to_string()));
        }
        Cmd::Reuse {
            paths,
            limit,
            min_confidence,
            explain,
            show_suppressed,
            judge,
        } => {
            out.push(("paths", paths.join(",")));
            out.push(("limit", limit.to_string()));
            out.push(("min_confidence", min_confidence.clone()));
            out.push(("explain", explain.to_string()));
            out.push(("show_suppressed", show_suppressed.to_string()));
            out.push(("judge", judge.to_string()));
        }
        Cmd::Search {
            terms,
            limit,
            max_bytes,
        } => {
            out.push(("terms", terms.clone()));
            out.push(("limit", limit.to_string()));
            if let Some(b) = max_bytes {
                out.push(("max_bytes", b.to_string()));
            }
        }
        Cmd::Stats { path } => out.push(("path", path.clone().unwrap_or_default())),
        Cmd::Usage { quality, global } => {
            out.push(("quality", quality.to_string()));
            out.push(("global", global.to_string()));
        }
        Cmd::Doctor { .. } | Cmd::Mcp { .. } | Cmd::Dashboard { .. } => {}
        Cmd::Session { json, since, .. } => {
            out.push(("json", json.to_string()));
            out.push(("since", since.map(|s| s.to_string()).unwrap_or_default()));
        }
        Cmd::Mem { action } => match action {
            MemAction::Write {
                key,
                body,
                kind,
                scope,
                global,
                touch,
                confirm,
                ..
            } => {
                out.push(("key", key.clone()));
                out.push(("body_len", body.len().to_string()));
                out.push(("kind", kind.clone()));
                out.push(("scope", scope.clone()));
                out.push(("global", global.to_string()));
                out.push(("touch", touch.to_string()));
                out.push(("confirm", confirm.to_string()));
            }
            MemAction::Query {
                terms,
                all,
                kind,
                scope,
                limit,
                global,
                local,
                reference,
                since,
                until,
                explain,
                max_bytes,
                stale,
                ..
            } => {
                out.push(("terms", terms.join(" ")));
                out.push(("all", all.to_string()));
                if let Some(k) = kind {
                    out.push(("kind", k.clone()));
                }
                if let Some(s) = scope {
                    out.push(("scope", s.clone()));
                }
                out.push(("limit", limit.to_string()));
                out.push(("global", global.to_string()));
                out.push(("local", local.to_string()));
                if let Some(r) = reference {
                    out.push(("ref", r.clone()));
                }
                if let Some(s) = since {
                    push_time_bound(&mut out, "since", "mem query", "--since", s);
                }
                if let Some(u) = until {
                    push_time_bound(&mut out, "until", "mem query", "--until", u);
                }
                out.push(("explain", explain.to_string()));
                if let Some(b) = max_bytes {
                    out.push(("max_bytes", b.to_string()));
                }
                if *stale {
                    out.push(("stale", "true".to_string()));
                }
            }
            MemAction::Touch { key, global } | MemAction::Delete { key, global } => {
                out.push(("key", key.clone()));
                out.push(("global", global.to_string()));
            }
            MemAction::Get {
                key,
                global,
                include_superseded,
            } => {
                out.push(("key", key.clone()));
                out.push(("global", global.to_string()));
                out.push(("include_superseded", include_superseded.to_string()));
            }
            MemAction::Gc { global } => out.push(("global", global.to_string())),
            MemAction::Export {
                limit,
                global,
                since,
                until,
                scan,
            } => {
                if let Some(l) = limit {
                    out.push(("limit", l.to_string()));
                }
                out.push(("global", global.to_string()));
                if let Some(s) = since {
                    push_time_bound(&mut out, "since", "mem export", "--since", s);
                }
                if let Some(u) = until {
                    push_time_bound(&mut out, "until", "mem export", "--until", u);
                }
                out.push(("scan", scan.to_string()));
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
        },
    }
    out
}

#[cfg(test)]
mod tests;
