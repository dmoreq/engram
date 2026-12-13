//! Integration test: doc summaries feed `eg search` conceptual recall
//! (schema v15) while exact-identity ranking is preserved.

use super::common::*;

#[test]
fn search_conceptual_terms_match_doc_summary() {
    let repo = temp_repo("search-doc-summary");
    write(
        &repo,
        "util.py",
        "def identity(value):\n    \"\"\"Return the value as is.\"\"\"\n    return value\n\n\ndef unrelated(value):\n    return value\n",
    );
    write(
        &repo,
        "app.py",
        "from util import identity\n\ndef use():\n    return identity(1)\n",
    );
    let (code, _out, err) = build(&repo);
    assert_eq!(code, 0, "{err}");

    // Conceptual query: only the docstring carries these prose terms.
    let conceptual = eg(&repo).args(["search", "return as is"]).output().unwrap();
    let out = String::from_utf8_lossy(&conceptual.stdout);
    assert_eq!(conceptual.status.code(), Some(0), "{out}");
    assert!(out.contains("util.identity"), "{out}");
    assert!(out.contains("[callers=1]"), "{out}");
    assert!(!out.contains("util.unrelated"), "{out}");

    // Exact identity still ranks first when the identifier is the query.
    let exact = eg(&repo).args(["search", "identity"]).output().unwrap();
    let exact_out = String::from_utf8_lossy(&exact.stdout);
    assert_eq!(exact.status.code(), Some(0), "{exact_out}");
    let first = exact_out.lines().next().unwrap_or_default();
    assert!(first.contains("util.identity"), "{exact_out}");
}
