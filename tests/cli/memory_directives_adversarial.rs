//! Adversarial CLI tests for Pillar 0 directives, domain boundaries, and budgets.

use super::common::*;

fn mem_with_global(repo: &Path, global_dir: &Path, args: &[&str]) -> (i32, String, String) {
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
fn tc_a01_a03_untagged_and_unknown_tag_directives_fallback_to_always() {
    let repo = temp_repo("adv-dir-always");
    let global_dir = temp_repo("adv-dir-always-g");

    for (key, tags) in [
        ("untagged-dir", ""),
        ("custom-tag-dir", "workflow style"),
        ("mixed-always", "report always"),
    ] {
        let mut args = vec!["write", key, "--kind", "directive", "--global"];
        if !tags.is_empty() {
            args.extend(["--tags", tags]);
        }
        args.extend(["--body", "DO: stay empirical\nAVOID: guessing"]);
        let (c, o, e) = mem_with_global(&repo, &global_dir, &args);
        assert_eq!(c, 0, "{o}{e}");
    }
    let (c, o, e) = mem_with_global(
        &repo,
        &global_dir,
        &[
            "write",
            "cache-fact",
            "--kind",
            "fact",
            "--body",
            "redis ttl 60s",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    let (c, out, e) = mem_with_global(&repo, &global_dir, &["query", "redis"]);
    assert_eq!(c, 0, "{out}{e}");
    for key in ["untagged-dir", "custom-tag-dir", "mixed-always"] {
        assert!(
            out.contains(&format!("key={key} [directive] (always)")),
            "{out}"
        );
    }
}

#[test]
fn tc_a04_a10_directive_clause_parsing_truncation_and_hints() {
    let repo = temp_repo("adv-dir-parse");
    // TC-A04: AVOID before DO emits no missing-AVOID hint.
    let (c, out, e) = mem_out(
        &repo,
        &[
            "write",
            "rev-order",
            "--kind",
            "directive",
            "--tags",
            "always",
            "--body",
            "AVOID: bare numbers\nDO: add charts",
        ],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(!out.contains("no 'AVOID:' line"), "{out}");

    // TC-A05 & TC-A06: bullets, mixed case, and inline "avoid:" in DO prose.
    let (c, out, e) = mem_out(
        &repo,
        &[
            "write",
            "bullet-inline",
            "--kind",
            "directive",
            "--tags",
            "always",
            "--body=- Do: Document traps to avoid: deadlocks\nand leaks\n* Avoid: raw locks",
        ],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(!out.contains("no 'AVOID:' line"), "{out}");

    // TC-A07: plain prose emits missing-AVOID hint.
    let (c, out, e) = mem_out(
        &repo,
        &[
            "write",
            "prose-only",
            "--kind",
            "directive",
            "--tags",
            "always",
            "--body",
            "Always reply concisely in Vietnamese",
        ],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(
        out.contains("hint: directive has no 'AVOID:' line"),
        "{out}"
    );

    // TC-A10: updating same key clears missing-AVOID hint without self-overlap.
    let (c, out, e) = mem_out(
        &repo,
        &[
            "write",
            "prose-only",
            "--kind",
            "directive",
            "--tags",
            "always",
            "--body",
            "DO: reply concisely in Vietnamese\nAVOID: verbose filler",
        ],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("rev 2 written (supersedes rev 1)"), "{out}");
    assert!(!out.contains("no 'AVOID:' line"), "{out}");

    // TC-A08: Vietnamese NFC + NFD > 220 chars truncates cleanly without UTF-8 panic.
    let nfd_long = format!(
        "DO: {} | AVOID: {}",
        "Ti\u{0065}\u{0302}\u{0301}ng Vi\u{0065}\u{0323}\u{0302}t ".repeat(20),
        "bỏ dấu sai".repeat(5)
    );
    let (c, o, e) = mem_out(
        &repo,
        &[
            "write",
            "vn-long",
            "--kind",
            "directive",
            "--tags",
            "always",
            "--body",
            &nfd_long,
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    let (c, compact, e) = mem_out(
        &repo,
        &["query", "--kind", "directive", "--compact", "--limit", "10"],
    );
    assert_eq!(c, 0, "{compact}{e}");
    assert!(
        compact.contains("key=rev-order [directive] (always) DO: add charts | AVOID: bare numbers"),
        "{compact}"
    );
    assert!(compact.contains("key=bullet-inline [directive] (always) DO: Document traps to avoid: deadlocks and leaks | AVOID: raw locks"), "{compact}");
    for line in compact.lines().filter(|l| l.starts_with("key=")) {
        assert!(line.chars().count() <= 220, "card > 220 chars: {line}");
    }

    // TC-A09: >3 overlapping directives on `test` caps hint at 3 keys.
    for i in 1..=5 {
        let (c, out, e) = mem_out(
            &repo,
            &[
                "write",
                &format!("t-dir-{i}"),
                "--kind",
                "directive",
                "--tags",
                "test",
                "--body",
                "DO: isolate\nAVOID: shared state",
            ],
        );
        assert_eq!(c, 0, "{out}{e}");
        if i == 5 {
            let hint = out
                .lines()
                .find(|l| l.contains("share tag 'test'"))
                .expect("overlap hint");
            let inner = hint.split('(').nth(2).unwrap().split(')').next().unwrap();
            assert_eq!(inner.split(", ").count(), 3, "{hint}");
        }
    }
}

#[test]
fn tc_b01_b03_word_bounded_domain_detection_preserves_exit1() {
    let repo = temp_repo("adv-domain-bounds");
    let global_dir = temp_repo("adv-domain-bounds-g");

    for (key, tags, body) in [
        ("ui-rule", "ui", "DO: warm palette | AVOID: neon"),
        ("git-rule", "git", "DO: atomic commits | AVOID: force push"),
        (
            "schema-rule",
            "schema",
            "DO: parameterize sql | AVOID: string concat",
        ),
        (
            "design-rule",
            "design",
            "DO: modular layout | AVOID: clutter",
        ),
        (
            "docs-rule",
            "docs",
            "DO: concise readme | AVOID: stale specs",
        ),
        (
            "always-rule",
            "always",
            "DO: stay factual | AVOID: guessing",
        ),
    ] {
        let (c, o, e) = mem_with_global(
            &repo,
            &global_dir,
            &[
                "write",
                key,
                "--kind",
                "directive",
                "--tags",
                tags,
                "--global",
                "--body",
                body,
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }

    // Substring traps must not match any domain and must preserve exit 1.
    let (c, out, err) = mem_with_global(
        &repo,
        &global_dir,
        &[
            "query",
            "require quick build uuid print process doctor inspect prefix",
        ],
    );
    assert_eq!(
        c, 1,
        "expected exit 1 on non-matching terms, got stdout={out} stderr={err}"
    );

    // "bảng màu" triggers `design`, NOT `schema`.
    let (c, out, e) = mem_with_global(&repo, &global_dir, &["query", "bảng màu"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("design-rule"), "{out}");
    assert!(
        !out.contains("schema-rule"),
        "bảng màu must not trigger schema: {out}"
    );

    // "bảng sqlite" triggers `schema`.
    let (c, out, e) = mem_with_global(&repo, &global_dir, &["query", "bảng sqlite"]);
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("schema-rule"), "{out}");
}

#[test]
fn tc_c01_c03_and_f01_f02_budget_reservation_and_dedup() {
    let repo = temp_repo("adv-budget");
    let global_dir = temp_repo("adv-budget-g");

    for key in ["empirical-dir", "concise-dir"] {
        let (c, o, e) = mem_with_global(
            &repo,
            &global_dir,
            &[
                "write",
                key,
                "--kind",
                "directive",
                "--tags",
                "always",
                "--global",
                "--body",
                "DO: verify empirically first\nAVOID: unverified claims",
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }

    for i in 1..=5 {
        let body = format!(
            "\n\n  bigpayload {i} đầu dòng tiếng Việt dài hơn bình thường {}",
            "x".repeat(420)
        );
        let (c, o, e) = mem_with_global(
            &repo,
            &global_dir,
            &[
                "write",
                &format!("big-{i}"),
                "--kind",
                "fact",
                "--body",
                &body,
            ],
        );
        assert_eq!(c, 0, "{o}{e}");
    }

    // TC-C01: under 2048 B, pinned directives survive by folding notes to summary.
    let (c, out, e) = mem_with_global(
        &repo,
        &global_dir,
        &["query", "bigpayload", "--limit", "5", "--max-bytes", "2048"],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.len() <= 2048, "len={} > 2048:\n{out}", out.len());
    assert!(
        out.contains("directives (2):"),
        "directives dropped:\n{out}"
    );
    assert!(
        out.contains("empirical-dir") && out.contains("concise-dir"),
        "{out}"
    );

    // TC-F01: sweep budgets from 128..=32768, always <= max_bytes and valid UTF-8.
    for budget in [128, 135, 200, 450, 768, 2048, 32768] {
        let b_str = budget.to_string();
        let (c, out, e) = mem_with_global(
            &repo,
            &global_dir,
            &["query", "--all", "--limit", "10", "--max-bytes", &b_str],
        );
        assert_eq!(c, 0, "budget={budget}: {out}{e}");
        assert!(
            out.len() <= budget,
            "budget={budget} exceeded: {}",
            out.len()
        );
    }

    // TC-C03: querying directly for "empirical" keeps empirical-dir once, not duplicated in directives().
    let (c, out, e) = mem_with_global(&repo, &global_dir, &["query", "empirical"]);
    assert_eq!(c, 0, "{out}{e}");
    assert_eq!(out.matches("empirical-dir").count(), 1, "{out}");

    // TC-F02: 8192 B note under 512 B falls back to 0 full + M summary.
    let huge = format!("hugetoken {}", "a".repeat(8180));
    let (c, o, e) = mem_with_global(
        &repo,
        &global_dir,
        &["write", "huge-8k", "--kind", "fact", "--body", &huge],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, out, e) = mem_with_global(
        &repo,
        &global_dir,
        &["query", "hugetoken", "--max-bytes", "512"],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.len() <= 512, "len={}", out.len());
    assert!(out.contains("0 full + 1 summary"), "{out}");

    // TC-F06: leading blank lines skipped in compact summary.
    let (c, out, e) = mem_with_global(
        &repo,
        &global_dir,
        &["query", "bigpayload", "--compact", "--limit", "1"],
    );
    assert_eq!(c, 0, "{out}{e}");
    assert!(out.contains("bigpayload"), "blank first line leaked: {out}");
}

#[test]
fn tc_e01_and_f05_local_shadow_hides_stale_global_and_dead_flags_exit2() {
    let repo = temp_repo("adv-shadow-dead");
    let global_dir = temp_repo("adv-shadow-dead-g");

    let (c, o, e) = mem_with_global(
        &repo,
        &global_dir,
        &[
            "write",
            "cache-backend",
            "--kind",
            "decision",
            "--global",
            "--body",
            "use redis cluster",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");
    let (c, o, e) = mem_with_global(
        &repo,
        &global_dir,
        &[
            "write",
            "cache-backend",
            "--kind",
            "decision",
            "--body",
            "use valkey cluster",
        ],
    );
    assert_eq!(c, 0, "{o}{e}");

    // TC-E01: Local shadow with different body hides global match on "redis".
    let (c, out, err) = mem_with_global(&repo, &global_dir, &["query", "redis"]);
    assert_eq!(c, 1, "shadowed global leaked: stdout={out} stderr={err}");

    // TC-F05: All 9 removed v5 subcommands/flags exit 2.
    let dead_cases: &[&[&str]] = &[
        &["gc"],
        &["query", "--explain"],
        &["query", "--since", "2026-01-01"],
        &["query", "--until", "2026-12-31"],
        &["query", "--scope", "session"],
        &["query", "--include-superseded"],
        &["write", "k", "--kind", "task", "--body", "b"],
        &["write", "k", "--scope", "session", "--body", "b"],
        &["write", "k", "--ttl", "3600", "--body", "b"],
        &["write", "k", "--supersedes", "old", "--body", "b"],
    ];
    for args in dead_cases {
        let (c, _o, _e) = mem_with_global(&repo, &global_dir, args);
        assert_eq!(c, 2, "expected exit 2 for {args:?}, got {c}");
    }
}
