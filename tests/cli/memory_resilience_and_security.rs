//! Adversarial CLI tests for import hygiene, rev preservation, FTS5/LIKE fuzzing,
//! multi-thread WAL concurrency, schema/corrupt gates, and security boundaries.

use super::common::*;

#[test]
fn tc_e04_e08_fts_fuzzing_like_wildcards_admission_vn_unicode_and_flags() {
    let repo = temp_repo("adv-fts-vn");

    // TC-E07: Write Vietnamese NFC with `đ`/`Đ` and test NFD + ascii-folded cross-match.
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "vn-config-path",
            "--kind",
            "fact",
            "--tags",
            "cấu_hình",
            "--refs",
            "src/fooXbar.rs",
            "--body",
            "Đường dẫn cấu hình mặc định trong hệ thống",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    // NFD ascii-folded query matches NFC `Đường dẫn cấu hình`.
    let (c, out, e) = mem_out(&repo, &["query", "duong dan cau hinh"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("vn-config-path"), "{out}");

    // TC-E04: Hostile FTS5 syntax characters never trigger exit 6.
    let (c, _out, err) = mem_out(
        &repo,
        &["query", "NEAR(a b) \"unclosed * OR NOT c++ a/b#c:1-2"],
    );
    assert_eq!(
        c, 1,
        "hostile FTS syntax must cleanly return exit 1, got {c}: {err}"
    );

    // TC-E05: `--ref` SQL LIKE wildcards (`_`) must not match `fooXbar.rs` with `foo_bar.rs`.
    let (c, _out, err) = mem_out(&repo, &["query", "--all", "--ref", "foo_bar.rs"]);
    assert_eq!(c, 1, "LIKE wildcard leaked: {err}");
    let (c, out, e) = mem_out(&repo, &["query", "--all", "--ref", "./src/fooXbar.rs"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("vn-config-path"), "{out}");

    // TC-E06: Admission invariant: unrelated fresh local note never leaks on non-matching terms.
    let (c, _out, err) = mem_out(&repo, &["query", "completely_unrelated_xyz"]);
    assert_eq!(c, 1, "{err}");

    // TC-E08: Conflicting flags -> exit 2; whitespace-only query -> `--all`.
    assert_eq!(mem_out(&repo, &["query", "--local", "--global"]).0, 2);
    assert_eq!(mem_out(&repo, &["query", "--all", "term"]).0, 2);
    let (c, out, e) = mem_out(&repo, &["query", "   \t  "]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("vn-config-path"), "{out}");
}

#[test]
fn tc_g01_g05_import_hygiene_rev_preservation_and_v5_migration() {
    let src = temp_repo("adv-imp-src");
    let dst = temp_repo("adv-imp-dst");
    write(&dst, "src/lib.rs", "pub fn ok() {}\n");

    // TC-G02 & TC-G04: Bump a note to rev 3 + test idempotent replay with reordered tags/refs/`./`.
    for body in ["v1", "v2", "v3 final"] {
        let (c, o, e) = mem_out(
            &src,
            &[
                "write",
                "multi-rev",
                "--kind",
                "decision",
                "--tags",
                "beta alpha",
                "--refs",
                "./src/lib.rs src/lib.rs",
                "--body",
                body,
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }
    let (c, replay, e) = mem_out(
        &src,
        &[
            "write",
            "multi-rev",
            "--kind",
            "decision",
            "--tags",
            "alpha beta",
            "--refs",
            "src/lib.rs",
            "--body",
            "v3 final",
        ],
    );
    assert_eq!(c, 0, "{replay}{e}");
    assert!(replay.contains("unchanged at rev 3"), "{replay}");

    let (c, exported, e) = mem_out(&src, &["export"]);
    assert_eq!(c, 0, "{e}");
    let exp_path = dst.join("export.jsonl");
    fs::write(&exp_path, &exported).unwrap();
    let (c, imp_out, e) = mem_out(&dst, &["import", exp_path.to_str().unwrap()]);
    assert_eq!(c, 0, "{imp_out}{e}");
    assert!(
        imp_out.contains("imported 1, skipped 0, conflicts 0"),
        "{imp_out}"
    );

    let (c, got, e) = mem_out(&dst, &["get", "multi-rev"]);
    assert_eq!(c, 0, "{got}{e}");
    assert!(
        got.contains("key=multi-rev r3 decision "),
        "rev lost on import: {got}"
    );
    assert!(
        got.ends_with("revs: 3\n"),
        "revs count lost on import: {got}"
    );

    // TC-G01 & TC-G05: Reject unsafe refs (`../`, `.engram/`, `.tmp/`, `-flag`) and `reuse-allow/*` on import with exit 2.
    for (idx, bad_line) in [
        r#"{"key":"bad1","kind":"fact","body":"b","refs":"../../etc/passwd"}"#,
        r#"{"key":"bad2","kind":"fact","body":"b","refs":".engram/memory.db"}"#,
        r#"{"key":"bad3","kind":"fact","body":"b","refs":".tmp/scratch.rs"}"#,
        r#"{"key":"bad4","kind":"fact","body":"b","refs":"-evil-flag"}"#,
        r#"{"key":"reuse-allow/a->b","kind":"decision","body":"skip"}"#,
    ]
    .iter()
    .enumerate()
    {
        let p = dst.join(format!("bad-{idx}.jsonl"));
        fs::write(&p, format!("{bad_line}\n")).unwrap();
        let (c, o, err) = mem_out(&dst, &["import", p.to_str().unwrap()]);
        assert_eq!(
            c, 2,
            "unsafe import {idx} must exit 2: stdout={o} stderr={err}"
        );
    }

    // TC-G03: v5 JSONL skips `superseded_by != null`, maps `task -> fact`, picks highest `(rev, updated_at)`.
    let v5_path = dst.join("v5.jsonl");
    fs::write(
        &v5_path,
        concat!(
            r#"{"key":"k-mig","rev":1,"kind":"task","scope":"session","body":"old","superseded_by":2,"created_at":10,"updated_at":10}"#, "\n",
            r#"{"key":"k-mig","rev":2,"kind":"task","scope":"durable","body":"winner v2","superseded_by":null,"created_at":10,"updated_at":20}"#, "\n"
        ),
    )
    .unwrap();
    let (c, o, e) = mem_out(&dst, &["import", v5_path.to_str().unwrap()]);
    assert_eq!(c, 0, "{o}{e}");
    let (c, got, e) = mem_out(&dst, &["get", "k-mig"]);
    assert_eq!(c, 0, "{got}{e}");
    assert!(
        got.contains("key=k-mig r2 fact ") && got.contains("winner v2"),
        "{got}"
    );
}

#[test]
fn tc_h01_h06_wal_concurrency_schema_gates_secrets_symlinks_and_readonly() {
    // TC-H01: 4 concurrent writers + 2 readers -> only 0/4 exits, zero UNIQUE leaks, FTS/refs consistent.
    let repo = temp_repo("adv-wal-chaos");
    write(&repo, "src/a.rs", "pub fn a() {}\n");
    let _ = mem_write(&repo, "seed", "initial seed", "fact");
    let mut handles = Vec::new();
    for tid in 0..4 {
        let r = repo.clone();
        handles.push(std::thread::spawn(move || {
            for step in 0..5 {
                let key = format!("w-{tid}-{}", step % 2);
                let body = format!("writer {tid} step {step}");
                let (c, _o, err) = mem_out(
                    &r,
                    &[
                        "write", &key, "--kind", "fact", "--refs", "src/a.rs", "--body", &body,
                    ],
                );
                assert!(c == 0 || c == 4, "unexpected exit {c}: {err}");
                assert!(!err.contains("UNIQUE"), "UNIQUE constraint leaked: {err}");
            }
        }));
    }
    for _ in 0..2 {
        let r = repo.clone();
        handles.push(std::thread::spawn(move || {
            for _ in 0..8 {
                let (c, _o, err) = mem_out(&r, &["query", "--all"]);
                assert!(c == 0 || c == 4, "reader failed {c}: {err}");
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let conn = rusqlite::Connection::open_with_flags(
        repo.join(".engram/memory.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mem_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))
        .unwrap();
    let fts_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM memories_fts", [], |r| r.get(0))
        .unwrap();
    let orphan_refs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memory_refs WHERE memory_id NOT IN (SELECT id FROM memories)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mem_cnt, fts_cnt);
    assert_eq!(orphan_refs, 0);

    // TC-H03: Secret rejection across key, body, tags, refs (write & import).
    let secret = format!("{}_{}", "ghp", "1234567890abcdefghijklmnopqrstuvwxyz12");
    for args in [
        vec!["write", &secret, "--kind", "fact", "--body", "ok"],
        vec!["write", "s1", "--kind", "fact", "--body", &secret],
        vec![
            "write", "s2", "--kind", "fact", "--body", "ok", "--tags", &secret,
        ],
        vec![
            "write", "s3", "--kind", "fact", "--body", "ok", "--refs", &secret,
        ],
    ] {
        let (c, _o, _e) = mem_out(&repo, &args);
        assert_eq!(c, 2, "secret accepted for {args:?}");
    }

    // TC-H05: Read-only query never creates `memory.db` (and `--no-journal` creates zero `.engram/`),
    // and `--global` works outside any git repo.
    let bare = temp_repo("adv-bare-ro");
    assert_eq!(mem_out(&bare, &["query", "anything"]).0, 1);
    assert!(
        !bare.join(".engram/memory.db").exists(),
        "read-only query created memory.db"
    );
    let bare_nj = temp_repo("adv-bare-ro-nj");
    let nj_out = eg(&bare_nj)
        .args(["--no-journal", "mem", "query", "anything"])
        .output()
        .unwrap();
    assert_eq!(nj_out.status.code(), Some(1));
    assert!(
        !bare_nj.join(".engram").exists(),
        "read-only --no-journal query created .engram/"
    );
    let g_only = temp_repo("adv-g-outside");
    let out = eg(&bare)
        .env("ENGRAM_GLOBAL_DIR", &*g_only)
        .args([
            "mem",
            "write",
            "g-out",
            "--global",
            "--kind",
            "fact",
            "--body",
            "works outside git",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // TC-H02 & TC-H04: Schema v5 -> exit 5; symlink memory.db -> exit 2.
    let skew = temp_repo("adv-skew-v5");
    fs::create_dir_all(skew.join(".engram")).unwrap();
    let db_conn = rusqlite::Connection::open(skew.join(".engram/memory.db")).unwrap();
    db_conn.pragma_update(None, "user_version", 5).unwrap();
    drop(db_conn);
    assert_eq!(mem_out(&skew, &["query", "--all"]).0, 5);

    #[cfg(unix)]
    {
        let sym_repo = temp_repo("adv-symlink");
        fs::create_dir_all(sym_repo.join(".engram")).unwrap();
        let target = sym_repo.join("real.db");
        fs::write(&target, b"").unwrap();
        std::os::unix::fs::symlink(&target, sym_repo.join(".engram/memory.db")).unwrap();
        let (c, _o, err) = mem_out(&sym_repo, &["query", "--all"]);
        assert_eq!(c, 6, "{err}");
        assert!(err.contains("refusing symlinked"), "{err}");
    }
}

#[test]
fn tc_h07_provider_secret_rejection_and_safe_env_guidance() {
    let repo = temp_repo("adv-provider-secrets");
    let rejected = [
        (
            "kaggle",
            format!("{}_{}", "KGAT", "a1b2c3d4e5f6g7h8i9j0k1l2"),
        ),
        (
            "google",
            format!("{}{}", "AI", "zaSyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6"),
        ),
        (
            "stripe",
            format!("{}_{}_{}", "sk", "live", "1234567890abcdef1234"),
        ),
        (
            "npm",
            format!("{}_{}", "npm", "aBcDeFgHiJkLmNoPqRsTuVwXyZ01"),
        ),
        (
            "pypi",
            format!("{}-{}", "pypi", "AgEIcHlwaS5vcmcCJDEyMzQ1Njc4"),
        ),
    ];
    for (name, token) in &rejected {
        let key = format!("rej-{name}");
        let body = format!("credential={token}");
        let (c, _o, err) = mem_out(&repo, &["write", &key, "--kind", "gotcha", "--body", &body]);
        assert_eq!(c, 2, "provider token {name} was not rejected: {err}");
    }

    let accepted = [
        (
            "kaggle-env",
            "source ~/.zshrc.secrets for KAGGLE_API_TOKEN before running kaggle mcp",
        ),
        ("google-env", "export GEMINI_API_KEY from ~/.zshrc.secrets"),
        ("stripe-env", "load STRIPE_SECRET_KEY from 1Password vault"),
    ];
    for (key, body) in accepted {
        let (c, o, err) = mem_out(&repo, &["write", key, "--kind", "gotcha", "--body", body]);
        assert_eq!(c, 0, "safe env guidance {key} rejected: {o}{err}");
    }
}
