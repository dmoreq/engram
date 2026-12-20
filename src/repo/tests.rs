use super::is_main_git_repo;
use crate::db::test_support::{make_dir_all, remove_tree, stripped_git, temp_root, write_file};

#[test]
fn is_main_git_repo_distinguishes_main_worktree_and_plain_dir() {
    let root = temp_root("repo-main-wt");
    assert!(!is_main_git_repo(&root));

    let main = root.join("main");
    make_dir_all(&main).unwrap();
    assert!(stripped_git()
        .current_dir(&main)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    write_file(main.join("a.py"), b"def f():\n    return 1\n").unwrap();
    assert!(stripped_git()
        .current_dir(&main)
        .args(["add", "a.py"])
        .status()
        .unwrap()
        .success());
    assert!(stripped_git()
        .current_dir(&main)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "init",
        ])
        .status()
        .unwrap()
        .success());
    assert!(is_main_git_repo(&main));

    let wt = root.join("wt");
    assert!(stripped_git()
        .current_dir(&main)
        .args(["worktree", "add", "-q", "-b", "wt-b"])
        .arg(&wt)
        .status()
        .unwrap()
        .success());
    assert!(!is_main_git_repo(&wt));
    remove_tree(&root);
}
