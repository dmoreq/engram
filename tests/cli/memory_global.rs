//! Integration tests: global memory store and layered local/global query.

use super::common::*;

fn mem_out_global(repo: &Path, global_dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out = eg(repo)
        .env("ENGRAM_GLOBAL_DIR", global_dir)
        .args(["mem"])
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn global_memory_write_and_local_layered_query_with_global_tag() {
    let repo = temp_repo("mem-global-layered");
    let global_dir = temp_repo("global-eg-store");

    // 1. Write a global note
    let (code, stdout, stderr) = mem_out_global(
        &repo,
        &global_dir,
        &[
            "write",
            "developer_profile",
            "--body",
            "Preferred stack: Rust. Style: Minimal.",
            "--kind",
            "decision",
            "--global",
        ],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("ok: 'developer_profile' rev 1 written"));

    // Verify .engram/memory.db was NOT created in repo root, but memory.db WAS created in global_dir
    assert!(!repo.join(".engram/memory.db").exists());
    assert!(global_dir.join("memory.db").exists());

    // 2. Query from inside repo without flags: layered search finds global note and tags it [global]
    let (code, stdout, stderr) = mem_out_global(&repo, &global_dir, &["query", "stack"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("developer_profile r1 decision "));
    assert!(stdout.contains(" [global]"));
    assert!(stdout.contains("Preferred stack: Rust. Style: Minimal."));

    // 3. Query --all also lists the global note with [global] tag
    let (code, stdout, stderr) = mem_out_global(&repo, &global_dir, &["query", "--all"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("developer_profile r1 decision "));
    assert!(stdout.contains(" [global]"));

    // 4. Get from repo without flags falls back to global and tags with [global]
    let (code, stdout, stderr) = mem_out_global(&repo, &global_dir, &["get", "developer_profile"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("developer_profile r1 decision "));
    assert!(stdout.contains(" [global]"));
    assert!(stdout.contains("revs: 1"));

    // 5. Write a local note with the SAME key
    let (code, stdout, stderr) = mem_out_global(
        &repo,
        &global_dir,
        &[
            "write",
            "developer_profile",
            "--body",
            "Repo override: Python stack.",
            "--kind",
            "decision",
        ],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(repo.join(".engram/memory.db").exists());

    // 6. Query from repo without flags: local shadows global!
    let (code, stdout, stderr) = mem_out_global(&repo, &global_dir, &["query", "--all"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("Repo override: Python stack."));
    assert!(!stdout.contains("[global]"));
    assert!(!stdout.contains("Preferred stack: Rust."));

    // 7. Ranked query also shows local note shadowing global note
    let (code, stdout, stderr) = mem_out_global(&repo, &global_dir, &["query", "developer"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("Repo override: Python stack."));
    assert!(!stdout.contains("[global]"));

    // 8. Get from repo returns the local note
    let (code, stdout, stderr) = mem_out_global(&repo, &global_dir, &["get", "developer_profile"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("Repo override: Python stack."));
    assert!(!stdout.contains("[global]"));

    // 9. Query with --global explicitly targets global store, returning the global note
    let (code, stdout, stderr) =
        mem_out_global(&repo, &global_dir, &["query", "--all", "--global"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("Preferred stack: Rust. Style: Minimal."));
    assert!(stdout.contains(" [global]"));
    assert!(!stdout.contains("Repo override"));

    // 10. Delete --global deletes from global store
    let (code, stdout, stderr) = mem_out_global(
        &repo,
        &global_dir,
        &["delete", "developer_profile", "--global"],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("deleted 'developer_profile' revs=1"));

    // Global query now returns empty/no-results
    let (code, _, _) = mem_out_global(&repo, &global_dir, &["query", "--all", "--global"]);
    assert_eq!(code, 1);

    // Local note is untouched!
    let (code, stdout, _) = mem_out_global(&repo, &global_dir, &["get", "developer_profile"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Repo override: Python stack."));
}

#[test]
fn global_memory_export() {
    let repo = temp_repo("mem-global-export");
    let global_dir = temp_repo("global-eg-store-export");

    let (code, stdout, stderr) = mem_out_global(
        &repo,
        &global_dir,
        &[
            "write",
            "global_item",
            "--body",
            "item body for export",
            "--kind",
            "fact",
            "--global",
        ],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");

    // Export with --global
    let (code, stdout, stderr) = mem_out_global(&repo, &global_dir, &["export", "--global"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("\"key\":\"global_item\""), "{stdout}");
    assert!(
        stdout.contains("\"body\":\"item body for export\""),
        "{stdout}"
    );
}

#[test]
fn global_memory_read_never_creates_missing_directory() {
    let repo = temp_repo("mem-no-create-read");
    let non_existent_global = repo.join("definitely-does-not-exist-global-dir");
    assert!(!non_existent_global.exists());

    // A read-only query must exit 1 and never create the directory on disk
    let (code, _, _) = mem_out_global(&repo, &non_existent_global, &["query", "test"]);
    assert_eq!(code, 1);
    assert!(
        !non_existent_global.exists(),
        "query must not create missing global directory"
    );

    let (code, _, _) = mem_out_global(&repo, &non_existent_global, &["get", "test"]);
    assert_eq!(code, 1);
    assert!(
        !non_existent_global.exists(),
        "get must not create missing global directory"
    );
}
