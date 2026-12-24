use super::*;
use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

#[test]
fn allows_double_colon_qualname_and_blocks_tmp_engram_abs() {
    let root = temp_root("hygiene-core");
    assert_eq!(
        validate_and_normalize_refs(
            Some("crate::memory::hygiene"),
            Some(&root),
            None,
            false,
            false
        )
        .unwrap()
        .as_deref(),
        Some("crate::memory::hygiene")
    );
    for bad in [
        ".tmp/scratch.txt",
        ".engram/index.db",
        "/etc/passwd",
        "../escape",
    ] {
        let err =
            validate_and_normalize_refs(Some(bad), Some(&root), None, false, false).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{bad}");
    }
    assert!(
        validate_and_normalize_refs(Some(".tmp/scratch.txt"), Some(&root), None, false, true)
            .is_ok()
    );
    remove_tree(&root);
}

#[cfg(unix)]
#[test]
fn blocks_relative_symlink_escape() {
    let root = temp_root("hygiene-sym-esc");
    let outside = temp_root("hygiene-outside");
    make_dir_all(root.join("src")).unwrap();
    write_file(outside.join("secret.txt"), b"x").unwrap();
    crate::db::test_support::make_symlink(&outside, root.join("src/escape")).unwrap();
    let err = validate_and_normalize_refs(
        Some("src/escape/secret.txt"),
        Some(&root),
        None,
        false,
        false,
    )
    .unwrap_err();
    assert_eq!(err.exit_code(), 2);
    remove_tree(&root);
    remove_tree(&outside);
}

#[test]
fn splits_comma_separated_refs_and_checks_each_one() {
    let root = std::env::current_dir().unwrap();
    let check = |raw: &str| validate_and_normalize_refs(Some(raw), Some(&root), None, false, false);
    assert_eq!(
        check("src/main.rs,src/cli.rs:12, src/db.rs,,")
            .unwrap()
            .as_deref(),
        Some("src/main.rs src/cli.rs:12 src/db.rs")
    );
    assert_eq!(check(" , ").unwrap().as_deref(), Some(""));

    let err = check("src/main.rs,.tmp/run.log").unwrap_err().to_string();
    assert!(err.contains("ref '.tmp/run.log'"), "{err}");
    assert!(check("src/main.rs,../outside.rs").is_err());
}
