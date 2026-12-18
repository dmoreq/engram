//! Integration tests for `eg session --json` (`engram.session/2`), `--window`, and `--engine-only`.

use std::process::Command;

#[test]
fn session_v2_exports_engine_and_supports_engine_only() {
    let root = std::env::temp_dir().join(format!("eg-sess-v2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.py"), "def fn_a(x):\n    return x + 1\n").unwrap();

    let bin = env!("CARGO_BIN_EXE_eg");
    let build = Command::new(bin)
        .args(["build", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(build.status.success());

    let full = Command::new(bin)
        .args(["session", "--json", "--window", "30d", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(full.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&full.stdout).unwrap();
    assert_eq!(doc["schema"], "engram.session/2");
    assert_eq!(doc["scope"]["window"], "30d");
    assert_eq!(doc["engine"]["index"]["exists"], true);
    assert!(doc["engine"]["index"]["files"].as_i64().unwrap_or(0) >= 1);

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

    let _ = std::fs::remove_dir_all(&root);
}
