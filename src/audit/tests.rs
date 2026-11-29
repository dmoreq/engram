use super::checks::{data_status, evaluate, overall_status, Status};
use super::collect::{collect, Mode};
use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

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

fn line(root: &std::path::Path, now: i64, tool: &str, exit: i64, results: i64) -> String {
    serde_json::json!({
        "ts": now - 120,
        "tool": tool,
        "exit_code": exit,
        "result_count": results,
        "shown": results,
        "repo": root.to_string_lossy(),
    })
    .to_string()
}

fn check<'a>(checks: &'a [super::checks::CheckResult], id: &str) -> &'a super::checks::CheckResult {
    checks.iter().find(|c| c.id == id).unwrap()
}

#[test]
fn zero_empty_results_is_a_pass_not_insufficient() {
    let now = 1_800_000_000;
    let root = temp_root("audit-empty");
    let lines: Vec<String> = (0..12).map(|_| line(&root, now, "callers", 0, 3)).collect();
    let root = seed("audit-empty", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    let c = check(&checks, "quality.empty_results");
    assert_eq!(c.status, Status::Pass, "{:?}", c.message);
    assert_eq!(c.value, Some(0.0));
    remove_tree(&root);
}

#[test]
fn navigation_share_counts_successes_only() {
    let now = 1_800_000_000;
    let root = temp_root("audit-nav");
    let mut lines: Vec<String> = (0..20).map(|_| line(&root, now, "callers", 0, 2)).collect();
    lines.extend((0..20).map(|_| line(&root, now, "callers", 1, 0)));
    let root = seed("audit-nav", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    let c = check(&checks, "adoption.navigation");
    assert_eq!(c.value, Some(1.0));
    assert_eq!(c.status, Status::Pass);
    remove_tree(&root);
}

#[test]
fn malformed_and_invalid_lines_are_counted_separately() {
    let now = 1_800_000_000;
    let root = temp_root("audit-bad");
    let mut lines = vec![
        "not json".to_string(),
        serde_json::json!({"ts": now, "tool": "callers", "exit_code": 99,
            "repo": root.to_string_lossy()})
        .to_string(),
        line(&root, now, "callers", 0, 1),
    ];
    lines.push(line(&root, now, "callers", 0, 1));
    let root = seed("audit-bad", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    assert_eq!(data.coverage.malformed_lines, 1);
    assert_eq!(data.coverage.invalid_lines, 1);
    assert_eq!(data.coverage.window_entries, 2);
    remove_tree(&root);
}

#[test]
fn critical_dominates_and_insufficient_never_becomes_pass() {
    let checks = vec![
        super::checks::CheckResult {
            id: "a",
            dimension: "x",
            status: Status::Insufficient,
            value: None,
            unit: "count",
            floor: None,
            baseline: None,
            threshold: super::checks::Threshold {
                warn: None,
                critical: None,
                direction: "lower_is_better",
                multiplier: None,
            },
            action: "none",
            repo_alias: None,
            message: String::new(),
        },
        super::checks::CheckResult {
            id: "b",
            dimension: "x",
            status: Status::Critical,
            value: None,
            unit: "count",
            floor: None,
            baseline: None,
            threshold: super::checks::Threshold {
                warn: None,
                critical: None,
                direction: "lower_is_better",
                multiplier: None,
            },
            action: "none",
            repo_alias: None,
            message: String::new(),
        },
    ];
    assert_eq!(overall_status(&checks), Status::Critical);
    let data = collect(&Mode::Local(temp_root("audit-status")), 1_800_000_000, 7, 7).unwrap();
    assert_eq!(data_status(&data, &checks), "insufficient");
}

#[test]
fn alias_is_stable_and_path_free() {
    let a = super::repo_alias(std::path::Path::new("/a/repo"));
    let b = super::repo_alias(std::path::Path::new("/a/repo"));
    assert_eq!(a, b);
    assert!(a.starts_with("repo-"));
    assert_eq!(a.len(), 21);
    assert!(!a.contains('/'));
}

#[test]
fn audit_root_resolution_follows_reporef_for_subdirectories() {
    use crate::repo::RepoRef;
    // The error-mapping rule is asserted at the resolution level: a `--root`
    // subdirectory resolves to its git repository, so journal lines recorded
    // under the repo root survive `same_root` filtering.
    let outer = temp_root("audit-reporef-subdir");
    make_dir_all(outer.join(".git")).unwrap();
    let sub = outer.join("src");
    make_dir_all(&sub).unwrap();
    let resolved = RepoRef::resolve(Some(&sub)).unwrap();
    let expected = std::fs::canonicalize(&outer).unwrap_or_else(|_| outer.clone());
    assert_eq!(resolved.root(), expected);

    // An explicit root that cannot resolve keeps its usage error (exit 2);
    // only the no-explicit-root branch maps failures to the exit-1 hint.
    let err = RepoRef::resolve(Some(std::path::Path::new("/"))).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    remove_tree(&outer);
}

fn line_at(
    root: &std::path::Path,
    ts: i64,
    tool: &str,
    exit: i64,
    results: i64,
    stale: bool,
) -> String {
    serde_json::json!({
        "ts": ts,
        "tool": tool,
        "exit_code": exit,
        "result_count": results,
        "shown": results,
        "stale": stale,
        "repo": root.to_string_lossy(),
    })
    .to_string()
}

#[test]
fn process_checks_pass_on_clean_log_and_do_not_create_memory_db() {
    let now = 1_800_000_000;
    let root = temp_root("audit-proc-clean");
    let core_tools: Vec<&str> = crate::service::TOOL_SPECS
        .iter()
        .filter(|t| t.core)
        .map(|t| t.name)
        .collect();
    let mut lines = Vec::new();
    for i in 0..55 {
        let tool = core_tools[i % core_tools.len()];
        lines.push(line_at(&root, now - 500 + i as i64 * 5, tool, 0, 2, false));
    }
    let root = seed("audit-proc-clean", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    assert_eq!(
        check(&checks, "process.repeat_query_loop").status,
        Status::Pass
    );
    assert_eq!(check(&checks, "process.stale_burst").status, Status::Pass);
    assert_eq!(
        check(&checks, "process.unused_core_tools").status,
        Status::Pass
    );
    assert!(!root.join(".engram/memory.db").exists());
    remove_tree(&root);
}

#[test]
fn process_repeat_query_loop_detects_burst_and_ignores_spread_misses() {
    let now = 1_800_000_000;
    let root = temp_root("audit-proc-loop");
    let spread = vec![
        line_at(&root, now - 500, "search", 1, 0, false),
        line_at(&root, now - 400, "search", 1, 0, false),
        line_at(&root, now - 300, "search", 1, 0, false),
        line_at(&root, now - 200, "callers", 0, 2, false),
    ];
    let root = seed("audit-proc-loop", &spread);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    assert_eq!(
        check(&checks, "process.repeat_query_loop").status,
        Status::Pass
    );

    let burst = vec![
        line_at(&root, now - 100, "search", 1, 0, false),
        line_at(&root, now - 85, "search", 1, 0, false),
        line_at(&root, now - 70, "search", 1, 0, false),
    ];
    let root = seed("audit-proc-loop", &burst);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    let c = check(&checks, "process.repeat_query_loop");
    assert_eq!(c.status, Status::Warn);
    assert_eq!(c.value, Some(1.0));
    remove_tree(&root);
}

#[test]
fn process_stale_burst_detects_four_stale_queries_and_resets_on_build() {
    let now = 1_800_000_000;
    let root = temp_root("audit-proc-stale");
    let reset_by_build = vec![
        line_at(&root, now - 100, "callers", 0, 1, true),
        line_at(&root, now - 90, "callees", 0, 1, true),
        line_at(&root, now - 80, "context", 0, 1, true),
        line_at(&root, now - 70, "build", 0, 1, false),
        line_at(&root, now - 60, "callers", 0, 1, true),
    ];
    let root = seed("audit-proc-stale", &reset_by_build);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    assert_eq!(check(&checks, "process.stale_burst").status, Status::Pass);

    let burst = vec![
        line_at(&root, now - 100, "callers", 0, 1, true),
        line_at(&root, now - 90, "callees", 0, 1, true),
        line_at(&root, now - 80, "context", 0, 1, true),
        line_at(&root, now - 70, "impact", 0, 1, true),
    ];
    let root = seed("audit-proc-stale", &burst);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    let c = check(&checks, "process.stale_burst");
    assert_eq!(c.status, Status::Warn);
    assert_eq!(c.value, Some(1.0));
    remove_tree(&root);
}

#[test]
fn process_unused_core_tools_warns_above_fifty_calls_and_guides_profile() {
    let now = 1_800_000_000;
    let root = temp_root("audit-proc-unused");
    let lines: Vec<String> = (0..52)
        .map(|i| line_at(&root, now - 500 + i, "callers", 0, 2, false))
        .collect();
    let root = seed("audit-proc-unused", &lines);
    let data = collect(&Mode::Local(root.clone()), now, 7, 7).unwrap();
    let checks = evaluate(&data);
    let c = check(&checks, "process.unused_core_tools");
    assert_eq!(c.status, Status::Warn);
    assert!(
        c.message.contains("active MCP profile"),
        "msg: {}",
        c.message
    );
    remove_tree(&root);
}
