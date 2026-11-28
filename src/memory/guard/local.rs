//! Repo-local guarding-note lookup for the build's edit hints.
//!
//! A build hint describes the files this build actually re-read, so it must
//! answer from the repository's own memory store. The general ambient retrieval
//! in `guard.rs` deliberately widens to the global store; reusing it here would
//! attach another repository's notes to this repository's diff. This helper is
//! infallible by contract: a missing or skewed local store is an empty answer,
//! never a build failure.

use std::collections::HashSet;
use std::path::Path;

use super::{collect_guards, GuardQuery, GuardedNote};

/// Active gotcha/decision notes in `<root>/.engram/memory.db` whose `refs`
/// match one of `paths` or `symbols`. Never reads the global store.
pub fn find_local_guarding_notes(
    root: &Path,
    paths: &[&str],
    symbols: &[&str],
) -> Vec<GuardedNote> {
    if paths.is_empty() && symbols.is_empty() {
        return Vec::new();
    }
    let Ok(conn) = crate::db::open_memory_query(root) else {
        return Vec::new();
    };
    let q = GuardQuery(
        crate::db::unix_now(),
        paths,
        symbols,
        &["decision", "gotcha"],
        usize::MAX,
    );
    let (mut results, mut seen_keys) = (Vec::new(), HashSet::new());
    collect_guards(&conn, &q, &mut seen_keys, &mut results);
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_store_answers_empty() {
        let root = crate::db::test_support::temp_root("guard-local-absent");
        assert!(find_local_guarding_notes(&root, &["src/a.rs"], &[]).is_empty());
        crate::db::test_support::remove_tree(&root);
    }

    #[test]
    fn empty_targets_skip_the_store_open() {
        let root = crate::db::test_support::temp_root("guard-local-empty");
        assert!(find_local_guarding_notes(&root, &[], &[]).is_empty());
        crate::db::test_support::remove_tree(&root);
    }
}
