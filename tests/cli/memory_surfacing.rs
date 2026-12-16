//! Integration tests: Memory v6 context & impact surfacing.

use super::common::*;

#[test]
fn context_and_impact_surface_anchored_gotcha_and_decision() {
    let repo = temp_repo("v6-surface-mem");
    write(
        &repo,
        "core.py",
        "def target():\n    return 1\n\ndef other():\n    return 2\n",
    );
    write(
        &repo,
        "caller.py",
        "from core import target\n\ndef run():\n    return target()\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    // Baseline outputs with 0 memory notes (must be byte-identical when 0 notes match).
    let base_ctx = eg(&repo).args(["context", "target"]).output().unwrap();
    let base_imp = eg(&repo).args(["impact", "core.py"]).output().unwrap();
    assert_eq!(base_ctx.status.code(), Some(0));
    assert_eq!(base_imp.status.code(), Some(0));

    // Write an unrelated note + a broken-ref note + a reuse-allow note -> 0 matching valid notes.
    let _ = mem_out(
        &repo,
        &[
            "write",
            "reuse-allow/a->b",
            "--kind",
            "decision",
            "--body",
            "allowlist must be skipped",
            "--refs",
            "core.py",
        ],
    );
    let _ = mem_out(
        &repo,
        &[
            "write",
            "broken-gotcha",
            "--kind",
            "gotcha",
            "--body",
            "broken ref must be skipped",
            "--refs",
            "missing.py",
        ],
    );
    let ctx_zero = eg(&repo).args(["context", "target"]).output().unwrap();
    let imp_zero = eg(&repo).args(["impact", "core.py"]).output().unwrap();
    assert_eq!(
        ctx_zero.stdout, base_ctx.stdout,
        "0 valid notes must be byte-identical"
    );
    assert_eq!(
        imp_zero.stdout, base_imp.stdout,
        "0 valid notes must be byte-identical"
    );

    // Write file-anchored decision and symbol-anchored gotcha -> symbol precedes file.
    let (c, _, e) = mem_out(
        &repo,
        &[
            "write",
            "core-file-dec",
            "--kind",
            "decision",
            "--body",
            "core.py keeps pure helpers",
            "--refs",
            "core.py",
        ],
    );
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = mem_out(
        &repo,
        &[
            "write",
            "target-sym-gotcha",
            "--kind",
            "gotcha",
            "--body",
            "target must stay deterministic",
            "--refs",
            "core.py#core.target",
        ],
    );
    assert_eq!(c, 0, "{e}");

    let ctx_out = String::from_utf8_lossy(
        &eg(&repo)
            .args(["context", "target"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(ctx_out.contains("memory (2):"), "{ctx_out}");
    let sym_pos = ctx_out.find("target-sym-gotcha").unwrap();
    let file_pos = ctx_out.find("core-file-dec").unwrap();
    assert!(sym_pos < file_pos, "symbol must precede file: {ctx_out}");
    assert!(!ctx_out.contains("reuse-allow/a->b"), "{ctx_out}");
    assert!(!ctx_out.contains("broken-gotcha"), "{ctx_out}");

    let imp_out = String::from_utf8_lossy(
        &eg(&repo)
            .args(["impact", "core.py"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(imp_out.contains("memory (2):"), "{imp_out}");

    // `impact --diff` on a git repo with modified core.py also surfaces memory (2):.
    let run_git = |args: &[&str]| {
        let mut cmd = std::process::Command::new("git");
        for (k, _) in std::env::vars() {
            if k.starts_with("GIT_") {
                cmd.env_remove(k);
            }
        }
        cmd.current_dir(&repo).args(args).status().unwrap()
    };
    if run_git(&["init", "-q"]).success() {
        let _ = run_git(&["config", "user.email", "test@example.com"]);
        let _ = run_git(&["config", "user.name", "Test"]);
        let _ = run_git(&["add", "core.py", "caller.py"]);
        if run_git(&["commit", "-q", "-m", "init"]).success() {
            write(
                &repo,
                "core.py",
                "def target():\n    return 9\n\ndef other():\n    return 2\n",
            );
            let _ = build(&repo);
            let diff_out = String::from_utf8_lossy(
                &eg(&repo)
                    .args(["impact", "--diff"])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .into_owned();
            assert!(diff_out.contains("memory (2):"), "{diff_out}");
        }
    }
}
