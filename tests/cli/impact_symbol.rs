//! Integration tests: `eg impact --symbol` narrowing and `--split-tests`.

use super::common::*;

fn stdout_of(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn impact_symbol_excludes_sibling_symbol_callers() {
    let repo = temp_repo("impact-symbol-scope");
    write(
        &repo,
        "target.py",
        "def a():\n    pass\n\ndef b():\n    pass\n",
    );
    write(
        &repo,
        "user.py",
        "from target import a, b\n\ndef use_a():\n    a()\n\ndef use_b():\n    b()\n",
    );
    let (code, _out, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    // Whole-file impact groups both caller functions from user.py.
    let plain = eg(&repo)
        .args(["impact", "target.py", "--edges", "calls"])
        .output()
        .unwrap();
    let plain_out = stdout_of(&plain);
    assert_eq!(plain.status.code(), Some(0), "{plain_out}");
    assert!(plain_out.contains("(2 sites)"), "{plain_out}");

    // `--symbol a` drops the sibling `b` call site in the same caller file.
    let scoped = eg(&repo)
        .args(["impact", "target.py", "--symbol", "a", "--edges", "calls"])
        .output()
        .unwrap();
    let scoped_out = stdout_of(&scoped);
    assert_eq!(scoped.status.code(), Some(0), "{scoped_out}");
    assert!(
        scoped_out.contains("symbol resolved: 'target.py' -> target.a"),
        "{scoped_out}"
    );
    assert!(scoped_out.contains("(1 sites)"), "{scoped_out}");
    assert!(!scoped_out.contains("(2 sites)"), "{scoped_out}");
}

#[test]
fn impact_symbol_unknown_and_cross_file_exit_one() {
    let repo = temp_repo("impact-symbol-unknown");
    write(&repo, "target.py", "def a():\n    pass\n");
    write(&repo, "other.py", "def elsewhere():\n    pass\n");
    let (code, _out, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    let unknown = eg(&repo)
        .args(["impact", "target.py", "--symbol", "missing"])
        .output()
        .unwrap();
    let out = stdout_of(&unknown);
    assert_eq!(unknown.status.code(), Some(1), "{out}");
    let err = String::from_utf8_lossy(&unknown.stderr);
    assert!(
        err.contains("symbol 'missing' not found in target.py"),
        "{err}"
    );

    // A symbol that exists but is defined in another file is not in scope.
    let cross = eg(&repo)
        .args(["impact", "target.py", "--symbol", "elsewhere"])
        .output()
        .unwrap();
    assert_eq!(cross.status.code(), Some(1), "{}", stdout_of(&cross));
}

#[test]
fn impact_symbol_ambiguous_within_file_exits_two() {
    let repo = temp_repo("impact-symbol-ambiguous");
    write(
        &repo,
        "models.py",
        "class A:\n    def run(self):\n        pass\n\nclass B:\n    def run(self):\n        pass\n",
    );
    let (code, _out, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    let out = eg(&repo)
        .args(["impact", "models.py", "--symbol", "run"])
        .output()
        .unwrap();
    let stdout = stdout_of(&out);
    assert_eq!(out.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("models.A.run"), "{stdout}");
    assert!(stdout.contains("models.B.run"), "{stdout}");
}

#[test]
fn impact_split_tests_partitions_and_leaves_default_unchanged() {
    let repo = temp_repo("impact-split-tests");
    write(&repo, "c.py", "def h():\n    pass\n");
    write(&repo, "app.py", "from c import h\n\ndef g():\n    h()\n");
    write(
        &repo,
        "tests/test_x.py",
        "from c import h\n\ndef test_h():\n    h()\n",
    );
    let (code, _out, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    let plain = eg(&repo)
        .args(["impact", "c.py", "--edges", "calls"])
        .output()
        .unwrap();
    let plain_out = stdout_of(&plain);
    assert_eq!(plain.status.code(), Some(0), "{plain_out}");
    assert!(!plain_out.contains("production:"), "{plain_out}");
    assert!(!plain_out.contains("tests:"), "{plain_out}");

    let split = eg(&repo)
        .args(["impact", "c.py", "--split-tests", "--edges", "calls"])
        .output()
        .unwrap();
    let split_out = stdout_of(&split);
    assert_eq!(split.status.code(), Some(0), "{split_out}");
    let prod = split_out.find("production:").expect("production section");
    let test = split_out.find("tests:").expect("tests section");
    let app = split_out.find("app.py").expect("production row");
    let test_row = split_out.find("tests/test_x.py").expect("test row");
    assert!(prod < app && app < test && test < test_row, "{split_out}");
}

#[test]
fn impact_default_dedupes_mixed_prod_and_inline_test_file() {
    let repo = temp_repo("impact-mixed-rust-file");
    write(&repo, "src/lib.rs", "pub mod core;\npub mod caller;\n");
    write(&repo, "src/core.rs", "pub fn work() {}\n");
    write(
        &repo,
        "src/caller.rs",
        "use crate::core::work;\n\npub fn run() {\n    work();\n}\n\n#[cfg(test)]\nmod tests {\n    use super::work;\n\n    #[test]\n    fn it_works() {\n        work();\n    }\n}\n",
    );
    let (code, _out, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    // Default depth 1 and depth 2 emit one combined row for src/caller.rs.
    for depth in ["1", "2"] {
        let plain = eg(&repo)
            .args([
                "impact",
                "src/core.rs",
                "--depth",
                depth,
                "--edges",
                "calls",
            ])
            .output()
            .unwrap();
        let plain_out = stdout_of(&plain);
        assert_eq!(plain.status.code(), Some(0), "{plain_out}");
        assert_eq!(
            plain_out.matches("src/caller.rs:").count(),
            1,
            "depth {depth} should emit 1 row:\n{plain_out}"
        );
        if depth == "1" {
            assert!(plain_out.contains("(2 sites)"), "{plain_out}");
        }
    }

    // `--split-tests` separates the inline test caller from production.
    let split = eg(&repo)
        .args(["impact", "src/core.rs", "--split-tests", "--edges", "calls"])
        .output()
        .unwrap();
    let split_out = stdout_of(&split);
    assert_eq!(split.status.code(), Some(0), "{split_out}");
    assert!(split_out.contains("production:"), "{split_out}");
    assert!(split_out.contains("tests:"), "{split_out}");
    assert_eq!(
        split_out.matches("src/caller.rs:").count(),
        2,
        "{split_out}"
    );
}

#[test]
fn impact_positional_symbol_preserves_header_and_scoping() {
    let repo = temp_repo("impact-positional-symbol");
    write(
        &repo,
        "target.py",
        "def alpha():\n    pass\n\ndef beta():\n    pass\n",
    );
    write(
        &repo,
        "user.py",
        "from target import alpha, beta\n\ndef use_alpha():\n    alpha()\n\ndef use_beta():\n    beta()\n",
    );
    let (code, _out, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    let out = eg(&repo)
        .args(["impact", "alpha", "--edges", "calls"])
        .output()
        .unwrap();
    let stdout = stdout_of(&out);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("symbol resolved: 'alpha' -> target.alpha"),
        "{stdout}"
    );
    assert!(stdout.contains("(1 sites)"), "{stdout}");
    assert!(!stdout.contains("(2 sites)"), "{stdout}");
}
