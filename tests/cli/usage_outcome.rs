//! Integration tests: journaled query outcomes distinguish a resolved leaf
//! target (`empty_target`), a true miss (`miss`), and an ambiguous name
//! (`ambiguous`) in `.engram/usage.log` and the `--quality` summary.

use super::common::*;

const FIXTURE: &str = r#"def leaf():
    return 1

class A:
    def helper(self):
        return 2

class B:
    def helper(self):
        return 3
"#;

#[test]
fn callers_journal_outcome_buckets() {
    let repo = temp_repo("usage-outcome");
    write(&repo, "app.py", FIXTURE);
    let build = eg(&repo)
        .env_remove("ENGRAM_NO_JOURNAL")
        .args(["build"])
        .output()
        .unwrap();
    assert_eq!(build.status.code(), Some(0));

    let leaf = eg(&repo)
        .env_remove("ENGRAM_NO_JOURNAL")
        .args(["callers", "leaf"])
        .output()
        .unwrap();
    assert_eq!(leaf.status.code(), Some(1), "leaf has no callers");

    let missing = eg(&repo)
        .env_remove("ENGRAM_NO_JOURNAL")
        .args(["callers", "no_such_symbol_xyz"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1), "missing name is a miss");

    let ambiguous = eg(&repo)
        .env_remove("ENGRAM_NO_JOURNAL")
        .args(["callers", "helper"])
        .output()
        .unwrap();
    assert_eq!(ambiguous.status.code(), Some(2), "two same-name methods");

    let log = fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    let callers: Vec<serde_json::Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|entry| entry["tool"] == "callers")
        .collect();
    let count = |outcome: &str| {
        callers
            .iter()
            .filter(|entry| entry["outcome"] == outcome)
            .count()
    };
    assert_eq!(count("empty_target"), 1, "{log}");
    assert_eq!(count("miss"), 1, "{log}");
    assert_eq!(count("ambiguous"), 1, "{log}");

    let quality = eg(&repo).args(["usage", "--quality"]).output().unwrap();
    assert_eq!(quality.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&quality.stdout);
    assert!(stdout.contains("empty_target=1"), "{stdout}");
    assert!(stdout.contains("miss=1"), "{stdout}");
    assert!(stdout.contains("ambiguous=1"), "{stdout}");
}
