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

#[test]
fn mcp_client_info_auto_repairs_missing_and_skewed_without_env_gate() {
    let repo = fixture("autobuild-mcp-client-info");
    let mut srv = spawn(&repo);
    let init = rpc(
        &mut srv,
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "clientInfo": {"name": "antigravity", "version": "1.0"}}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "engram");
    super::common::notification(&mut srv, "notifications/initialized");

    let call = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "utils.py"}}),
    );
    assert_eq!(
        call["result"]["isError"],
        false,
        "MCP clientInfo must auto-build missing index: {}",
        result_text(&call)
    );

    // Demote index schema version and verify next MCP call auto-rebuilds it.
    let idx = repo.join(".engram/index.db");
    let status = std::process::Command::new("sqlite3")
        .args([idx.to_string_lossy().as_ref(), "PRAGMA user_version = 6;"])
        .output()
        .unwrap();
    assert!(status.status.success());

    let after_skew = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "utils.py"}}),
    );
    assert_eq!(
        after_skew["result"]["isError"],
        false,
        "MCP clientInfo must auto-rebuild skewed index: {}",
        result_text(&after_skew)
    );
}
