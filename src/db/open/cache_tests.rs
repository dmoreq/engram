use super::*;

#[test]
fn mcp_cache_hits_on_same_stamp_and_invalidates_on_build() {
    let root = crate::db::test_support::temp_root("mcp-conn-cache");
    crate::db::test_support::write_file(root.join("a.py"), b"def f():\n    return 1\n").unwrap();
    crate::build::run_build(Some(&root), false, 0.05).unwrap();

    let first = open_cached_for_mcp(&root).unwrap();
    let count1: i64 = first
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count1, 1);
    drop(first);

    // Cache hit: connection is returned from MCP_INDEX_CACHE.
    {
        let cell = MCP_INDEX_CACHE.get().unwrap();
        assert!(cell.lock().unwrap().is_some());
    }
    let second = open_cached_for_mcp(&root).unwrap();
    drop(second);

    // Explicit eviction clears the cache; rebuild also changes stamp.
    evict_mcp_cache(Some(&root));
    assert!(MCP_INDEX_CACHE.get().unwrap().lock().unwrap().is_none());

    crate::db::test_support::write_file(root.join("b.py"), b"def g():\n    return 2\n").unwrap();
    crate::build::run_build(Some(&root), true, 0.05).unwrap();
    let third = open_cached_for_mcp(&root).unwrap();
    let count2: i64 = third
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count2, 2);
    drop(third);
    evict_mcp_cache(None);
    crate::db::test_support::remove_tree(&root);
}

#[test]
fn mcp_mem_cache_hits_and_invalidates_on_evict() {
    let root = crate::db::test_support::temp_root("mcp-mem-cache");
    {
        let mut conn = crate::db::open_memory(
            crate::db::StoreLocation::Local(&root),
            crate::db::StoreMode::Store,
        )
        .unwrap();
        let input = crate::db::MemNoteInput {
            key: "k1",
            kind: "fact",
            tags: "",
            refs: "",
            ref_records: &[],
            session: "",
            body: "cached memory test",
            source: "agent",
            created_at: None,
            updated_at: None,
            initial_rev: None,
        };
        crate::db::memory_write(&mut conn, &input, 1).unwrap();
    }
    let c1 = open_cached_local_memory(&root).unwrap();
    drop(c1);
    assert!(MCP_LOCAL_MEM_CACHE.get().unwrap().lock().unwrap().is_some());

    let c2 = open_cached_local_memory(&root).unwrap();
    drop(c2);
    evict_mcp_mem_cache();
    assert!(MCP_LOCAL_MEM_CACHE.get().unwrap().lock().unwrap().is_none());
    crate::db::test_support::remove_tree(&root);
}

#[cfg(unix)]
#[test]
fn open_cached_local_memory_refuses_symlinked_eg_dir() {
    let root = crate::db::test_support::temp_root("mcp-mem-symlink");
    let target = crate::db::test_support::temp_root("mcp-mem-symlink-target");
    crate::db::test_support::make_symlink(&target, root.join(".engram")).unwrap();
    let err = open_cached_local_memory(&root)
        .err()
        .expect("must refuse symlink");
    assert!(
        err.to_string().contains("symlinked .engram directory"),
        "{err}"
    );
    crate::db::test_support::remove_tree(&root);
    crate::db::test_support::remove_tree(&target);
}
