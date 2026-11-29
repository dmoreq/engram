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

#[test]
fn impact_diff_cochange_picks_winning_row_pair_without_mixing() {
    let repo = temp_repo("impact-cochange-no-mix");
    init_git_repo(&repo);

    // init touches all 3 files (1 commit each).
    // +3 f1+shared +1 f1-solo -> f1->shared: 4/5 = P=0.80, n=4.
    // +6 f2+shared +3 f2-solo -> f2->shared: 7/10 = P=0.70, n=7.
    // Modifying both f1.py and f2.py must report shared.py (P=0.80, n=4), never (P=0.80, n=7).
    write(&repo, "f1.py", "def f1():\n    return 0\n");
    write(&repo, "f2.py", "def f2():\n    return 0\n");
    write(&repo, "shared.py", "def shared():\n    return 0\n");
    commit_all(&repo, "init");

    for i in 1..=3 {
        write(&repo, "f1.py", &format!("def f1():\n    return {i}\n"));
        write(
            &repo,
            "shared.py",
            &format!("def shared():\n    return {i}\n"),
        );
        commit_all(&repo, &format!("f1-shared-{i}"));
    }
    write(&repo, "f1.py", "def f1():\n    return 99\n");
    commit_all(&repo, "f1-solo");
    for i in 1..=6 {
        write(&repo, "f2.py", &format!("def f2():\n    return {i}\n"));
        write(
            &repo,
            "shared.py",
            &format!("def shared():\n    return 10{i}\n"),
        );
        commit_all(&repo, &format!("f2-shared-{i}"));
    }
    for i in 1..=3 {
        write(&repo, "f2.py", &format!("def f2():\n    return 20{i}\n"));
        commit_all(&repo, &format!("f2-solo-{i}"));
    }

    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    write(&repo, "f1.py", "def f1():\n    return 999\n");
    write(&repo, "f2.py", "def f2():\n    return 999\n");
    let out = eg(&repo)
        .args(["impact", "--diff", "--co-change"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("shared.py (P=0.80, n=4)"), "{stdout}");
    assert!(!stdout.contains("shared.py (P=0.80, n=7)"), "{stdout}");
}
