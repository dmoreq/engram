//! Integration tests for `eg impact --diff [--staged]`.

use super::common::*;

fn init_git_repo(repo: &Path) {
    git(repo, &["init", "-q"]);
    git(repo, &["config", "user.email", "test@example.com"]);
    git(repo, &["config", "user.name", "Test User"]);
}

#[test]
fn impact_diff_classifies_symbols_separates_tests_and_surfaces_memory_and_reuse() {
    let repo = temp_repo("impact-diff-full");
    init_git_repo(&repo);

    write(
        &repo,
        "core.py",
        "def helper_a(x):\n    return x + 1\n\ndef helper_b(x):\n    return x * 2\n",
    );
    write(
        &repo,
        "service.py",
        "from core import helper_a, helper_b\n\ndef run_a(v):\n    return helper_a(v)\n\ndef run_b(v):\n    return helper_b(v)\n",
    );
    write(
        &repo,
        "dup.py",
        "from core import helper_a\n\ndef run_a_copy(v):\n    return helper_a(v)\n",
    );
    write(
        &repo,
        "test_service.py",
        "from service import run_a, run_b\n\ndef test_run_a():\n    assert run_a(1) == 2\n\ndef test_unrelated():\n    assert True\n",
    );

    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    let mem = eg(&repo)
        .args([
            "mem",
            "write",
            "core-contract",
            "--kind",
            "decision",
            "--refs",
            "core.py",
            "--body",
            "Keep core helpers deterministic.",
        ])
        .output()
        .unwrap();
    assert_eq!(mem.status.code(), Some(0));

    // Edit body of helper_a, signature of helper_b, and add a duplicate in service.py?
    // service.py and dup.py already share callee footprint for reuse.
    write(
        &repo,
        "core.py",
        "def helper_a(x):\n    return x + 10\n\ndef helper_b(x, scale=1):\n    return x * 2 * scale\n",
    );

    let out = eg(&repo).args(["impact", "--diff"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {stderr}\nstdout: {stdout}"
    );

    assert!(stdout.contains("modified symbols:"), "{stdout}");
    assert!(stdout.contains("core.helper_a [body-only]"), "{stdout}");
    assert!(
        stdout.contains("core.helper_b [signature-changed]"),
        "{stdout}"
    );
    assert!(
        stdout.contains("affected tests (static candidates):"),
        "{stdout}"
    );
    assert!(
        stdout.contains("test_service.py:3 test_service.test_run_a (hop 2)"),
        "{stdout}"
    );
    assert!(!stdout.contains("test_unrelated"), "{stdout}");
    assert!(stdout.contains("impacted callers:"), "{stdout}");
    assert!(
        stdout.contains("service.py:3 service.run_a (hop 1)"),
        "{stdout}"
    );
}

#[test]
fn impact_diff_staged_only_sees_staged_changes() {
    let repo = temp_repo("impact-diff-staged");
    init_git_repo(&repo);

    write(&repo, "a.py", "def alpha():\n    return 1\n");
    write(&repo, "b.py", "def beta():\n    return 2\n");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    write(&repo, "a.py", "def alpha():\n    return 10\n");
    git(&repo, &["add", "a.py"]);
    write(&repo, "b.py", "def beta():\n    return 20\n");

    let out = eg(&repo)
        .args(["impact", "--diff", "--staged"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("a.alpha [body-only]"), "{stdout}");
    assert!(!stdout.contains("b.beta"), "{stdout}");
}

#[test]
fn impact_diff_handles_deleted_binary_and_untracked_safely() {
    let repo = temp_repo("impact-diff-deleted-bin");
    init_git_repo(&repo);

    write(&repo, "gone.py", "def old_fn():\n    return 1\n");
    write(
        &repo,
        "caller.py",
        "from gone import old_fn\n\ndef use_it():\n    return old_fn()\n",
    );
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    fs::remove_file(repo.join("gone.py")).unwrap();
    fs::write(repo.join("blob.bin"), [0u8, 1, 2, 255]).unwrap();
    write(&repo, "untracked.py", "def brand_new():\n    pass\n");

    let out = eg(&repo).args(["impact", "--diff"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("gone.old_fn [file-modified]"), "{stdout}");
    assert!(
        stdout.contains("caller.py:3 caller.use_it (hop 1)"),
        "{stdout}"
    );
}

#[test]
fn impact_diff_flag_validation_and_clean_tree() {
    let repo = temp_repo("impact-diff-flags");
    init_git_repo(&repo);

    write(&repo, "a.py", "def f():\n    pass\n");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    build(&repo);

    let conflict = eg(&repo)
        .args(["impact", "a.py", "--diff"])
        .output()
        .unwrap();
    assert_eq!(conflict.status.code(), Some(2));

    let staged_only = eg(&repo).args(["impact", "--staged"]).output().unwrap();
    assert_eq!(staged_only.status.code(), Some(2));

    let clean = eg(&repo).args(["impact", "--diff"]).output().unwrap();
    assert_eq!(clean.status.code(), Some(1));
}

#[test]
fn impact_diff_ignores_noprefix_git_config() {
    let repo = temp_repo("impact-diff-noprefix");
    init_git_repo(&repo);
    git(&repo, &["config", "diff.noprefix", "true"]);

    write(&repo, "mod_a.py", "def compute(x):\n    return x + 1\n");
    write(
        &repo,
        "test_mod_a.py",
        "from mod_a import compute\n\ndef test_compute():\n    assert compute(1) == 2\n",
    );
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    write(&repo, "mod_a.py", "def compute(x):\n    return x + 2\n");

    let out = eg(&repo).args(["impact", "--diff"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("mod_a.compute [body-only]"), "{stdout}");
    assert!(
        stdout.contains("test_mod_a.py:3 test_mod_a.test_compute (hop 1)"),
        "{stdout}"
    );
}

#[test]
fn impact_diff_base_classifies_body_sig_and_added_and_rejects_bad_refs() {
    let repo = temp_repo("impact-diff-base");
    init_git_repo(&repo);

    write(
        &repo,
        "svc.py",
        "def body_fn(x):\n    return x + 1\n\ndef sig_fn(a):\n    return a\n",
    );
    write(
        &repo,
        "test_svc.py",
        "from svc import body_fn, sig_fn\n\ndef test_all():\n    assert body_fn(1) == 2 and sig_fn(1) == 1\n",
    );
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    git(&repo, &["branch", "-M", "main"]);
    git(&repo, &["checkout", "-q", "-b", "feat"]);

    // Modify body_fn (body-only), change sig_fn signature (signature-changed), add new_fn (added)
    write(
        &repo,
        "svc.py",
        "def body_fn(x):\n    return x + 9\n\ndef sig_fn(a, b=0):\n    return a + b\n\ndef new_fn():\n    return 42\n",
    );
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "branch change"]);

    // Build index on HEAD (simulating normal branch workflow where index matches HEAD)
    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    let out = eg(&repo)
        .args(["impact", "--diff", "--base", "main"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("svc.body_fn [body-only]"), "{stdout}");
    assert!(
        stdout.contains("svc.sig_fn [signature-changed]"),
        "{stdout}"
    );
    assert!(stdout.contains("svc.new_fn [added]"), "{stdout}");
    assert!(
        stdout.contains("test_svc.py:3 test_svc.test_all (hop 1)"),
        "{stdout}"
    );

    // Reject option injection, range syntax, and conflicting --staged
    for bad in [
        &["impact", "--diff", "--base", "--output=/tmp/pwn"][..],
        &["impact", "--diff", "--base", "main..HEAD"][..],
        &["impact", "--diff", "--staged", "--base", "main"][..],
        &["impact", "svc.py", "--base", "main"][..],
    ] {
        let res = eg(&repo).args(bad).output().unwrap();
        assert_eq!(res.status.code(), Some(2), "expected exit 2 for {bad:?}");
    }
}

#[test]
fn impact_diff_states_the_cut_when_limit_hides_callers() {
    let repo = temp_repo("impact-diff-cap-notice");
    init_git_repo(&repo);
    write(&repo, "core.py", "def core():\n    return 1\n");
    for i in 0..6 {
        write(
            &repo,
            &format!("u{i}.py"),
            &format!("from core import core\n\ndef user_{i}():\n    return core()\n"),
        );
    }
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let (code, _, err) = build(&repo);
    assert_eq!(code, 0, "{err}");
    write(&repo, "core.py", "def core():\n    return 2\n");

    let full = eg(&repo)
        .args(["impact", "--diff", "--limit", "1000"])
        .output()
        .unwrap();
    let full_out = String::from_utf8_lossy(&full.stdout);
    assert_eq!(full.status.code(), Some(0));
    assert!(!full_out.contains("showing"), "{full_out}");
    let total = full_out.matches("(hop 1)").count();
    assert!(total >= 6, "{full_out}");

    let capped = eg(&repo)
        .args(["impact", "--diff", "--limit", "2"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&capped.stdout);
    let err = String::from_utf8_lossy(&capped.stderr);
    assert_eq!(capped.status.code(), Some(0));
    assert!(
        out.contains(&format!("impacted callers (showing 2 of {total}):")),
        "{out}"
    );
    assert!(err.contains("[eg] capped at"), "{err}");

    let zero = eg(&repo)
        .args(["impact", "--diff", "--limit", "0"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&zero.stdout);
    assert!(
        out.contains(&format!("impacted callers (showing 0 of {total}):")),
        "{out}"
    );
    assert!(
        !out.contains(&format!(
            "impacted callers (showing 0 of {total}):\n  (none)"
        )),
        "a capped section must not read as empty: {out}"
    );
}
