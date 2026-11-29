//! Regression tests for the audit baseline sufficiency gate (C-1) and the
//! audit tool taxonomy (I-8).

use super::*;
use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Seeds `.engram/usage.log` with JSONL lines, mirroring the live journal
/// writer's output. All fs writes go through `db::test_support`.
fn seed(name: &str, lines: &[String]) -> std::path::PathBuf {
    let root = temp_root(name);
    make_dir_all(root.join(".engram")).unwrap();
    write_file(
        root.join(".engram/usage.log"),
        format!("{}\n", lines.join("\n")).as_bytes(),
    )
    .unwrap();
    root
}

/// One successful journal entry at an exact timestamp.
fn line(root: &std::path::Path, ts: i64, latency_us: i64) -> String {
    serde_json::json!({
        "ts": ts,
        "tool": "callers",
        "exit_code": 0,
        "result_count": 1,
        "shown": 1,
        "latency_us": latency_us,
        "repo": root.to_string_lossy(),
    })
    .to_string()
}

/// 24 successful `callers` entries spread over 4 distinct days inside the
/// baseline window (`[b_start, w_start)`), satisfying the 20-success/3-day
/// floor.
fn baseline_window_lines(root: &std::path::Path, b_start: i64) -> Vec<String> {
    (0..24)
        .map(|i| {
            let ts = b_start + (i / 6) * 86_400 + 3_600;
            line(root, ts, 1_000)
        })
        .collect()
}

#[test]
fn baseline_sufficient_when_journal_precedes_baseline_start() {
    let now = 1_800_000_000;
    let b_start = now - 60 * 86_400;
    let root = temp_root("audit-baseline-ok");
    // Pre-window history proves the journal covers the window start. No
    // boundary entry on purpose: the baseline bucket only admits entries at
    // or after `b_start`, so seeding one there would let the pre-fix formula
    // (clipping from the bucket's own oldest) pass this test vacuously.
    let mut lines = vec![line(&root, b_start - 86_400, 1_000)];
    lines.extend(baseline_window_lines(&root, b_start));
    let root = seed("audit-baseline-ok", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 30, 30).unwrap();
    assert!(
        !data.baseline.clipped,
        "clipped with journal history at {}",
        data.baseline.start_ts
    );
    assert!(
        data.baseline.sufficient,
        "insufficient: {} successes over {} days",
        data.baseline.successful_calls, data.baseline.active_days
    );
    remove_tree(&root);
}

#[test]
fn baseline_clipped_when_journal_starts_inside_baseline_window() {
    let now = 1_800_000_000;
    let b_start = now - 60 * 86_400;
    let root = temp_root("audit-baseline-clipped");
    // Same 24 entries, but nothing at or before `b_start`: the journal
    // cannot prove coverage of the window's start.
    let lines = baseline_window_lines(&root, b_start);
    let root = seed("audit-baseline-clipped", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 30, 30).unwrap();
    assert!(
        data.baseline.clipped,
        "not clipped: oldest journal entry precedes the baseline start"
    );
    assert!(
        !data.baseline.sufficient,
        "sufficient despite clipping: {} successes over {} days",
        data.baseline.successful_calls, data.baseline.active_days
    );
    remove_tree(&root);
}

/// Strict-`>` boundary pin: an entry exactly at `b_start` is inside the
/// baseline bucket (`ts >= b_start` admission) and must not count as
/// clipping. Seeding nothing before `b_start` makes this journal fail under
/// both mutations of the clipping source: a `>=` comparison flags the
/// boundary entry itself, and reading the baseline bucket's own oldest
/// (`b_start + 3600` here instead of the coverage-wide `b_start`) reports
/// coverage loss that pre-window history alone proves absent.
#[test]
fn baseline_boundary_entry_at_b_start_is_not_clipping() {
    let now = 1_800_000_000;
    let b_start = now - 60 * 86_400;
    let root = temp_root("audit-baseline-boundary");
    let mut lines = vec![
        // The only coverage-wide signal: the journal starts exactly at
        // `b_start`, so nothing was rotated away from the window's start.
        line(&root, b_start, 1_000),
    ];
    lines.extend(baseline_window_lines(&root, b_start));
    let root = seed("audit-baseline-boundary", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 30, 30).unwrap();
    assert!(
        !data.baseline.clipped,
        "clipped with the oldest entry exactly at the baseline start: {}",
        data.baseline.start_ts
    );
    assert!(
        data.baseline.sufficient,
        "insufficient: {} successes over {} days",
        data.baseline.successful_calls, data.baseline.active_days
    );
    remove_tree(&root);
}

/// I-8: the audit tool taxonomy tracks the journal writer's tool set, so a
/// newly classified tool can never fall back to `other` again.
#[test]
fn canonical_tool_recognizes_audit_and_mem_reindex() {
    use super::canonical_tool;
    assert_eq!(canonical_tool("audit"), "audit");
    assert_eq!(canonical_tool("mem_reindex"), "mem_reindex");
    // Every priced tool and every deliberately unpriced tool maps to itself.
    for tool in [
        "build",
        "callers",
        "callees",
        "context",
        "path",
        "impact",
        "imports",
        "search",
        "reuse",
        "symbols",
        "doctor",
        "usage",
        "unresolved",
        "stats",
        "mem_write",
        "mem_touch",
        "mem_query",
        "mem_get",
        "mem_delete",
        "mem_gc",
        "mem_export",
        "mem_import",
    ] {
        assert_eq!(canonical_tool(tool), tool, "{tool} must stay itself");
    }
    assert_eq!(canonical_tool("not-a-tool"), "other");
}

