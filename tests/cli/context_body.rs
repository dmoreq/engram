//! Integration tests for FS-3: `[NL]` line-cost tags and `eg context --body`.

use super::common::*;

#[test]
fn line_cost_tags_and_context_body_flag() {
    let repo = temp_repo("fs3-line-cost-body");
    write(
        &repo,
        "mod.py",
        "def multi():\n    a = 1\n    b = 2\n    c = 3\n    return a + b + c\n",
    );
    build(&repo);

    let sym = eg(&repo).args(["symbols", "mod.py"]).output().unwrap();
    assert_eq!(sym.status.code(), Some(0));
    let sym_out = String::from_utf8_lossy(&sym.stdout);
    assert!(
        sym_out.contains("mod.py:1 function mod.multi [5L]"),
        "{sym_out}"
    );

    let search = eg(&repo).args(["search", "multi"]).output().unwrap();
    assert_eq!(search.status.code(), Some(0));
    let search_out = String::from_utf8_lossy(&search.stdout);
    assert!(
        search_out.contains("[5L] [callers=0]"),
        "expected [5L] before [callers=0]: {search_out}"
    );

    let ctx_body = eg(&repo)
        .args(["context", "multi", "--body", "--max-lines", "2"])
        .output()
        .unwrap();
    assert_eq!(ctx_body.status.code(), Some(0));
    let body_out = String::from_utf8_lossy(&ctx_body.stdout);
    assert!(
        body_out.contains("mod.py:1-5 function mod.multi [5L]"),
        "{body_out}"
    );
    assert!(
        body_out.contains("body:\ndef multi():\n    a = 1\n... truncated (+3 lines)"),
        "{body_out}"
    );

    // Shortened file handled gracefully without panicking.
    write(&repo, "mod.py", "# shortened\n");
    let shortened = eg(&repo)
        .args(["context", "multi", "--body"])
        .output()
        .unwrap();
    assert_eq!(shortened.status.code(), Some(0));
    let shortened_out = String::from_utf8_lossy(&shortened.stdout);
    assert!(
        shortened_out.contains("body:\n# shortened"),
        "{shortened_out}"
    );

    // Missing file handled gracefully without panicking.
    std::fs::remove_file(repo.join("mod.py")).unwrap();
    let missing = eg(&repo)
        .args(["context", "multi", "--body"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(0));
    let missing_out = String::from_utf8_lossy(&missing.stdout);
    assert!(missing_out.contains("body: (missing)"), "{missing_out}");

    // Symlink escape rejected.
    #[cfg(unix)]
    {
        let outside = repo.parent().unwrap().join("fs3-outside.py");
        std::fs::write(&outside, "def secret():\n    return 42\n").unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("mod.py")).unwrap();
        let escaped = eg(&repo)
            .args(["context", "multi", "--body"])
            .output()
            .unwrap();
        assert_eq!(escaped.status.code(), Some(0));
        let escaped_out = String::from_utf8_lossy(&escaped.stdout);
        assert!(
            escaped_out.contains("body: (rejected: path outside repository root)"),
            "{escaped_out}"
        );
        let _ = std::fs::remove_file(&outside);
    }
}
