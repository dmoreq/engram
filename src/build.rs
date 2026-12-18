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
    run_build_inner(root_arg, force, max_parse_error_rate, true, true)
}

pub(crate) fn run_build_for_surface(
    root_arg: Option<&Path>,
    force: bool,
    max_parse_error_rate: f64,
    cache_extractions: bool,
) -> Result<(String, String, usize)> {
    run_build_inner(
        root_arg,
        force,
        max_parse_error_rate,
        true,
        cache_extractions,
    )
}

pub(crate) fn run_build_quiet(
    root_arg: Option<&Path>,
    force: bool,
    max_parse_error_rate: f64,
) -> Result<(String, String, usize)> {
    run_build_inner(root_arg, force, max_parse_error_rate, false, true)
}

fn run_build_inner(
    root_arg: Option<&Path>,
    force: bool,
    max_parse_error_rate: f64,
    emit_reuse_hints: bool,
    cache_extractions: bool,
) -> Result<(String, String, usize)> {
    if !max_parse_error_rate.is_finite() || !(0.0..=1.0).contains(&max_parse_error_rate) {
        return Err(EgError::Usage(format!(
            "--max-parse-error-rate must be a finite value in [0, 1], got {max_parse_error_rate}"
        )));
    }
    let started = Instant::now();
    let root = crate::walk::discover_root(root_arg)?;
    crate::db::reject_tracked_eg_dir(&root)?;
    let _lock =
        crate::db::BuildLock::acquire_with_timeout(&root, std::time::Duration::from_secs(2))?;
    let mut prep = prepare_build(&root, force, max_parse_error_rate, started)?;
    if let Some(line) = no_op_line(&mut prep)? {
        let stderr = skipped_notice(&prep.stats);
        return Ok((line, stderr, prep.stats.files.len()));
    }
    let source_rev = crate::db::read_head_sha(&prep.root);
    let cached_co = cochange::try_reuse_co_changes(prep.old.as_ref(), prep.opts.force, &source_rev);
    let indexed_files: HashSet<&str> = if cached_co.is_none() {
        prep.stats.files.iter().map(|f| f.rel.as_str()).collect()
    } else {
        HashSet::new()
    };
    let t0 = Instant::now();
    let (fe_res, mined_co) = std::thread::scope(|s| {
        let co_handle = cached_co
            .is_none()
            .then(|| s.spawn(|| cochange::mine_co_changes(&prep.root, &indexed_files)));
        let fe_res = extract_units(
            &prep.root,
            &prep.stats.files,
            prep.opts.force,
            cache_extractions,
        );
        let mined_co = co_handle.map(|h| h.join().expect("co-change mining thread panicked"));
        (fe_res, mined_co)
    });
    let mut fe = fe_res?;
    parse_gate(&prep, &fe)?;
    let parse_secs = t0.elapsed().as_secs_f64();
    let resolution = crate::extract::resolve(
        std::mem::take(&mut fe.extractions),
        crate::extract::CarriedIndex::default(),
    );
    let co_result = cached_co.or(mined_co).unwrap_or_default();
    finish_index(
        &mut prep,
        fe,
        resolution,
        source_rev,
        co_result,
        parse_secs,
        emit_reuse_hints,
    )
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

mod cache;
mod cochange;
mod embed;
mod extract;
mod meta;
mod plan;
mod write;

use extract::*;
use plan::*;
use write::*;