/// One successful entry for the classification assertions.
fn entry(tool: &str) -> super::Entry {
    super::Entry {
        tool: tool.to_string(),
        exit_code: 0,
        result_count: 1,
        shown: 1,
        latency_us: Some(100),
        ts: 1_800_000_000,
        repo: std::path::PathBuf::from("/tmp/eg-audit-taxonomy"),
        stale: false,
        build_mode: None,
    }
}

#[test]
fn metrics_routes_mem_export_and_mem_reindex() {
    let mut metrics = Metrics::default();
    metrics.add(&entry("mem_export"));
    assert_eq!(metrics.mem_reads, 1, "an export reads the store");
    assert_eq!(metrics.mem_writes, 0);

    let mut metrics = Metrics::default();
    metrics.add(&entry("mem_reindex"));
    assert_eq!(metrics.mem_writes, 1, "a reindex mutates derived state");
    assert_eq!(metrics.mem_reads, 0);
}

#[test]
fn global_folds_worktree_and_drops_ephemeral() {
    use crate::db::test_support as ts;
    let m = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/eg-wt-test");
    ts::remove_tree(&m);
    ts::make_dir_all(m.join(".git/worktrees/w")).unwrap();
    let (wt, s) = (ts::temp_root("awt"), ts::temp_root("asc"));
    ts::write_file(
        wt.join(".git"),
        format!("gitdir: {}/.git/worktrees/w\n", m.display()).as_bytes(),
    )
    .unwrap();
    let p = |d: &Path, w, r: Option<&Path>| {
        let mut cache = HashMap::new();
        let canon = r.map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
        let line = format!(
            r#"{{"ts":10,"tool":"callers","exit_code":0,"repo":"{}","worktree":{w}}}"#,
            d.display()
        );
        parse_line(&line, 20, r, canon.as_deref(), &mut cache)
    };
    let e = std::fs::canonicalize(&m).unwrap();
    assert!(matches!(p(&wt, true, None), LineOutcome::Valid(x) if x.repo == e));
    assert!(matches!(p(&s, false, None), LineOutcome::DeadRepo));
    assert!(matches!(p(&s, false, Some(&s)), LineOutcome::Valid(_)));
    [&m, &wt, &s].into_iter().for_each(ts::remove_tree);
}

#[test]
fn exit_1_empty_tracks_counters_without_success_or_latency() {
    let mut m = Metrics::default();
    for (tool, latency) in [
        ("callers", Some(5000)),
        ("search", Some(4000)),
        ("mem_query", Some(3000)),
    ] {
        m.add(&Entry {
            tool: tool.into(),
            exit_code: 1,
            result_count: 0,
            shown: 0,
            latency_us: latency,
            ts: 100,
            repo: PathBuf::from("/tmp/r"),
            stale: false,
            build_mode: None,
        });
    }
    assert_eq!(
        (
            m.entries,
            m.successes,
            m.savings,
            m.nav_empty,
            m.search_empty,
            m.mem_query_empty,
            m.mem_reads
        ),
        (3, 0, 0, 1, 1, 1, 1)
    );
    assert!(m.tools["callers"].latencies_ms.is_empty() && m.tools["callers"].empty == 1);
}

/// One build journal line with an optional `build.mode`.
fn build_line(root: &std::path::Path, ts: i64, latency_us: i64, mode: Option<&str>) -> String {
    let mut value = serde_json::json!({
        "ts": ts,
        "tool": "build",
        "exit_code": 0,
        "result_count": 1,
        "shown": 1,
        "latency_us": latency_us,
        "repo": root.to_string_lossy(),
    });
    if let Some(mode) = mode {
        value["build"] = serde_json::json!({ "mode": mode, "delta_files": 1 });
    }
    value.to_string()
}

#[test]
fn b1_audit_stratified_and_legacy_buckets() {
    let now = 1_800_000_000;
    let root = temp_root("audit-build-modes");
    let mut lines = Vec::new();
    for i in 0..21 {
        lines.push(build_line(&root, now - 600 + i, 100_000, Some("noop")));
        lines.push(build_line(&root, now - 600 + i, 400_000, Some("delta")));
        lines.push(build_line(&root, now - 600 + i, 700_000, Some("full")));
        // Legacy line: no `build` object at all.
        lines.push(build_line(&root, now - 600 + i, 900_000, None));
    }
    // An unknown mode is not a shape the audit trusts; it joins the legacy
    // bucket instead of inventing a budget.
    lines.push(build_line(&root, now - 10, 800_000, Some("bogus")));
    let root = seed("audit-build-modes", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 30, 30).unwrap();

    let tools = &data.window_metrics.tools;
    // The legacy bucket holds the 21 shapeless lines plus the unknown-mode one.
    for (bucket, samples, latency) in [
        ("build:noop", 21, 100.0),
        ("build:delta", 21, 400.0),
        ("build:full", 21, 700.0),
        ("build", 22, 900.0),
    ] {
        let agg = tools.get(bucket).unwrap_or_else(|| panic!("{bucket}"));
        assert_eq!(agg.latencies_ms.len(), samples, "{bucket}");
        assert_eq!(agg.p95(), latency, "{bucket}");
    }
    // The unknown-mode line has no `build:<mode>` bucket of its own.
    assert!(!tools.contains_key("build:bogus"), "{:?}", tools.keys());
    // Tool-level pricing and counters stay on the plain name.
    assert_eq!(tools.get("build").map(|a| a.calls), Some(22));
    remove_tree(&root);
}
