//! Regression test: `mem query` / `resolve_ref_v6` marks a ref `Broken` (`[stale-ref]`)
//! when the referenced file is deleted on disk even if `index.db` still has a stale row.

use std::process::Command;

#[test]
fn deleted_on_disk_file_marks_memory_ref_broken_even_with_stale_index() {
    let root = std::env::temp_dir().join(format!("engram-deleted-ref-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    let file = root.join("src/helper.py");
    std::fs::write(&file, "def compute_total(xs):\n    return sum(xs)\n").unwrap();

    engram::build::run_build(Some(&root), true, 0.05).unwrap();

    let bin = env!("CARGO_BIN_EXE_eg");
    let write_out = Command::new(bin)
        .env("HOME", &root)
        .args([
            "mem",
            "write",
            "helper-note",
            "--kind",
            "fact",
            "--refs",
            "src/helper.py#compute_total",
            "--body",
            "Helper note for compute_total",
            "--root",
        ])
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        write_out.status.success(),
        "mem write failed: {}",
        String::from_utf8_lossy(&write_out.stderr)
    );

    // Delete the file on disk WITHOUT rebuilding index.db (stale index still has compute_total).
    std::fs::remove_file(&file).unwrap();

    let query_out = Command::new(bin)
        .env("HOME", &root)
        .args(["mem", "query", "compute_total", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        query_out.status.success(),
        "mem query failed: {}",
        String::from_utf8_lossy(&query_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&query_out.stdout);
    assert!(
        stdout.contains("[stale-ref]") || stdout.contains("broken"),
        "expected broken/stale-ref warning after deleting file on disk, got:\n{stdout}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
