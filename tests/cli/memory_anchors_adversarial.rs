//! Adversarial CLI tests for Citation-Lock refs, symbol surfacing, and `eg doctor` parity.

use super::common::*;

fn seed_mod_and_caller(repo: &Path) {
    write(
        repo,
        "mod.py",
        "def target_fn():\n    return 1\n\ndef unrelated_fn():\n    return 2\n",
    );
    write(repo, "other.py", "def target_fn():\n    return 10\n");
    write(
        repo,
        "caller.py",
        "from mod import target_fn\n\ndef run():\n    return target_fn()\n",
    );
}

#[test]
fn tc_d01_d02_bare_and_short_symbol_surfacing_without_cross_file_leakage() {
    let repo = temp_repo("adv-anchor-surface");
    write(
        &repo,
        "mod.py",
        "def target_fn():\n    return 1\n\ndef unrelated_fn():\n    return 2\n",
    );
    write(&repo, "other.py", "def other_only():\n    return 3\n");
    write(
        &repo,
        "caller.py",
        "from mod import target_fn\n\ndef run():\n    return target_fn()\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    // Two newer file-level decision notes on mod.py, plus one symbol-anchored gotcha via bare ref,
    // plus an unrelated symbol note in mod.py that MUST NOT leak into `context target_fn`.
    for i in 1..=2 {
        let (c, o, e) = mem_out(
            &repo,
            &[
                "write",
                &format!("mod-file-dec-{i}"),
                "--kind",
                "decision",
                "--refs",
                "mod.py",
                "--body",
                &format!("mod file decision {i}"),
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "unrelated-sym-gotcha",
            "--kind",
            "gotcha",
            "--refs",
            "mod.py#unrelated_fn",
            "--body",
            "must not appear on target_fn",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "bare-target-gotcha",
            "--kind",
            "gotcha",
            "--refs",
            "target_fn",
            "--body",
            "bare symbol warning must rank #1",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    let ctx_out = String::from_utf8_lossy(
        &eg(&repo)
            .args(["context", "target_fn"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(ctx_out.contains("memory (2):"), "{ctx_out}");
    assert!(ctx_out.contains("bare-target-gotcha"), "{ctx_out}");
    assert!(!ctx_out.contains("unrelated-sym-gotcha"), "{ctx_out}");
    let bare_pos = ctx_out.find("bare-target-gotcha").unwrap();
    let file_pos = ctx_out.find("mod-file-dec-").unwrap();
    assert!(
        bare_pos < file_pos,
        "symbol hit must precede file hit: {ctx_out}"
    );

    // `eg impact mod.py` also surfaces the bare-symbol note matching mod.py's symbol.
    let imp_out = String::from_utf8_lossy(
        &eg(&repo)
            .args(["impact", "mod.py"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(imp_out.contains("bare-target-gotcha"), "{imp_out}");
}

#[test]
fn tc_d03_d05_line_shift_crlf_and_doctor_three_way_parity() {
    let repo = temp_repo("adv-anchor-doctor");
    seed_mod_and_caller(&repo);
    write(
        &repo,
        "mod.py",
        "def target_fn():\n    return 1\n\ndef sibling_fn():\n    return 2\n",
    );
    write(&repo, "lines.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    // 1. Valid symbol note (`mod.py#target_fn`)
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "valid-sym",
            "--kind",
            "gotcha",
            "--refs",
            "mod.py#target_fn",
            "--body",
            "keeps valid across line shifts and CRLF",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    // 2. Valid line-range note (`lines.rs:1-2`)
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "line-range-note",
            "--kind",
            "fact",
            "--refs",
            "lines.rs:1-2",
            "--body",
            "lines 1..2 contract",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    // TC-D03 & TC-D04: Insert 20 comment lines above target_fn AND convert mod.py + lines.rs to CRLF.
    let shifted = format!(
        "{}def target_fn():\r\n    return 1\r\n\r\ndef sibling_fn():\r\n    return 2\r\n",
        "# comment line\r\n".repeat(20)
    );
    write(&repo, "mod.py", &shifted);
    write(&repo, "lines.rs", "fn a() {}\r\nfn b() {}\r\nfn c() {}\r\n");
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    for k in ["valid-sym", "line-range-note"] {
        let (c, out, e) = mem_out(&repo, &["get", k]);
        assert_eq!(c, 0, "{out}{e}");
        assert!(!out.contains("[stale-ref]"), "{k} falsely stale: {out}");
    }

    // Add 1 Broken note (`missing.py`) and modify `lines.rs` -> shorten to 1 line (TC-D09) -> Modified.
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "broken-note",
            "--kind",
            "fact",
            "--refs",
            "missing.py",
            "--body",
            "missing file",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "mod-range",
            "--kind",
            "fact",
            "--refs",
            "lines.rs:2-3",
            "--body",
            "lines 2..3",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    write(&repo, "lines.rs", "fn only_one() {}\n");
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    let (c, out_mod, e) = mem_out(&repo, &["get", "mod-range"]);
    assert_eq!(c, 0, "{out_mod}{e}");
    assert!(
        out_mod.contains("[modified-ref]"),
        "shortened file must be modified: {out_mod}"
    );

    // TC-D05: `eg doctor` agrees with `mem get` & `mem query --stale` (1 broken, 2 modified: line-range-note + mod-range; valid-sym is Valid).
    let doc_out =
        String::from_utf8_lossy(&eg(&repo).args(["doctor"]).output().unwrap().stdout).into_owned();
    assert!(
        doc_out.contains("3 stale refs (1 broken, 2 modified)"),
        "doctor mismatch:\n{doc_out}"
    );
    let (c, stale_out, e) = mem_out(&repo, &["query", "--all", "--stale"]);
    assert_eq!(c, 0, "{stale_out}{e}");
    assert!(!stale_out.contains("valid-sym"), "{stale_out}");
    assert!(
        stale_out.contains("broken-note") && stale_out.contains("mod-range"),
        "{stale_out}"
    );
}

#[test]
fn tc_d06_d08_and_d10_ambiguous_bare_symbol_touch_before_build_and_deleted_symbol() {
    let repo = temp_repo("adv-anchor-edge");
    write(&repo, "src_a.py", "def parse():\n    return 1\n");
    write(&repo, "src_b.py", "def parse():\n    return 2\n");
    write(
        &repo,
        "only.py",
        "def vanish():\n    return 3\n\ndef keep():\n    return 4\n",
    );

    // TC-D07: Write `only.py#vanish` BEFORE `eg build` -> [unverified], then build + touch -> Valid.
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "pre-build-sym",
            "--kind",
            "gotcha",
            "--refs",
            "only.py#vanish",
            "--body",
            "vanish warning",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, out, e) = mem_out(&repo, &["get", "pre-build-sym"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("[unverified]"), "{out}");

    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");
    let (c, o, e) = mem_out(&repo, &["touch", "pre-build-sym"]);
    assert_eq!(c, 0, "{o}{e}");
    let (c, out, e) = mem_out(&repo, &["get", "pre-build-sym"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(
        !out.contains("[unverified]") && !out.contains("[stale-ref]"),
        "{out}"
    );
    assert!(out.ends_with("revs: 1\n"), "{out}");

    // TC-D06: Ambiguous bare symbol (`parse` in src_a.py & src_b.py) stays [unverified], not [broken-ref].
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "ambig-sym",
            "--kind",
            "fact",
            "--refs",
            "parse",
            "--body",
            "ambiguous parse",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, out, e) = mem_out(&repo, &["get", "ambig-sym"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(
        out.contains("[unverified]") && !out.contains("[broken-ref]"),
        "{out}"
    );

    // TC-D08: Delete `vanish` while `only.py` remains -> [stale-ref] [broken-ref] and skipped on context.
    write(&repo, "only.py", "def keep():\n    return 4\n");
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");
    let (c, out, e) = mem_out(&repo, &["get", "pre-build-sym"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("[stale-ref] [broken-ref]"), "{out}");

    // TC-D10: Multi-symbol `eg context` caps at 2 gotcha/decision notes and skips fact/directive.
    for (k, kind) in [
        ("g1", "gotcha"),
        ("g2", "decision"),
        ("g3", "gotcha"),
        ("f1", "fact"),
        ("d1", "directive"),
    ] {
        let (c, o, e) = mem_out(
            &repo,
            &[
                "write",
                k,
                "--kind",
                kind,
                "--refs",
                "only.py#keep",
                "--body",
                "DO: keep safe | AVOID: unsafe",
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }
    let ctx_out = String::from_utf8_lossy(
        &eg(&repo)
            .args(["context", "keep", "src_a.parse"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(ctx_out.contains("memory (2):"), "{ctx_out}");
    assert!(
        !ctx_out.contains("f1") && !ctx_out.contains("d1"),
        "{ctx_out}"
    );
}
