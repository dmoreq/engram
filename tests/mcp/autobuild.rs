//! MCP conformance for the opt-in lazy index build (`EG_AUTO_BUILD`): the gate
//! set on the spawned server turns the missing-index error into one build and a
//! retried tool call; without the gate the original error text stands.

use std::path::Path;

use serde_json::json;

use super::common::{fixture, init_and_list_tools, result_text, rpc, spawn, spawn_with_env};

#[test]
fn gate_builds_on_first_mcp_call_and_off_keeps_the_error() {
    // Gate on: a fresh repo answers a graph tool on the first call and the
    // build lands on disk.
    let repo = fixture("autobuild-gate");
    let mut srv = spawn_with_env(&repo, true, &[("EG_AUTO_BUILD", Path::new("1"))]);
    init_and_list_tools(&mut srv);
    let call = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "utils.py"}}),
    );
    assert_eq!(
        call["result"]["isError"],
        false,
        "gate on call: {}",
        result_text(&call)
    );
    assert!(
        repo.join(".engram/index.db").exists(),
        "the MCP lazy build must publish .engram/index.db"
    );

    // Gate off in a different fresh repo: the original missing-index error text.
    let bare = fixture("autobuild-nogate");
    let mut bare_srv = spawn(&bare);
    init_and_list_tools(&mut bare_srv);
    let missing = rpc(
        &mut bare_srv,
        3,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "utils.py"}}),
    );
    assert_eq!(missing["result"]["isError"], true, "{missing}");
    assert!(
        result_text(&missing).contains("no .engram/index.db under"),
        "text: {}",
        result_text(&missing)
    );
    assert!(
        !bare.join(".engram/index.db").exists(),
        "without the gate no index may be created"
    );
}

#[test]
fn gate_refreshes_a_stale_index_on_a_later_call() {
    let repo = fixture("autobuild-refresh");
    let mut srv = spawn_with_env(&repo, true, &[("EG_AUTO_BUILD", Path::new("1"))]);
    init_and_list_tools(&mut srv);
    let first = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "utils.py"}}),
    );
    assert_eq!(first["result"]["isError"], false, "{}", result_text(&first));

    // Edit after the build, then query again: the server must refresh itself.
    let mut text = std::fs::read_to_string(repo.join("utils.py")).unwrap();
    text.push_str("\ndef freshly_added():\n    return 3\n");
    std::fs::write(repo.join("utils.py"), text).unwrap();
    let second = rpc(
        &mut srv,
        4,
        "tools/call",
        json!({"name": "context", "arguments": {"names": ["freshly_added"]}}),
    );
    let body = result_text(&second);
    assert_eq!(second["result"]["isError"], false, "{body}");
    assert!(body.contains("freshly_added"), "{body}");
    assert!(!body.contains("changed since build"), "{body}");
}
