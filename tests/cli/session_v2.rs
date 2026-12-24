//! Integration tests for `eg session --json` (`engram.session/2`), `--window`, and `--engine-only`.

use std::process::Command;

use super::common::stripped_git;

#[test]
fn session_v2_exports_engine_and_supports_engine_only() {
    let root = std::env::temp_dir().join(format!("eg-sess-v2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.py"), "def fn_a(x):\n    return x + 1\n").unwrap();

    let bin = env!("CARGO_BIN_EXE_eg");
    let global_dir = std::env::temp_dir().join(format!("eg-sess-v2-global-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&global_dir);
    std::fs::create_dir_all(&global_dir).unwrap();
    let run_eg = |args: &[&str]| {
        Command::new(bin)
            .env("ENGRAM_GLOBAL_DIR", &global_dir)
            .env("ENGRAM_NO_JOURNAL", "1")
            .args(args)
            .arg(&root)
            .output()
            .unwrap()
    };
    let build = run_eg(&["build", "--root"]);
    assert!(build.status.success());

    let full = run_eg(&["session", "--json", "--window", "30d", "--root"]);
    assert!(full.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&full.stdout).unwrap();
    assert_eq!(doc["schema"], "engram.session/2");
    assert_eq!(doc["scope"]["window"], "30d");
    assert_eq!(doc["engine"]["index"]["exists"], true);
    assert!(doc["engine"]["index"]["files"].as_i64().unwrap_or(0) >= 1);
    assert_eq!(doc["engine"]["index"]["orphans"], 0);
    assert!(doc["engine"]["index"]["working_tree_dirty"].is_null());
    let first_bucket = &doc["timeline"][0];
    assert!(first_bucket.get("graph").is_some());
    assert!(first_bucket.get("reuse").is_some());
    assert!(first_bucket.get("memory").is_some());

    // Add valid, modified, and broken memory notes (exceeding stale_keys cap of 5) plus sidecars.
    let write_note = |key: &str, kind: &str, refs: &str| {
        let w = Command::new(bin)
            .args([
                "mem", "write", key, "--kind", kind, "--refs", refs, "--body", "body", "--root",
            ])
            .arg(&root)
            .output()
            .unwrap();
        assert!(w.status.success(), "mem write failed for {key}");
    };
    std::fs::write(root.join("src/mod.py"), "def fn_m():\n    return 1\n").unwrap();
    let rebuild = Command::new(bin)
        .args(["build", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(rebuild.status.success());

    write_note("valid-note", "fact", "src/a.py");
    write_note("lost-b", "gotcha", "src/missing-b.py");
    write_note("lost-a", "gotcha", "src/missing-a.py");
    for i in 1..=4 {
        write_note(&format!("mod-{i}"), "fact", "src/mod.py");
    }
    // Mutate src/mod.py so mod-1..mod-4 become `changed` (modified) anchors.
    std::fs::write(root.join("src/mod.py"), "def fn_m():\n    return 999\n").unwrap();
    // index.db-wal counts as an orphan; memory.db-wal/-shm must be ignored.
    std::fs::write(root.join(".engram/index.db-wal"), b"").unwrap();
    std::fs::write(root.join(".engram/memory.db-wal"), b"").unwrap();
    std::fs::write(root.join(".engram/memory.db-shm"), b"").unwrap();

    let with_mem = Command::new(bin)
        .args(["session", "--json", "--window", "30d", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(with_mem.status.success());
    let mem_doc: serde_json::Value = serde_json::from_slice(&with_mem.stdout).unwrap();
    assert_eq!(mem_doc["engine"]["index"]["orphans"], 1);
    assert_eq!(mem_doc["engine"]["memory"]["notes"], 7);
    assert_eq!(mem_doc["engine"]["memory"]["valid"], 1);
    assert_eq!(mem_doc["engine"]["memory"]["lost"], 2);
    assert_eq!(mem_doc["engine"]["memory"]["changed"], 4);
    assert_eq!(
        mem_doc["engine"]["memory"]["stale_keys"],
        serde_json::json!(["lost-a", "lost-b", "mod-1", "mod-2", "mod-3"])
    );

    // Missing index.db still reports orphans.
    std::fs::remove_file(root.join(".engram/index.db")).unwrap();
    let no_idx = Command::new(bin)
        .args(["session", "--json", "--engine-only", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(no_idx.status.success());
    let no_idx_doc: serde_json::Value = serde_json::from_slice(&no_idx.stdout).unwrap();
    assert_eq!(no_idx_doc["engine"]["index"]["exists"], false);
    assert_eq!(no_idx_doc["engine"]["index"]["orphans"], 1);

    // Real git repo reports working_tree_dirty false (clean) -> true (modified tracked file).
    let git_ok = stripped_git()
        .args(["init"])
        .current_dir(&root)
        .status()
        .is_ok_and(|s| s.success());
    if git_ok {
        let _ = stripped_git()
            .args(["add", "src/a.py"])
            .current_dir(&root)
            .status();
        let _ = stripped_git()
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "init",
            ])
            .current_dir(&root)
            .status();
        let b2 = Command::new(bin)
            .args(["build", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(b2.status.success());
        let clean = Command::new(bin)
            .args(["session", "--json", "--engine-only", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        let clean_doc: serde_json::Value = serde_json::from_slice(&clean.stdout).unwrap();
        assert_eq!(clean_doc["engine"]["index"]["working_tree_dirty"], false);

        std::fs::write(root.join("src/a.py"), "def fn_a(x):\n    return x + 42\n").unwrap();
        let dirty = Command::new(bin)
            .args(["session", "--json", "--engine-only", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        let dirty_doc: serde_json::Value = serde_json::from_slice(&dirty.stdout).unwrap();
        assert_eq!(dirty_doc["engine"]["index"]["working_tree_dirty"], true);
    }

    let fast = Command::new(bin)
        .args(["session", "--json", "--engine-only", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(fast.status.success());
    let fast_doc: serde_json::Value = serde_json::from_slice(&fast.stdout).unwrap();
    assert_eq!(fast_doc["schema"], "engram.session/2");
    assert!(fast_doc["engine"]["index"].is_object());
    assert!(fast_doc.get("timeline").is_none());

    let deep = Command::new(bin)
        .args(["session", "--json", "--engine-deep", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(deep.status.success());
    let deep_doc: serde_json::Value = serde_json::from_slice(&deep.stdout).unwrap();
    assert_eq!(deep_doc["schema"], "engram.session/2");
    assert!(deep_doc["arch"].is_object());
    assert!(deep_doc["reuse"].is_object());
    assert!(deep_doc["reuse"]["found"].is_number());
    assert!(deep_doc["reuse"]["sorted_out"].is_number());

    let _ = std::fs::remove_dir_all(&root);
}
