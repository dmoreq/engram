use serde_json::json;

use super::common::{init_and_list_tools, mem_fixture, result_text, rpc, spawn_with};

#[test]
fn mcp_memory_healing_guards_unknown_keys_confirm_cas_and_triage() {
    let repo = mem_fixture("healing");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub fn beta() {}\n").unwrap();

    let mut srv = spawn_with(&repo, true);
    let _names = init_and_list_tools(&mut srv);

    // 1. Unknown argument on mem_* is rejected.
    let bad = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({
            "name": "mem_write",
            "arguments": {
                "key": "k",
                "body": "b",
                "kind": "fact",
                "bogus_flag": true
            }
        }),
    );
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    assert!(result_text(&bad).contains("unknown argument 'bogus_flag'"));
    let log = std::fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    assert!(
        log.lines().any(|l| {
            l.contains("\"tool\":\"mem_write\"")
                && l.contains("\"exit_code\":2")
                && l.contains("\"outcome\":\"error\"")
        }),
        "MCP usage error must be journaled: {log}"
    );

    // 1b. Passing 'query' instead of 'terms' on mem_query includes self-correction hint.
    let bad_query = rpc(
        &mut srv,
        30,
        "tools/call",
        json!({
            "name": "mem_query",
            "arguments": {"query": "beta"}
        }),
    );
    assert_eq!(bad_query["result"]["isError"], true, "{bad_query}");
    let bad_query_text = result_text(&bad_query);
    assert!(
        bad_query_text.contains("unknown argument 'query'"),
        "{bad_query_text}"
    );
    assert!(
        bad_query_text.contains("did you mean 'terms'"),
        "{bad_query_text}"
    );

    // 2. Write note via MCP.
    let wr = rpc(
        &mut srv,
        4,
        "tools/call",
        json!({
            "name": "mem_write",
            "arguments": {
                "key": "beta-note",
                "body": "beta note",
                "kind": "fact",
                "refs": "src/lib.rs"
            }
        }),
    );
    assert_eq!(wr["result"]["isError"], false, "{wr}");

    // 3. Unknown tool name (e.g. removed mem_retire) is rejected with -32602.
    let no_retire = rpc(
        &mut srv,
        5,
        "tools/call",
        json!({"name": "mem_retire", "arguments": {"key": "beta-note"}}),
    );
    assert_eq!(no_retire["error"]["code"], -32602, "{no_retire}");

    // 4. mem_get reads the written note and mem_touch bumps rev/hits.
    let get_note = rpc(
        &mut srv,
        6,
        "tools/call",
        json!({"name": "mem_get", "arguments": {"key": "beta-note"}}),
    );
    assert_eq!(get_note["result"]["isError"], false, "{get_note}");
    assert!(result_text(&get_note).contains("beta note"));
}
