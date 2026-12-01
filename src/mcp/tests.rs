use super::*;

#[test]
fn reuse_limit_and_compact_tool_specs_are_wired() {
    let reuse = TOOL_SPECS.iter().find(|t| t.name == "reuse").unwrap();
    let limit = reuse.params.iter().find(|p| p.name == "limit").unwrap();
    assert!(matches!(limit.kind, ParamKind::Int { min: 0, .. }));
    assert_eq!(TOOL_SPECS.len(), 13);
    assert_eq!(TOOL_SPECS.iter().filter(|t| t.compact).count(), 10);
    for name in ["symbols", "mem_touch"] {
        assert!(
            TOOL_SPECS.iter().any(|t| t.compact && t.name == name),
            "compact profile missing {name}"
        );
    }
    assert!(!TOOL_SPECS.iter().any(|t| t.name == "path"));
}

#[test]
fn call_tool_forwards_stderr_for_mem_query() {
    let dir = crate::db::test_support::temp_root("mcp-stderr-fwd");
    crate::db::test_support::make_dir_all(dir.join(".engram")).unwrap();
    for (key, body) in [("note-a", "alpha note"), ("note-b", "beta note")] {
        let (t, err, code, _) = call_tool(
            &dir,
            "mem_write",
            &json!({"key": key, "body": body, "kind": "fact"}),
            true,
        );
        assert!(!err && code == 0, "{t}");
    }
    let (queried, err, code, _) = call_tool(
        &dir,
        "mem_query",
        &json!({"all": true, "limit": 1, "local": true}),
        true,
    );
    assert!(
        !err && code == 0 && queried.contains("[eg] capped at 1 results"),
        "{queried}"
    );
    crate::db::test_support::remove_tree(&dir);
}
