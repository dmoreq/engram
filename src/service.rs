//! Unified command dispatch shared by the CLI and MCP surfaces: one place
//! resolves the repo root, opens the index, journals the invocation, renders
//! stdout/stderr, and maps errors to exit codes.

use std::path::Path;
use std::time::Instant;

use crate::cli::{Cmd, MemAction};
use crate::error::{EgError, Result};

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
        truncated: false,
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
    let target = resolved_root.as_deref().or(root_arg);
    maybe_ttl_refresh(cmd, target);
    let outcome = run_with_judge(cmd, target, surface, judge);
    let (outcome, repair_notices) = repair_stage(outcome, cmd, target, surface, judge);
    let outcome = refresh_stage(
        outcome,
        cmd,
        (root_arg, resolved_root.as_deref()),
        surface,
        judge,
    );
    let latency_us = started.elapsed().as_micros() as u64;
    let (stdout, stderr, exit_code, shown) = match outcome {
        Ok(mut arm) => {
            if !repair_notices.is_empty() {
                arm.stderr = format!("{repair_notices}{}", arm.stderr);
            }
            if journal {
                append_duplicate_note(&mut arm, resolved_root.as_deref());
                crate::journal::set_truncated(arm.truncated);
                crate::journal::set_output_bytes(arm.stdout.len());
                crate::journal::finalize_repo(resolved_repo.as_ref(), 0, latency_us);
            }
            (arm.stdout, arm.stderr, 0, arm.shown)
        }
        Err(e) => {
            let stdout = error_stdout(&e);
            let stderr = format!("{repair_notices}{e}\n");
            if journal {
                crate::journal::set_outcome_label(e.outcome_label());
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

/// Opt-in lazy repair: missing, schema-skewed, or corrupt `.engram/index.db`
/// and older-schema/corrupt `memory.db` (archived to `.bak.<ts>` before reset)
/// are repaired under agent context or `EG_AUTO_BUILD=1` (`doctor` excluded).
fn repair_stage(
    mut outcome: Result<ArmOut>,
    cmd: &Cmd,
    target: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> (Result<ArmOut>, String) {
    let mut notices = String::new();
    if matches!(cmd, Cmd::Doctor { .. }) {
        return (outcome, notices);
    }
    for _ in 0..2 {
        match outcome {
            Err(ref e) if e.is_no_index() || e.is_schema_mismatch() || e.is_corrupt_index() => {
                let kind = if e.is_no_index() {
                    IndexRepairKind::Missing
                } else if e.is_schema_mismatch() {
                    IndexRepairKind::Skew
                } else {
                    IndexRepairKind::Corrupt
                };
                if let Some(next) = repair_and_retry(cmd, target, surface, judge, kind) {
                    outcome = next;
                } else {
                    break;
                }
            }
            Err(ref e) => {
                let Some(mem_path) = e.repairable_memory_path().map(Path::to_path_buf) else {
                    break;
                };
                if let Some((next, notice)) =
                    repair_memory_and_retry(cmd, target, surface, judge, &mem_path)
                {
                    notices.push_str(&notice);
                    outcome = next;
                } else {
                    break;
                }
            }
            Ok(_) => break,
        }
    }
    (outcome, notices)
}

/// Opt-in refresh: an answer that shows a stale index, or a new source file or
/// symbol the index has not seen, is repaired by one incremental build and one retry.
/// `roots` is `(root_arg, resolved_root)`.
fn refresh_stage(
    outcome: Result<ArmOut>,
    cmd: &Cmd,
    roots: (Option<&Path>, Option<&Path>),
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<ArmOut> {
    let (root_arg, resolved_root) = roots;
    match outcome {
        Ok(arm)
            if refreshable(cmd) && crate::autobuild::answer_is_stale(&arm.stdout, &arm.stderr) =>
        {
            refresh_and_retry(cmd, root_arg, resolved_root, surface, judge).unwrap_or(Ok(arm))
        }
        Err(e) if refreshable(cmd) && crate::autobuild::is_refreshable_miss(&e) => {
            refresh_and_retry(cmd, root_arg, resolved_root, surface, judge).unwrap_or(Err(e))
        }
        other => other,
    }
}

/// Append the duplicate-query note to the arm's stderr when the journal flags one.
fn append_duplicate_note(arm: &mut ArmOut, root: Option<&Path>) {
    let Some(note) = root.and_then(crate::journal::duplicate_query_note) else {
        return;
    };
    if !arm.stderr.is_empty() && !arm.stderr.ends_with('\n') {
        arm.stderr.push('\n');
    }
    arm.stderr.push_str(note);
}

/// Error-path stdout: the caveat and ambiguous candidates (CUJ4). Journals the
/// ambiguity so an exit-2 call is not recorded as a plain miss with ambiguous=0.
fn error_stdout(e: &EgError) -> String {
    let mut stdout = String::new();
    if let EgError::NoResultsCaveated { caveat, .. } = e {
        stdout.push_str(caveat);
        stdout.push('\n');
    }
    if let EgError::Ambiguous {
        candidates, total, ..
    } = e
    {
        for (path, line, qualname) in candidates {
            stdout.push_str(&format!(
                "{}:{line} {}\n",
                crate::query::sanitize(path),
                crate::query::sanitize(qualname)
            ));
        }
        crate::journal::set_outcome("ambiguous");
        crate::journal::record_result(crate::journal::OutcomeCounts::of(0, *total), false, *total);
    }
    stdout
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
    pub truncated: bool,
}

impl ArmOut {
    /// Arm output with no item count.
    fn plain(stdout: String, stderr: String) -> ArmOut {
        ArmOut {
            stdout,
            stderr,
            shown: None,
            truncated: false,
        }
    }

    /// Arm output from a line-rendered query: joined stdout lines, the
    /// stderr cap notice, and the shown count.
    fn from_line_query(out: crate::query::LineQuery) -> ArmOut {
        ArmOut {
            shown: Some(out.shown),
            stdout: join_lines(out.lines),
            stderr: out.stderr,
            truncated: out.truncated,
        }
    }
}

mod args;
mod directives;
mod journal_args;
mod mem_assoc;
mod mem_embed;
mod mem_export;
mod mem_import;
mod mem_ops;
mod mem_query;
mod mem_write;
mod refresh;
mod run;
mod session;
mod tools;

use journal_args::journal_args;
use mem_export::*;
use mem_import::*;
use mem_ops::*;
use mem_query::*;
use mem_write::*;
use refresh::{
    maybe_ttl_refresh, refresh_and_retry, refreshable, repair_and_retry, repair_memory_and_retry,
    IndexRepairKind,
};
use run::*;

pub(crate) use args::from_tool_args;
pub(crate) use directives::mcp_first_call_directives;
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
        Cmd::Arch { .. } => "arch",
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
            MemAction::Export { .. } => "mem_export",
            MemAction::Import { .. } => "mem_import",
        },
    }
}

#[cfg(test)]
mod tests;
