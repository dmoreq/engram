use super::*;
use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

#[test]
fn judge_cache_rejects_symlink_and_caps_oversized_reads() {
    let root = temp_root("journal-cache-sec");
    let eg_dir = root.join(".engram");
    make_dir_all(&eg_dir).unwrap();
    let outside = root.join("outside.jsonl");
    write_file(&outside, br#"{"key":"k","verdict":"v"}"#).unwrap();
    crate::db::test_support::make_symlink(&outside, eg_dir.join("judge-cache.jsonl")).unwrap();
    assert!(load_judge_cache(&root).is_empty());

    crate::db::test_support::unlink_file(eg_dir.join("judge-cache.jsonl")).unwrap();
    let big = format!(
        "{{\"key\":\"k\",\"verdict\":\"{}\"}}\n",
        "a".repeat(ROTATE_BYTES as usize + 64)
    );
    write_file(eg_dir.join("judge-cache.jsonl"), big.as_bytes()).unwrap();
    assert!(load_judge_cache(&root).is_empty());
    remove_tree(&root);
}
