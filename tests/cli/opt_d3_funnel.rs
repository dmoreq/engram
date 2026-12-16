//! Opt-D3 unified reuse funnel: explicit paths, YAGNI allowlist, auto-build on new files.

use std::path::Path;

use super::common::*;

fn init_git_with(repo: &Path, rel: &str, content: &str) {
    assert!(stripped_git()
        .current_dir(repo)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    write(repo, rel, content);
    git(repo, &["add", rel]);
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
}

#[test]
fn explicit_reuse_path_triggers_both_d_ast_and_yagni() {
    let repo = temp_repo("opt-d3-path-yagni-dast");
    init_git_with(
        &repo,
        "a.ts",
        "function sumPositiveItems(xs: number[]): number {\n  let total = 0;\n  for (const x of xs) {\n    if (x > 0) {\n      total += x;\n    }\n  }\n  return total;\n}\n",
    );
    write(
        &repo,
        "edited.ts",
        "function countValidScores(ys: number[]): number {\n  let acc = 0;\n  for (const y of ys) {\n    if (y > 0) {\n      acc += y;\n    }\n  }\n  return acc;\n}\n\ninterface SoloBridge {\n  apply(val: number): number;\n}\n",
    );
    build(&repo);

    let out = eg(&repo)
        .args(["reuse", "edited.ts", "--explain"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("detector=D_AST"), "{stdout}");
    assert!(stdout.contains("detector=YAGNI-ORPHAN"), "{stdout}");
    assert!(stdout.contains("detector=YAGNI-SINGLE-IMPL"), "{stdout}");
}

#[test]
fn yagni_allowlist_self_pair_respects_file_changes_and_mem_touch() {
    let repo = temp_repo("opt-d3-yagni-allow");
    init_git_with(&repo, "a.py", "def base_op(x):\n    return x + 1\n");
    write(&repo, "b.py", "def orphan_helper(x):\n    return x + 2\n");
    build(&repo);

    let w = eg(&repo)
        .args([
            "mem",
            "write",
            "reuse-allow/b.orphan_helper->b.orphan_helper",
            "--kind",
            "decision",
            "--body",
            "keep",
            "--refs",
            "b.py",
            "--confirm",
        ])
        .output()
        .unwrap();
    assert_eq!(w.status.code(), Some(0), "{w:?}");

    let clean = eg(&repo).args(["reuse", "b.py"]).output().unwrap();
    let clean_out = String::from_utf8_lossy(&clean.stdout);
    assert!(
        clean_out.contains("0 duplication candidate(s) found"),
        "{clean_out}"
    );
    assert!(clean_out.contains("1 suppressed"), "{clean_out}");

    std::thread::sleep(std::time::Duration::from_millis(1100));
    write(&repo, "b.py", "def orphan_helper(x):\n    return x + 3\n");
    build(&repo);

    let changed = eg(&repo).args(["reuse", "b.py"]).output().unwrap();
    let changed_out = String::from_utf8_lossy(&changed.stdout);
    assert!(changed_out.contains("orphan_helper"), "{changed_out}");
    assert!(!changed_out.contains("suppressed"), "{changed_out}");

    let (code, _, _) = mem_out(
        &repo,
        &["touch", "reuse-allow/b.orphan_helper->b.orphan_helper"],
    );
    assert_eq!(code, 0);
    let restored = eg(&repo).args(["reuse", "b.py"]).output().unwrap();
    let restored_out = String::from_utf8_lossy(&restored.stdout);
    assert!(
        restored_out.contains("0 duplication candidate(s) found"),
        "{restored_out}"
    );
    assert!(restored_out.contains("1 suppressed"), "{restored_out}");
}

#[test]
fn auto_build_refreshes_untracked_new_py_on_reuse_diff_and_path() {
    let repo = temp_repo("opt-d3-auto-reuse");
    init_git_with(&repo, "a.py", "def base_op(x):\n    return x + 1\n");
    build(&repo);

    write(
        &repo,
        "first_new.py",
        "def first_orphan(x):\n    return x + 2\n",
    );
    let diff_out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["reuse"])
        .output()
        .unwrap();
    assert_eq!(diff_out.status.code(), Some(0));
    let diff_stdout = String::from_utf8_lossy(&diff_out.stdout);
    assert!(diff_stdout.contains("first_orphan"), "{diff_stdout}");

    write(
        &repo,
        "second_new.py",
        "def second_orphan(x):\n    return x + 3\n",
    );
    let path_out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["reuse", "second_new.py"])
        .output()
        .unwrap();
    assert_eq!(path_out.status.code(), Some(0));
    let path_stdout = String::from_utf8_lossy(&path_out.stdout);
    assert!(path_stdout.contains("second_orphan"), "{path_stdout}");
}
