//! Build orchestration: no-op fast path plus parallel full atomic
//! replacement, parse-quality gate, and meta manifest. Shared by the CLI and MCP.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::error::{EgError, Result};

fn skipped_notice(stats: &crate::walk::WalkStats) -> String {
    if stats.skipped_large > 0 {
        format!(
            "[eg] skipped {} file(s) over the 1MB size cap\n",
            stats.skipped_large
        )
    } else {
        String::new()
    }
}

struct BuildOpts {
    force: bool,
    embed: bool,
    max_parse_error_rate: f64,
    started: Instant,
    walk_secs: f64,
}

struct FreshExtract {
    rows: Vec<crate::db::FilesRow>,
    extractions: Vec<crate::extract::FileExtraction>,
    error_files: usize,
    secs: f64,
}

struct PhaseSecs {
    parse: f64,
    extract: f64,
    db: f64,
}

struct MetaTotals {
    sym_total: i64,
    edge_total: i64,
    perr_total: i64,
    unres_total: i64,
}

struct BuildPrep {
    opts: BuildOpts,
    stats: crate::walk::WalkStats,
    root: PathBuf,
    old: Option<rusqlite::Connection>,
    old_map: HashMap<String, crate::db::FileStat>,
    has_changes: bool,
    carried_count: usize,
}

/// Walk, extract, resolve, and atomically publish `.engram/index.db`.
/// Returns `(stdout_line, stderr_hints, indexed_file_count)`.
pub fn run_build(
    root_arg: Option<&Path>,
    force: bool,
    max_parse_error_rate: f64,
) -> Result<(String, String, usize)> {
    let mut session = None;
    run_build_with_session(root_arg, force, max_parse_error_rate, false, &mut session)
}

/// Walk, extract, resolve, optionally embed, and atomically publish `.engram/index.db`.
pub fn run_build_with_session(
    root_arg: Option<&Path>,
    force: bool,
    max_parse_error_rate: f64,
    embed: bool,
    session: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<(String, String, usize)> {
    if !max_parse_error_rate.is_finite() || !(0.0..=1.0).contains(&max_parse_error_rate) {
        return Err(EgError::Usage(format!(
            "--max-parse-error-rate must be a finite value in [0, 1], got {max_parse_error_rate}"
        )));
    }
    let started = Instant::now();
    let root = crate::walk::discover_root(root_arg)?;
    crate::db::reject_tracked_eg_dir(&root)?;
    let _lock = crate::db::BuildLock::acquire(&root)?;
    let mut prep = prepare_build(&root, force, embed, max_parse_error_rate, started)?;
    if let Some(line) = no_op_line(&mut prep)? {
        let mut stderr = skipped_notice(&prep.stats);
        if let Some(warning) = embed::no_op_warning(prep.opts.embed) {
            stderr.push_str(&warning);
            stderr.push('\n');
        }
        return Ok((line, stderr, prep.stats.files.len()));
    }
    let t0 = Instant::now();
    let mut fe = extract_units(&prep.stats.files, 0)?;
    parse_gate(&prep, &fe)?;
    let parse_secs = t0.elapsed().as_secs_f64();
    let resolve_started = Instant::now();
    let resolution = crate::extract::resolve(
        std::mem::take(&mut fe.extractions),
        crate::extract::CarriedIndex::default(),
    );
    let resolve_secs = resolve_started.elapsed().as_secs_f64();
    finish_index(&mut prep, fe, resolution, parse_secs, resolve_secs, session)
}

fn parse_gate(prep: &BuildPrep, fe: &FreshExtract) -> Result<()> {
    let total_files = prep.stats.files.len();
    if total_files > 0 && !prep.opts.force {
        let rate = fe.error_files as f64 / total_files as f64;
        if rate > prep.opts.max_parse_error_rate {
            let _ = std::fs::remove_file(crate::db::db_new_path(&prep.root));
            return Err(EgError::ParseQuality {
                rate,
                files: total_files,
                threshold: prep.opts.max_parse_error_rate,
            });
        }
    }
    Ok(())
}

mod cochange;
mod embed;
mod extract;
mod meta;
mod plan;
mod write;

use extract::*;
use plan::*;
use write::*;
