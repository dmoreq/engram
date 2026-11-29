//! Build orchestration: full atomic replacement with the per-file fast path,
//! interface-diff propagation, parse-quality gate, and meta manifest. Shared by
//! the CLI (prints the stats line) and the MCP server (returns it as tool text).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::error::{EgError, Result};

/// Move `rel` from carried to fresh when it names an indexed file.
fn take_fresh(
    rel: &str,
    carried: &mut HashSet<String>,
    by_rel: &HashMap<String, usize>,
    files: &[crate::walk::WalkedFile],
) -> Option<crate::walk::WalkedFile> {
    if !carried.remove(rel) {
        return None;
    }
    by_rel.get(rel).and_then(|&i| files.get(i)).cloned()
}

/// Drain a candidate set into a sorted fresh batch.
fn take_fresh_batch(
    rels: impl IntoIterator<Item = String>,
    carried: &mut HashSet<String>,
    by_rel: &HashMap<String, usize>,
    files: &[crate::walk::WalkedFile],
) -> Vec<crate::walk::WalkedFile> {
    let mut batch: Vec<crate::walk::WalkedFile> = rels
        .into_iter()
        .filter_map(|rel| take_fresh(&rel, carried, by_rel, files))
        .collect();
    batch.sort_by(|a, b| a.rel.cmp(&b.rel));
    batch
}

/// Stderr notice for the files skipped by the 1 MiB walk cap, empty when
/// none. It rides the stderr half `run_build` returns (the shared
/// `ArmOut.stderr` channel) instead of `eprintln!`, so the MCP surface keeps
/// the notice in its own output contract instead of leaking it into the
/// server process's stderr.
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

/// Run-level options and start timestamp shared by the build phases.
///
/// `force` is the CLI escape hatch: it bypasses the parse gate. The previous
/// index is skipped for `--force` and for internal full rebuilds, which keep
/// the gate so a broken tree cannot publish a bad index just because it was
/// rebuilt.
struct BuildOpts {
    force: bool,
    max_parse_error_rate: f64,
    started: Instant,
    walk_secs: f64,
}

/// Walk classification: unchanged (carried), hash-carried mtime refresh, and
/// files that need extraction.
struct Classified {
    carried: HashSet<String>,
    mtime_updates: HashMap<String, i64>,
    fresh: Vec<crate::walk::WalkedFile>,
    /// Files whose bytes changed on disk (modified or newly added), captured
    /// before propagation and gap healing add derived re-extractions.
    /// Repo-local memory hints are scoped to this set: a propagated caller was
    /// not edited, so its guarding notes are not this build's concern.
    changed_paths: HashSet<String>,
}

/// Fresh extraction output plus its counters. `rows`, `extractions`, and
/// `Classified.fresh` stay index-aligned: every absorbed batch appends to all
/// three, so `file_idx` is a valid index into the other two.
struct FreshExtract {
    rows: Vec<crate::db::FilesRow>,
    extractions: Vec<crate::extract::FileExtraction>,
    error_files: usize,
    secs: f64,
}

/// Per-phase wall timings for the final stats line.
struct PhaseSecs {
    parse: f64,
    extract: f64,
    db: f64,
}

/// Authoritative SQL totals for the final stats line.
struct MetaTotals {
    sym_total: i64,
    edge_total: i64,
    perr_total: i64,
    unres_total: i64,
}

/// Walked and classified build state, before extraction starts.
struct BuildPrep {
    opts: BuildOpts,
    stats: crate::walk::WalkStats,
    /// `rel -> position in stats.files`, built once so classification,
    /// propagation, and gap healing share one index instead of rebuilding it
    /// per phase.
    by_rel: HashMap<String, usize>,
    root: PathBuf,
    old: Option<rusqlite::Connection>,
    old_map: HashMap<String, crate::db::FileStat>,
    cls: Classified,
    /// Previous-index files recorded with a parse error. The parse gate counts
    /// the still-carried members of this set directly, so a file healed or
    /// propagated into the fresh batch is counted exactly once (its error
    /// arrives through `FreshExtract`).
    old_error_paths: HashSet<String>,
    /// Largest previous ids: new rows allocate above them, so a preserved id
    /// can never collide with an allocated one.
    max_old_file_id: i64,
    max_old_sym_id: i64,
}

impl BuildPrep {
    /// Parse-error files still carried from the previous index. Computed at the
    /// call site (not accumulated across batches) so no subtraction can drift
    /// from the truth.
    fn carried_errors(&self) -> usize {
        self.cls
            .carried
            .iter()
            .filter(|rel| self.old_error_paths.contains(rel.as_str()))
            .count()
    }

