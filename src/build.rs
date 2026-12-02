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
    changed_paths: HashSet<String>,
    unchanged_count: usize,
    carried_count: usize,
}

/// Walk, extract, resolve, and atomically publish `.engram/index.db`.
/// Returns `(stdout_line, stderr_hints, indexed_file_count)`.
pub fn run_build(
    root_arg: Option<&Path>,
    force: bool,
    max_parse_error_rate: f64,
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
    let mut prep = prepare_build(&root, force, max_parse_error_rate, started)?;
    if let Some(line) = no_op_line(&mut prep)? {
        return Ok((line, skipped_notice(&prep.stats), prep.stats.files.len()));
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
    finish_index(&mut prep, fe, resolution, parse_secs, resolve_secs)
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
mod extract;
mod meta;
mod plan;
mod write;

use extract::*;
use plan::*;
use write::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{remove_tree, temp_root, write_file};

    const TANGLED: &[u8] =
        b"def outer():\n    return helper()\n\ndef tangled():\n    if True\n        pass\n";

    #[test]
    fn parse_gate_enforces_error_rate_threshold() {
        let root = temp_root("parse-gate-heal");
        write_file(root.join("bad.py"), TANGLED).unwrap();
        write_file(root.join("a.py"), b"def alpha():\n    return 1\n").unwrap();
        write_file(root.join("b.py"), b"def beta():\n    return 2\n").unwrap();
        write_file(root.join("c.py"), b"def gamma():\n    return 3\n").unwrap();
        run_build(Some(&root), false, 0.9).unwrap();

        write_file(
            root.join("a.py"),
            b"def helper():\n    return 0\n\ndef alpha():\n    return 1\n",
        )
        .unwrap();
        let (line, _, _) = run_build(Some(&root), false, 0.3).expect("true rate 1/4 is under 0.3");
        assert!(line.contains("parse_errors=1"), "{line}");

        write_file(root.join("b.py"), b"def beta(:\n    pass\n").unwrap();
        let err = run_build(Some(&root), false, 0.3).unwrap_err();
        assert_eq!(err.exit_code(), 7, "{err}");
        remove_tree(&root);
    }

    #[test]
    fn head_change_without_source_edits_emits_no_reuse_hints() {
        let root = temp_root("head-change-no-hints");
        let shared = b"def alpha():\n    x = 1\n    y = 2\n    return x + y\n";
        let dup = b"def beta():\n    x = 1\n    y = 2\n    return x + y\n";
        write_file(root.join("a.py"), shared).unwrap();
        write_file(root.join("b.py"), dup).unwrap();
        run_build(Some(&root), false, 0.05).unwrap();

        // Simulate HEAD moving without source edits by changing CO_CHANGE_HEAD in meta.
        let conn = crate::db::open_for_query(&root).unwrap();
        drop(conn);
        let db = crate::db::db_path(&root);
        let rw = rusqlite::Connection::open(&db).unwrap();
        rw.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('co_change_head', 'old-head')",
            [],
        )
        .unwrap();
        drop(rw);

        let (_, stderr, _) = run_build(Some(&root), false, 0.05).unwrap();
        assert!(
            !stderr.contains("eg: reuse"),
            "HEAD-only rebuild must not emit reuse hints for existing symbols: {stderr}"
        );
        remove_tree(&root);
    }
}
