//! Integration tests for tiered memory FTS fallback (prefix + minimum-overlap
//! OR relaxation) and negative-control precision.

use super::common::*;

#[test]
fn mem_query_tiered_fallback_recovers_prefix_and_partial_overlap_without_noise() {
    let repo = temp_repo("mem-tiered-fallback");

    let (c1, out1, err1) = mem_write(
        &repo,
        "auth-flow",
        "authentication token refresh handles expired sessions",
        "fact",
    );
    assert_eq!(c1, 0, "{out1}{err1}");

    let (c2, out2, err2) = mem_write(
        &repo,
        "db-wal",
        "sqlite journal mode wal prevents reader lock contention",
        "fact",
    );
    assert_eq!(c2, 0, "{out2}{err2}");

    // Tier 2: prefix AND ("auth" matches "authentication").
    let (code, out, err) = mem_out(&repo, &["query", "auth token"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("key=auth-flow"), "got:\n{out}");

    // Tier 3: 4-word query with 3 matching tokens passes min_overlap (2).
    let (code, out, err) = mem_out(&repo, &["query", "sqlite journal wal missingword"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("key=db-wal"), "got:\n{out}");

    // Tier 3 negative control: 4-word query with only 1 matching token misses.
    let (code, _out, _err) = mem_out(&repo, &["query", "sqlite alpha beta gamma"]);
    assert_eq!(code, 1);

    // Tier 3: 2-word query with 1 specific token (>= 4 chars) recovers miss.
    let (code, out, err) = mem_out(&repo, &["query", "sqlite missingword"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("key=db-wal"), "got:\n{out}");

    // Tier 3: 2-word query with only short (< 4 chars) token overlap misses.
    let (code, _out, _err) = mem_out(&repo, &["query", "wal missingword"]);
    assert_eq!(code, 1);
}