    /// Indexed paths that no longer exist on disk.
    fn deleted_paths(&self) -> Vec<String> {
        let mut deleted: Vec<String> = self
            .old_map
            .keys()
            .filter(|rel| !self.by_rel.contains_key(rel.as_str()))
            .cloned()
            .collect();
        deleted.sort();
        deleted
    }

    fn delta_rels(&self) -> Vec<String> {
        self.cls.fresh.iter().map(|f| f.rel.clone()).collect()
    }
}

/// Resolve, load, and write one build. Each phase owns its slice of the
/// pipeline; `run_locked` keeps the lock and the parse gate, and
/// `finish_index` resolves, writes, and journals. Returns the stdout line,
/// the stderr hints, and the indexed file count (the build's journaled
/// `shown`).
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
    // Refuse tracked state before the lock is acquired: lock setup deletes
    // index.db.new and rewrites build.lock, so a denied build must not mutate
    // committed files.
    crate::db::reject_tracked_eg_dir(&root)?;
    let lock = crate::db::BuildLock::acquire(&root)?;
    run_locked(&root, &lock, force, force, max_parse_error_rate, started)
}

/// One build with the lock already held. `ignore_old` skips the previous
/// index; `force` additionally bypasses the parse gate (CLI `--force`).
fn run_locked(
    root: &Path,
    lock: &crate::db::BuildLock,
    ignore_old: bool,
    force: bool,
    max_parse_error_rate: f64,
    started: Instant,
) -> Result<(String, String, usize)> {
    match build_once(root, lock, ignore_old, force, max_parse_error_rate, started)? {
        BuiltOutcome::Done(written) => Ok(written),
        BuiltOutcome::NeedsFullRebuild => {
            // prep and the extraction are already dropped here: the fallback
            // builds its own state instead of carrying a stale delta.
            run_full_rebuild_locked(root, lock, max_parse_error_rate, started)
        }
    }
}

/// One pass over the corpus with its own prep and extraction state, so the
/// caller can drop both before rerunning the whole build.
fn build_once(
    root: &Path,
    lock: &crate::db::BuildLock,
    ignore_old: bool,
    force: bool,
    max_parse_error_rate: f64,
    started: Instant,
) -> Result<BuiltOutcome> {
    let mut prep = prepare_build(root, ignore_old, force, max_parse_error_rate, started)?;
    if let Some(line) = no_op_line(&prep)? {
        return Ok(BuiltOutcome::Done((
            line,
            skipped_notice(&prep.stats),
            prep.stats.files.len(),
        )));
    }
    let t0 = Instant::now();
    let mut fe = extract_units(&prep.cls.fresh, 0)?;
    let plan_started = Instant::now();
    let planned = match plan_build(&mut prep, &mut fe)? {
        PlanOutcome::Planned(planned) => *planned,
        PlanOutcome::NeedsFullRebuild => return Ok(BuiltOutcome::NeedsFullRebuild),
    };
    let resolve_secs = plan_started.elapsed().as_secs_f64();
    let parse_secs = t0.elapsed().as_secs_f64();
    parse_gate(&prep, &fe)?;
    match finish_index(&mut prep, fe, planned, parse_secs, resolve_secs, lock)? {
        FinishOutcome::Written(stdout, stderr, shown) => {
            Ok(BuiltOutcome::Done((stdout, stderr, shown)))
        }
        FinishOutcome::NeedsFullRebuild => Ok(BuiltOutcome::NeedsFullRebuild),
    }
}

/// Outcome of one build pass: a finished stats line, or the signal to rebuild
/// the whole corpus under the lock already held.
enum BuiltOutcome {
    Done((String, String, usize)),
    NeedsFullRebuild,
}

/// Whole-corpus rebuild with the lock already held. Never re-enters
/// `run_build`: a second `BuildLock::acquire` would exit `4` while this process
/// still holds the first. The parse gate stays active.
fn run_full_rebuild_locked(
    root: &Path,
    lock: &crate::db::BuildLock,
    max_parse_error_rate: f64,
    started: Instant,
) -> Result<(String, String, usize)> {
    run_locked(root, lock, true, false, max_parse_error_rate, started)
}

