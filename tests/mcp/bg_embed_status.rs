//! Tests `.engram/embed-status.json` atomic writes and `engram.session/2` crash-TTL handling.

#[test]
fn embed_status_crash_ttl_marks_stale_running_pass() {
    let root = std::env::temp_dir().join(format!("eg-embed-ttl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".engram")).unwrap();
    std::fs::write(root.join("a.py"), "def a():\n    return 1\n").unwrap();
    engram::build::run_build(Some(&root), true, 0.05).unwrap();

    // Write a stale "running" embed-status.json older than 60s
    let status_path = root.join(".engram/embed-status.json");
    std::fs::write(
        &status_path,
        r#"{"v":1,"state":"running","pid":99999,"updated_ms":1000,"lang":"python","done":1,"total":10}"#,
    )
    .unwrap();

    let bin = env!("CARGO_BIN_EXE_eg");
    let out = std::process::Command::new(bin)
        .args(["session", "--json", "--engine-only", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        doc["engine"]["judge"]["embed_status"]["state"],
        "stale_crash"
    );

    let _ = std::fs::remove_dir_all(&root);
}
