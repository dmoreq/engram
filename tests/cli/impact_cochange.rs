//! Integration tests for FS-6: git co-change mining, HEAD carry-forward, and
//! `eg impact --co-change` / `eg impact --diff --co-change`.

use super::common::*;

fn init_git_repo(repo: &Path) {
    git(repo, &["init", "-q"]);
    git(repo, &["config", "user.email", "test@example.com"]);
    git(repo, &["config", "user.name", "Test User"]);
}

fn commit_all(repo: &Path, msg: &str) {
    git(repo, &["add", "."]);
    git(repo, &["commit", "-q", "-m", msg]);
}

#[test]
fn impact_cochange_mines_git_history_excludes_ast_and_carries_forward() {
    let repo = temp_repo("impact-cochange");
    init_git_repo(&repo);

    // core.py is called by ast_caller.py (AST edge), and co-changed with
    // hidden.py (no AST edge) across 3 commits, while mega.py only appears in a
    // 21-file mega-commit.
    write(&repo, "core.py", "def core_fn():\n    return 0\n");
    write(
        &repo,
        "ast_caller.py",
        "from core import core_fn\n\ndef call_it():\n    return core_fn()\n",
    );
    write(&repo, "hidden.py", "def hidden_fn():\n    return 0\n");
    commit_all(&repo, "c1");

    for i in 1..=2 {
        write(
            &repo,
            "core.py",
            &format!("def core_fn():\n    return {i}\n"),
        );
        write(
            &repo,
            "ast_caller.py",
            &format!("from core import core_fn\n\ndef call_it():\n    return core_fn() + {i}\n"),
        );
        write(
            &repo,
            "hidden.py",
            &format!("def hidden_fn():\n    return {i}\n"),
        );
        commit_all(&repo, &format!("c{}", i + 1));
    }

    // Mega-commit touching 22 files: must be skipped by co-change mining.
    for k in 0..22 {
        write(&repo, &format!("mega_{k}.py"), "def m():\n    return 1\n");
    }
    write(&repo, "core.py", "def core_fn():\n    return 99\n");
    commit_all(&repo, "mega");

    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    let out = eg(&repo)
        .args(["impact", "core.py", "--co-change"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}\n{stdout}");
    assert!(stdout.contains("ast_caller.py:"), "{stdout}");
    assert!(stdout.contains("co-changed (git history):"), "{stdout}");
    assert!(stdout.contains("hidden.py (P=1.00, n=3)"), "{stdout}");
    assert!(
        !stdout.contains("  ast_caller.py (P="),
        "AST-reported file must be excluded from co-changed section:\n{stdout}"
    );
    assert!(
        !stdout.contains("mega_0.py"),
        "mega-commit files must be filtered:\n{stdout}"
    );

    // HEAD carry-forward: edit hidden.py on disk without committing, then
    // rebuild incrementally. co_changes and co_change_head stay valid.
    write(&repo, "hidden.py", "def hidden_fn():\n    return 42\n");
    let (code2, _, err2) = build(&repo);
    assert_eq!(code2, 0, "{err2}");

    let out2 = eg(&repo)
        .args(["impact", "core.py", "--co-change"])
        .output()
        .unwrap();
    let stdout2 = String::from_utf8_lossy(&out2.stdout);
    assert_eq!(out2.status.code(), Some(0));
    assert!(stdout2.contains("hidden.py (P=1.00, n=3)"), "{stdout2}");

    // `eg impact --diff --co-change` when only core.py is modified on disk.
    git(&repo, &["checkout", "--", "hidden.py"]);
    write(&repo, "core.py", "def core_fn():\n    return 123\n");
    let diff_out = eg(&repo)
        .args(["impact", "--diff", "--co-change"])
        .output()
        .unwrap();
    let diff_stdout = String::from_utf8_lossy(&diff_out.stdout);
    assert_eq!(diff_out.status.code(), Some(0), "{diff_stdout}");
    assert!(
        diff_stdout.contains("co-changed (git history):"),
        "{diff_stdout}"
    );
    assert!(
        diff_stdout.contains("hidden.py (P=1.00, n=3)"),
        "{diff_stdout}"
    );
    assert!(
        !diff_stdout.contains("  ast_caller.py (P="),
        "AST caller must be excluded from diff co-changed section:\n{diff_stdout}"
    );
}