fn parse_gate(prep: &BuildPrep, fe: &FreshExtract) -> Result<()> {
    // Parse-quality gate (CUJ8): rate over ALL files, abort before DB work.
    // The carried side is counted from the previous index's parse status over
    // the remaining carried set; re-extracted files contribute through `fe`.
    let total_files = prep.stats.files.len();
    let error_files = fe.error_files + prep.carried_errors();
    if total_files > 0 && !prep.opts.force {
        let rate = error_files as f64 / total_files as f64;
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
mod diff;
mod extract;
mod meta;
mod plan;
mod write;

use diff::*;
use extract::*;
use plan::*;
use write::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{remove_tree, temp_root, write_file};

    /// A parse-error file that still exposes one unresolved call site.
    const TANGLED: &[u8] =
        b"def outer():\n    return helper()\n\ndef tangled():\n    if True\n        pass\n";

    #[test]
    fn b1_dropped_edges_triggers_run_full_rebuild_locked() {
        use crate::db::{
            attach_old_index, carry_forward_edges_and_exports, carry_forward_prefix, create_fresh,
            CarryRow,
        };

        // Old index: a carried file with an edge into a second file's symbol.
        let old_dir = temp_root("b1-drop-old");
        {
            let old = create_fresh(&old_dir).unwrap();
            old.execute_batch(
                "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes)
                 VALUES (1, 'carried.py', 1, 10, 0, 'ok', 0),
                        (2, 'changed.py', 1, 10, 0, 'ok', 0);
                 INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end)
                 VALUES (1, 'function', 'kept', 'carried.kept', 1, 'carried.py', 1, 1),
                        (2, 'function', 'gone', 'changed.gone', 2, 'changed.py', 1, 1);
                 INSERT INTO edges(id, src_id, dst_id, dst_name, kind, confidence, site_line)
                 VALUES (1, 1, 2, 'changed.gone', 'calls', 'EXTRACTED', 1);",
            )
            .unwrap();
        }
        crate::db::publish_new_index(&old_dir).unwrap();

        // New index: the carried file is copied, but the delta dropped the
        // destination symbol. The guard must report the orphaned edge.
        let new_dir = temp_root("b1-drop-new");
        let new = create_fresh(&new_dir).unwrap();
        attach_old_index(&new, &old_dir).unwrap();
        new.execute_batch("BEGIN").unwrap();
        carry_forward_prefix(
            &new,
            &[CarryRow {
                rel: "carried.py".into(),
                old_mtime: 10,
                size: 1,
                current_mtime: 10,
            }],
        )
        .unwrap();
        let drops = carry_forward_edges_and_exports(&new).unwrap();
        assert_eq!(drops.edges, 1, "the orphaned carried edge must be counted");
        assert!(drops.any());
        let copied: i64 = new
            .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0))
            .unwrap();
        assert_eq!(copied, 0, "no orphaned edge may be copied");
        drop(new);

        // The fallback itself: a whole rebuild that does not re-acquire the
        // lock this process already holds (which would exit 4).
        let repo = temp_root("b1-drop-fallback");
        write_file(
            repo.join("a.py"),
            b"def a():
    return 1
",
        )
        .unwrap();
        let lock = crate::db::BuildLock::acquire(&repo).unwrap();
        let (line, _, shown) =
            run_full_rebuild_locked(&repo, &lock, 0.05, Instant::now()).expect("fallback build");
        assert_eq!(shown, 1, "{line}");
        assert!(line.contains("files=1"), "{line}");
        drop(lock);
        remove_tree(&old_dir);
        remove_tree(&new_dir);
        remove_tree(&repo);
    }

    #[test]
    fn parse_gate_does_not_double_count_healed_errors() {
        let root = temp_root("parse-gate-heal");
        write_file(root.join("bad.py"), TANGLED).unwrap();
        write_file(root.join("a.py"), b"def alpha():\n    return 1\n").unwrap();
        write_file(root.join("b.py"), b"def beta():\n    return 2\n").unwrap();
        write_file(root.join("c.py"), b"def gamma():\n    return 3\n").unwrap();
        // Seed the index: one of four files carries a parse error.
        run_build(Some(&root), false, 0.9).unwrap();

        // `helper` is new, so the carried parse-error file heals and re-extracts.
        // Its error must count once (fresh side), not twice.
        write_file(
            root.join("a.py"),
            b"def helper():\n    return 0\n\ndef alpha():\n    return 1\n",
        )
        .unwrap();
        let (line, _, _) =
            run_build(Some(&root), false, 0.3).expect("true rate 1/4 is under the 0.3 threshold");
        assert!(line.contains("parse_errors=1"), "{line}");

        // Negative control: the gate still enforces the true rate.
        write_file(root.join("b.py"), b"def beta(:\n    pass\n").unwrap();
        let err = run_build(Some(&root), false, 0.3).unwrap_err();
        assert_eq!(err.exit_code(), 7, "{err}");
        remove_tree(&root);
    }
}
