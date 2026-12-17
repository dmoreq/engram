//! Integration tests for Journal v2 clean-break reset and `usage.rollup.jsonl` compaction.

use std::process::Command;

fn make_temp_repo(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("eg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, body) in files {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }
    root
}

#[test]
fn journal_v2_resets_v1_log_and_compacts_old_entries() {
    let root = make_temp_repo(
        "v2-reset",
        &[("src/lib.py", "def alpha(x):\n    return x + 1\n")],
    );
    let bin = env!("CARGO_BIN_EXE_eg");

    let build = Command::new(bin)
        .args(["build", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(build.status.success());

    let log_path = root.join(".engram/usage.log");
    // Write a v1 line (no "v":2 field) to verify clean-break reset on next write.
    std::fs::write(
        &log_path,
        "{\"ts\":1700000000,\"surface\":\"cli\",\"tool\":\"search\",\"exit_code\":0,\"repo\":\"/tmp/x\"}\n",
    )
    .unwrap();

    let search = Command::new(bin)
        .args(["search", "alpha", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(search.status.success());

    let content = std::fs::read_to_string(&log_path).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "expected v1 log to be reset on v2 write: {content}"
    );
    let parsed: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(parsed["v"].as_u64(), Some(2));
    assert!(parsed["ts_ms"].as_u64().is_some());
    assert!(parsed["seq"].as_u64().is_some());
    assert!(parsed["net_saved_tokens"].as_u64().is_some());
    assert!(parsed["src_bytes"].as_u64().unwrap_or(0) > 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rollup_compaction_folds_old_entries_and_enforces_cap() {
    let root = make_temp_repo(
        "rollup-cap",
        &[("src/lib.py", "def beta(x):\n    return x * 2\n")],
    );
    let bin = env!("CARGO_BIN_EXE_eg");
    let build = Command::new(bin)
        .args(["build", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(build.status.success());

    let log_path = root.join(".engram/usage.log");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let old_ts = now - 10 * 86_400; // 10 days ago (> 7d raw retention)
    let mut big_buf = String::new();
    // Write > 1 MiB of old v2 entries to trigger immediate compaction on next CLI call.
    let pad = "a".repeat(250);
    for i in 0..3500 {
        big_buf.push_str(&format!(
            "{{\"v\":2,\"ts\":{},\"ts_ms\":{},\"seq\":{},\"surface\":\"cli\",\"tool\":\"search\",\"args\":{{\"terms\":\"{}\"}},\"mode\":\"scan\",\"truncated\":false,\"reuse\":null,\"freshness\":null,\"output_bytes\":120,\"src_bytes\":300,\"net_saved_tokens\":270,\"outcome\":\"data\",\"result_count\":1,\"shown\":1,\"total\":1,\"ambiguous\":0,\"exit_code\":0,\"latency_us\":1500,\"stale\":false,\"engram_version\":\"1.5.0\",\"session\":\"s\",\"arm\":\"\",\"agent\":\"unknown\",\"repo\":\"{}\",\"repo_name\":\"repo\",\"worktree\":false,\"judged\":false,\"judge\":null}}\n",
            old_ts + (i % 7200),
            (old_ts as u64) * 1000,
            i + 1,
            pad,
            root.display()
        ));
    }
    std::fs::write(&log_path, big_buf).unwrap();

    let search = Command::new(bin)
        .args(["search", "beta", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(search.status.success());

    let rollup_path = root.join(".engram/usage.rollup.jsonl");
    assert!(
        rollup_path.is_file(),
        "expected usage.rollup.jsonl to be created"
    );
    let rollup_meta = std::fs::metadata(&rollup_path).unwrap();
    assert!(
        rollup_meta.len() <= 1_572_864,
        "rollup exceeded 1.5 MiB cap"
    );
    let new_raw_meta = std::fs::metadata(&log_path).unwrap();
    assert!(
        new_raw_meta.len() < 1024 * 1024,
        "usage.log should shrink after compaction"
    );
    let _ = std::fs::remove_dir_all(&root);
}
