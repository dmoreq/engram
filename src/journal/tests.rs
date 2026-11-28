//! Unit tests for the usage journal, extracted so `journal.rs` stays within
//! the repository's file-size cap.

use super::*;
use crate::db::test_support::{make_dir_all, remove_tree, write_file};

#[test]
fn rotate_moves_log_aside_past_threshold() {
    let dir = crate::db::temp_root("journal");
    let path = dir.join("usage.log");
    write_file(&path, b"1234567").unwrap();
    rotate_if_needed(&path, 5);
    assert!(!path.exists());
    assert_eq!(fs::read(dir.join("usage.log.1")).unwrap(), b"1234567");
    rotate_if_needed(&path, 5); // absent -> no-op
    remove_tree(&dir);
}

#[test]
fn extract_fields_round_trip() {
    let line = "{\"ts\":1,\"surface\":\"cli\",\"tool\":\"callers\",\"args\":{\"name\":\"a\"},\"result_count\":3,\"shown\":3,\"total\":3,\"ambiguous\":1,\"exit_code\":0,\"latency_us\":9800,\"stale\":false,\"engram_version\":\"0.1.0\"}";
    let f = parse_usage_line(line).unwrap();
    assert_eq!(f.tool, "callers");
    assert_eq!(f.result_count, 3);
    assert_eq!(f.ambiguous, 1);
    assert_eq!(f.latency_us, Some(9800));
    assert!(!f.stale);
    // Lines without optional keys keep working.
    let legacy = parse_usage_line(
        "{\"ts\":1,\"surface\":\"cli\",\"tool\":\"callers\",\"result_count\":1,\"exit_code\":0}",
    )
    .unwrap();
    assert_eq!(legacy.tool, "callers");
    assert_eq!(legacy.latency_us, None);
    assert_eq!(legacy.shown, None);
    let zero = parse_usage_line(r#"{"tool":"callers","shown":0,"exit_code":0}"#).unwrap();
    assert_eq!(zero.shown, Some(0));
}

#[test]
fn usage_parsing_unescapes_quoted_text() {
    let line = r#"{"tool":"search","args":{"terms":"say \"run\" \\ now"},"result_count":2,"exit_code":0,"latency_us":1200,"stale":true,"ambiguous":3}"#;
    let f = parse_usage_line(line).unwrap();
    assert_eq!(f.tool, "search");
    assert_eq!(f.result_count, 2);
    assert_eq!(f.latency_us, Some(1200));
    assert!(f.stale);
    assert_eq!(f.ambiguous, 3);
}

#[test]
fn summary_quality_splits_empty_and_cap() {
    let root = crate::db::temp_root("journal-quality");
    make_dir_all(root.join(".engram")).unwrap();
    let repo = root.to_string_lossy();
    let lines = [
        format!(
            r#"{{"tool":"callers","repo":"{repo}","result_count":2,"shown":2,"total":2,"exit_code":0,"latency_us":1000}}"#
        ),
        format!(
            r#"{{"tool":"callers","repo":"{repo}","result_count":0,"shown":0,"total":0,"exit_code":0,"latency_us":2000}}"#
        ),
        format!(
            r#"{{"tool":"callers","repo":"{repo}","result_count":0,"shown":0,"total":0,"exit_code":2,"latency_us":3000}}"#
        ),
        format!(
            r#"{{"tool":"callers","repo":"{repo}","result_count":50,"shown":50,"total":60,"exit_code":0,"latency_us":4000}}"#
        ),
    ];
    let lines = lines.iter().map(|l| l.as_str()).collect::<Vec<_>>();
    write_file(usage_log_path(&root), lines.join("\n").as_bytes()).unwrap();

    let default = summary(&root, false).unwrap().join("\n");
    assert!(
        default.contains("callers: 4 calls, errors=0 empty=2 stale=0 ambiguous=0"),
        "{default}"
    );
    assert!(!default.contains("empty_ok"), "{default}");

    let quality = summary(&root, true).unwrap().join("\n");
    assert!(quality.contains("empty_ok=1 (25.0%)"), "{quality}");
    assert!(quality.contains("empty_error=1"), "{quality}");
    assert!(quality.contains("capped=1"), "{quality}");
    remove_tree(&root);
}

#[test]
fn env_tag_trims_and_caps_at_64() {
    // Safety: test-only env mutation, single-threaded test binary section.
    std::env::set_var("ENGRAM_TEST_TAG", "  r1-task-1  ");
    assert_eq!(env_tag(&["ENGRAM_TEST_TAG"]), "r1-task-1");
    std::env::set_var("ENGRAM_TEST_TAG", "x".repeat(100));
    assert_eq!(env_tag(&["ENGRAM_TEST_TAG"]).len(), 64);
    std::env::remove_var("ENGRAM_TEST_TAG");
    assert_eq!(env_tag(&["ENGRAM_TEST_TAG"]), "");
}

#[cfg(unix)]
#[test]
fn prune_preserves_owner_only_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::db::temp_root("journal-prune-mode");
    let log = dir.join("usage.log");
    write_file(
        &log,
        b"{\"tool\":\"build\",\"repo\":\"/missing/repo\",\"worktree\":true}\n",
    )
    .unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(prune_stale_entries(&log).unwrap(), 1);
    let mode = fs::metadata(&log).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    remove_tree(&dir);
}

#[cfg(unix)]
#[test]
fn prune_refuses_symlinked_log() {
    let dir = crate::db::temp_root("journal-prune-link");
    let target = dir.join("user-config.json");
    write_file(&target, b"{\"theme\":\"dark\"}\n").unwrap();
    let log = dir.join("usage.log");
    std::os::unix::fs::symlink(&target, &log).unwrap();
    let pruned = prune_stale_entries(&log).unwrap();
    assert_eq!(pruned, 0);
    assert_eq!(fs::read(&target).unwrap(), b"{\"theme\":\"dark\"}\n");
    remove_tree(&dir);
}

#[cfg(unix)]
#[test]
fn append_refuses_symlinked_log_and_directory() {
    let dir = crate::db::temp_root("journal-link");
    let target = dir.join("target.txt");
    write_file(&target, b"keep").unwrap();
    let log = dir.join("usage.log");
    std::os::unix::fs::symlink(&target, &log).unwrap();
    append_line(&log, "line\n");
    assert_eq!(fs::read(&target).unwrap(), b"keep");

    // A symlinked `.engram` directory must not redirect the write either.
    let outside = dir.join("outside");
    make_dir_all(&outside).unwrap();
    let linked_root = dir.join("repo");
    make_dir_all(&linked_root).unwrap();
    std::os::unix::fs::symlink(&outside, linked_root.join(".engram")).unwrap();
    append_line(&linked_root.join(".engram/usage.log"), "line\n");
    assert!(!outside.join("usage.log").exists());
    remove_tree(&dir);
}

#[test]
fn agent_detection_and_tagging() {
    set_agent_context("custom-agent");
    assert_eq!(detect_agent(), "custom-agent");

    let line = r#"{"tool":"symbols","exit_code":0,"agent":"antigravity","worktree":false}"#;
    let f = parse_usage_line(line).unwrap();
    assert_eq!(f.agent.as_deref(), Some("antigravity"));
}
