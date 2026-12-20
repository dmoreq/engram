//! Integration tests: Memory v6 & Pillar 0 contracts.

use super::common::*;

fn write_global(repo: &Path, global_dir: &Path, args: &[&str]) -> (i32, String, String) {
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
fn directive_always_and_domain_pinned_in_mem_query_and_mcp_first_call() {
    let repo = temp_repo("v6-dir-pin");
    let global_dir = temp_repo("v6-dir-pin-global");

    // Global `always` directive + local shadow of same key, plus domain directive.
    let (c, o, e) = write_global(
        &repo,
        &global_dir,
        &[
            "write",
            "style-always",
            "--kind",
            "directive",
            "--tags",
            "always",
            "--body",
            "DO: global concise prose\nAVOID: global verbosity",
            "--global",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, o, e) = write_global(
        &repo,
        &global_dir,
        &[
            "write",
            "style-always",
            "--kind",
            "directive",
            "--tags",
            "always",
            "--body",
            "DO: local concise prose\nAVOID: local verbosity",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, o, e) = write_global(
        &repo,
        &global_dir,
        &[
            "write",
            "test-rule",
            "--kind",
            "directive",
            "--tags",
            "test",
            "--body",
            "DO: run pytest -n 4\nAVOID: slow serial runs",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, o, e) = write_global(
        &repo,
        &global_dir,
        &[
            "write",
            "cache-fact",
            "--kind",
            "fact",
            "--body",
            "redis cache expires in 60s",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    // 1. Query matching FTS hit ("redis") pins `always` directive, local shadows global.
    let (c, out, e) = write_global(&repo, &global_dir, &["query", "redis"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("key=style-always [directive]"), "{out}");
    assert!(out.contains("local concise prose"), "{out}");
    assert!(!out.contains("global concise prose"), "{out}");
    assert!(out.contains("cache-fact"), "{out}");

    // 2. Negative miss: 0 FTS/ref hits and 0 domain-matched directives -> exit 1 even with `always`.
    let (c, _out, err) = write_global(&repo, &global_dir, &["query", "zzz-nonexistent-token"]);
    assert_eq!(c, 1, "{err}");

    // 3. Domain directive match ("testing" triggers `test` facet without FTS hit) -> exit 0 and pins both `always` + `test`.
    let (c, out, e) = write_global(&repo, &global_dir, &["query", "testing"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("key=test-rule [directive]"), "{out}");
    assert!(out.contains("key=style-always [directive]"), "{out}");
}

#[test]
fn directive_write_emits_avoid_and_tag_overlap_hints_on_stdout() {
    let repo = temp_repo("v6-write-hints");
    write(&repo, "lib.py", "def helper():\n    return 1\n");

    // Seed an existing note anchored to lib.py and an existing directive tagged `test`.
    let (c, _, e) = mem_out(
        &repo,
        &[
            "write",
            "lib-anchor",
            "--kind",
            "fact",
            "--body",
            "helper returns 1",
            "--refs",
            "lib.py",
        ],
    );
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = mem_out(
        &repo,
        &[
            "write",
            "dir-test-1",
            "--kind",
            "directive",
            "--tags",
            "test",
            "--body",
            "DO: use fixtures\nAVOID: global state",
        ],
    );
    assert_eq!(c, 0, "{e}");

    // Write a directive missing `AVOID:`, sharing `test` tag, and overlapping `lib.py` ref.
    let (c, out, e) = mem_out(
        &repo,
        &[
            "write",
            "dir-test-2",
            "--kind",
            "directive",
            "--tags",
            "test",
            "--refs",
            "lib.py",
            "--body",
            "DO: isolate unit tests",
        ],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(
        out.contains("hint: directive has no 'AVOID:' line"),
        "{out}"
    );
    assert!(
        out.contains("hint: existing directive(s) share tag 'test' (dir-test-1)"),
        "{out}"
    );
    assert!(
        out.contains("hint: 1 other note(s) anchor 'lib.py' (lib-anchor)"),
        "{out}"
    );
}

#[test]
fn cross_store_single_global_hit_does_not_invert_local_rank() {
    let repo = temp_repo("v6-cross-rank");
    let global_dir = temp_repo("v6-cross-rank-global");

    // 6 local notes with strong FTS match on "resolver confidence".
    for i in 1..=6 {
        let (c, o, e) = write_global(
            &repo,
            &global_dir,
            &[
                "write",
                &format!("local-resolver-{i}"),
                "--kind",
                "decision",
                "--body",
                &format!("resolver confidence tier {i} resolver confidence"),
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }

    // 1 newer weak global hit (only matches "resolver" once).
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let (c, o, e) = write_global(
        &repo,
        &global_dir,
        &[
            "write",
            "global-weak",
            "--kind",
            "fact",
            "--body",
            "unrelated prose mentioning resolver once at the end",
            "--global",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    let (c, out, e) = write_global(
        &repo,
        &global_dir,
        &["query", "resolver", "confidence", "--limit", "10"],
    );
    assert_eq!(c, 0, "{out}{e}");
    let first_row = out
        .lines()
        .find(|l| l.starts_with("key="))
        .expect("first row");
    assert!(
        first_row.starts_with("key=local-resolver-"),
        "local must rank #1, got: {out}"
    );

    // `--all` lists all local notes before global notes.
    let (c, out_all, e) = write_global(&repo, &global_dir, &["query", "--all", "--limit", "10"]);
    assert_eq!(c, 0, "{out_all}{e}");
    let keys: Vec<&str> = out_all.lines().filter(|l| l.starts_with("key=")).collect();
    let global_pos = keys
        .iter()
        .position(|l| l.contains("key=global-weak"))
        .expect("global-weak present");
    assert_eq!(
        global_pos,
        keys.len() - 1,
        "all local notes must precede global in --all: {keys:?}"
    );
}

#[test]
fn ast_symbol_hash_stays_valid_when_unrelated_function_changes() {
    let repo = temp_repo("v6-ast-hash");
    write(
        &repo,
        "mod.py",
        "def target_fn():\n    return 1\n\ndef sibling_fn():\n    return 2\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    let (c, out, e) = mem_out(
        &repo,
        &[
            "write",
            "target-note",
            "--kind",
            "gotcha",
            "--body",
            "target_fn returns 1",
            "--refs",
            "mod.py#target_fn",
        ],
    );
    assert_eq!(c, 0, "{out}{e}");

    // Edit sibling_fn only and rebuild -> target_fn anchor stays Valid.
    write(
        &repo,
        "mod.py",
        "def target_fn():\n    return 1\n\ndef sibling_fn():\n    return 999\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");
    let (c, out, e) = mem_out(&repo, &["get", "target-note"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(
        !out.contains("[stale-ref]"),
        "sibling edit kept valid: {out}"
    );

    // Edit target_fn body and rebuild -> [stale-ref] [modified-ref].
    write(
        &repo,
        "mod.py",
        "def target_fn():\n    return 42\n\ndef sibling_fn():\n    return 999\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");
    let (c, out, e) = mem_out(&repo, &["get", "target-note"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(
        out.contains("[stale-ref]") && out.contains("[modified-ref]"),
        "target edit must flag stale+modified: {out}"
    );

    // `eg mem touch` re-locks anchor_hash and clears [stale-ref] without bumping rev.
    let (c, tout, e) = mem_out(&repo, &["touch", "target-note"]);
    assert_eq!(c, 0, "{tout}{e}");
    let (c, out, e) = mem_out(&repo, &["get", "target-note"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(!out.contains("[stale-ref]"), "touch clears stale: {out}");
    assert!(out.contains("key=target-note r1 gotcha "), "{out}");
    assert!(out.ends_with("revs: 1\n"), "{out}");
}

#[test]
fn global_note_skips_local_broken_ref_penalty() {
    let repo = temp_repo("v6-global-ref");
    let global_dir = temp_repo("v6-global-ref-store");

    let (c, o, e) = write_global(
        &repo,
        &global_dir,
        &[
            "write",
            "global-ref-note",
            "--kind",
            "fact",
            "--body",
            "note referencing another repo file",
            "--refs",
            "nonexistent_other_repo/file.rs",
            "--global",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    let (c, out, e) = write_global(&repo, &global_dir, &["query", "another", "repo"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("global-ref-note"), "{out}");
    assert!(!out.contains("[broken-ref]"), "{out}");
    assert!(!out.contains("[stale-ref]"), "{out}");
}

#[test]
fn adaptive_max_bytes_emits_full_plus_summary_overflow() {
    let repo = temp_repo("v6-adaptive-bytes");
    for i in 1..=6 {
        let (c, o, e) = mem_out(
            &repo,
            &[
                "write",
                &format!("overflow-{i}"),
                "--kind",
                "fact",
                "--body",
                &format!(
                    "overflow note {i} with enough detail text to consume budget bytes cleanly"
                ),
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }

    // Budget 450 fits some full notes + summary overflow lines.
    let (c, out, e) = mem_out(
        &repo,
        &["query", "--all", "--limit", "10", "--max-bytes", "450"],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.len() <= 450, "len={} > 450: {out}", out.len());
    assert!(
        out.contains("full + ") && out.contains("summary of 6 notes"),
        "{out}"
    );

    // Budget 210 where note #1 exceeds remaining budget -> 0 full + M summary.
    let (c, out_zero, e) = mem_out(
        &repo,
        &["query", "--all", "--limit", "10", "--max-bytes", "210"],
    );
    assert_eq!(c, 0, "{out_zero}{e}");
    assert!(
        out_zero.len() <= 210,
        "len={} > 210: {out_zero}",
        out_zero.len()
    );
    assert!(
        out_zero.contains("0 full + ") && out_zero.contains("summary of 6 notes"),
        "{out_zero}"
    );

    // --compact mode emits single-line cards within budget.
    let (c, out_compact, e) = mem_out(
        &repo,
        &["query", "--all", "--compact", "--max-bytes", "320"],
    );
    assert_eq!(c, 0, "{out_compact}{e}");
    assert!(
        out_compact.len() <= 320,
        "len={} > 320: {out_compact}",
        out_compact.len()
    );
    assert!(out_compact.contains("overflow-"), "{out_compact}");
}

#[test]
fn compact_query_preserves_stale_ref_tags_and_leaves_valid_notes_untagged() {
    let repo = temp_repo("compact-stale");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/fresh.py"), "def fresh():\n    return 1\n").unwrap();
    std::fs::write(repo.join("src/mod.py"), "def changed():\n    return 1\n").unwrap();
    std::fs::write(repo.join("src/gone.py"), "def gone():\n    return 1\n").unwrap();
    let built = eg(&repo).args(["build"]).output().unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );

    for (key, r) in [
        ("fresh-note", "src/fresh.py"),
        ("mod-note", "src/mod.py"),
        ("gone-note", "src/gone.py"),
    ] {
        let (c, out, e) = mem_out(
            &repo,
            &[
                "write",
                key,
                "--kind",
                "fact",
                "--refs",
                r,
                "--body",
                "note body",
            ],
        );
        assert_eq!(c, 0, "{out}{e}");
    }

    std::fs::write(repo.join("src/mod.py"), "def changed():\n    return 2\n").unwrap();
    std::fs::remove_file(repo.join("src/gone.py")).unwrap();

    let (c, all_out, e) = mem_out(&repo, &["query", "--all", "--compact", "--limit", "10"]);
    assert_eq!(c, 0, "{all_out}{e}");
    let fresh_line = all_out
        .lines()
        .find(|l| l.starts_with("key=fresh-note "))
        .expect("missing fresh-note");
    assert!(
        fresh_line.starts_with("key=fresh-note [fact] ("),
        "valid note should stay untagged: {fresh_line}"
    );
    assert!(!fresh_line.contains("[stale-ref]"), "{fresh_line}");

    let (c, stale_out, e) = mem_out(&repo, &["query", "--stale", "--compact", "--limit", "10"]);
    assert_eq!(c, 0, "{stale_out}{e}");
    let mod_line = stale_out
        .lines()
        .find(|l| l.starts_with("key=mod-note "))
        .expect("missing mod-note");
    let gone_line = stale_out
        .lines()
        .find(|l| l.starts_with("key=gone-note "))
        .expect("missing gone-note");
    assert!(
        mod_line.contains("[fact] [stale-ref] [modified-ref] ("),
        "modified note missing tags: {mod_line}"
    );
    assert!(
        gone_line.contains("[fact] [stale-ref] [broken-ref] ("),
        "broken note missing tags: {gone_line}"
    );
    assert!(!stale_out.contains("fresh-note"), "{stale_out}");
}
