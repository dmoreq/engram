//! MCP parity for memory windows, explain, local scope, legacy, and reindex.

use serde_json::json;

use super::common::{cli_mem, mem_fixture, notification, result_text, rpc, spawn_with, Server};

fn call(srv: &mut Server, id: u64, name: &str, args: serde_json::Value) -> serde_json::Value {
    rpc(
        srv,
        id,
        "tools/call",
        json!({"name": name, "arguments": args}),
    )
}

#[test]
fn unicode_query_and_explain_parity() {
    let repo = mem_fixture("window-unicode");
    let (code, _, err) = cli_mem(
        &repo,
        &[
            "write",
            "viet",
            "--body",
            "Bộ nhớ dự án lưu quyết định kiến trúc",
            "--kind",
            "fact",
        ],
    );
    assert_eq!(code, 0, "{err}");

    let mut srv = spawn_with(&repo, false);
    notification(&mut srv, "notifications/initialized");

    let (code, cli, _) = cli_mem(&repo, &["query", "bo nho"]);
    assert_eq!(code, 0);
    let mcp = call(&mut srv, 1, "mem_query", json!({"terms": "bo nho"}));
    assert_eq!(mcp["result"]["isError"], false);
    assert_eq!(result_text(&mcp), cli, "unicode query parity");

    let (code, cli, _) = cli_mem(&repo, &["query", "bo nho", "--explain"]);
    assert_eq!(code, 0);
    let mcp = call(
        &mut srv,
        2,
        "mem_query",
        json!({"terms": "bo nho", "explain": true}),
    );
    assert_eq!(mcp["result"]["isError"], false);
    assert_eq!(result_text(&mcp), cli, "explain parity");
}

#[test]
fn window_bounds_parity_and_empty_window() {
    let repo = mem_fixture("window-bounds");
    let (code, _, err) = cli_mem(
        &repo,
        &["write", "note", "--body", "window body", "--kind", "fact"],
    );
    assert_eq!(code, 0, "{err}");

    let mut srv = spawn_with(&repo, false);
    notification(&mut srv, "notifications/initialized");

    let (code, cli, _) = cli_mem(&repo, &["query", "window", "--since", "@0"]);
    assert_eq!(code, 0);
    let mcp = call(
        &mut srv,
        1,
        "mem_query",
        json!({"terms": "window", "since": "@0"}),
    );
    assert_eq!(result_text(&mcp), cli);

    let (code, _, _) = cli_mem(&repo, &["query", "window", "--until", "@0"]);
    assert_eq!(code, 1);
    let mcp = call(
        &mut srv,
        2,
        "mem_query",
        json!({"terms": "window", "until": "@0"}),
    );
    assert_eq!(mcp["result"]["isError"], true, "{mcp}");
}

#[test]
fn typed_rejections_for_new_params() {
    let repo = mem_fixture("window-typed");
    let (code, _, err) = cli_mem(
        &repo,
        &["write", "note", "--body", "typed body", "--kind", "fact"],
    );
    assert_eq!(code, 0, "{err}");

    let mut srv = spawn_with(&repo, false);
    notification(&mut srv, "notifications/initialized");

    let numeric = call(
        &mut srv,
        1,
        "mem_query",
        json!({"terms": "typed", "since": 1794441600}),
    );
    assert_eq!(numeric["result"]["isError"], true);
    assert!(
        result_text(&numeric).contains("must be a string"),
        "{numeric}"
    );

    let bad_bool = call(
        &mut srv,
        2,
        "mem_query",
        json!({"terms": "typed", "local": "true"}),
    );
    assert_eq!(bad_bool["result"]["isError"], true);
    assert!(
        result_text(&bad_bool).contains("must be a boolean"),
        "{bad_bool}"
    );

    let conflict = call(
        &mut srv,
        3,
        "mem_query",
        json!({"terms": "typed", "local": true, "global": true}),
    );
    assert_eq!(conflict["result"]["isError"], true);
    assert!(
        result_text(&conflict).contains("--local and --global are mutually exclusive"),
        "{conflict}"
    );
}

#[test]
fn export_window_and_reindex_are_exposed() {
    let repo = mem_fixture("window-export");
    let (code, _, err) = cli_mem(
        &repo,
        &["write", "note", "--body", "export body", "--kind", "fact"],
    );
    assert_eq!(code, 0, "{err}");

    let mut srv = spawn_with(&repo, true);
    notification(&mut srv, "notifications/initialized");

    let (code, cli, _) = cli_mem(&repo, &["export", "--since", "@0"]);
    assert_eq!(code, 0);
    let mcp = call(&mut srv, 1, "mem_export", json!({"since": "@0"}));
    assert_eq!(result_text(&mcp), cli, "export window parity");

    let reindex = call(&mut srv, 2, "mem_reindex", json!({}));
    assert_eq!(reindex["result"]["isError"], false, "{reindex}");
    assert!(
        result_text(&reindex).starts_with("reindexed "),
        "{}",
        result_text(&reindex)
    );
}

#[test]
fn local_and_legacy_parity() {
    let repo = mem_fixture("window-local-legacy");
    let (code, _, err) = cli_mem(
        &repo,
        &[
            "write",
            "viet",
            "--body",
            "Bộ nhớ dự án lưu quyết định",
            "--kind",
            "fact",
        ],
    );
    assert_eq!(code, 0, "{err}");

    let mut srv = spawn_with(&repo, false);
    notification(&mut srv, "notifications/initialized");

    let (code, cli, _) = cli_mem(&repo, &["query", "bộ nhớ", "--local"]);
    assert_eq!(code, 0);
    let mcp = call(
        &mut srv,
        1,
        "mem_query",
        json!({"terms": "bộ nhớ", "local": true}),
    );
    assert_eq!(result_text(&mcp), cli, "local parity");

    let (code, cli, _) = cli_mem(&repo, &["query", "bộ nhớ", "--legacy"]);
    assert_eq!(code, 0);
    let mcp = call(
        &mut srv,
        2,
        "mem_query",
        json!({"terms": "bộ nhớ", "legacy": true}),
    );
    assert_eq!(result_text(&mcp), cli, "legacy parity");
}

#[test]
fn mem_query_max_bytes_clamps_and_truncates_with_cli_mcp_parity() {
    let repo = mem_fixture("mcp-mem-max-bytes");
    for i in 1..=5 {
        let (code, _, err) = cli_mem(
            &repo,
            &[
                "write",
                &format!("budget/note-{i}"),
                "--kind",
                "fact",
                "--body",
                &format!("budget test note number {i} with enough padding text to exceed 128 bytes across notes"),
            ],
        );
        assert_eq!(code, 0, "write {i}: {err}");
    }

    let mut srv = spawn_with(&repo, false);
    notification(&mut srv, "notifications/initialized");
    // Value below 128 clamps to 128, truncating cleanly at note boundary.
    let (code, cli_low, err) = cli_mem(&repo, &["query", "--all", "--max-bytes", "32"]);
    assert_eq!(code, 0, "{err}");
    let mcp_low = call(
        &mut srv,
        1,
        "mem_query",
        json!({"all": true, "max_bytes": 32}),
    );
    assert_eq!(result_text(&mcp_low), cli_low, "clamped low parity");
    assert!(
        cli_low.len() <= 128,
        "len {} > 128: {cli_low}",
        cli_low.len()
    );
    assert!(cli_low.contains("[budget capped: "), "{cli_low}");

    // Larger budget (256) keeps at least one note and caps before all 5.
    let (code, cli_mid, err) = cli_mem(&repo, &["query", "--all", "--max-bytes", "256"]);
    assert_eq!(code, 0, "{err}");
    let mcp_mid = call(
        &mut srv,
        2,
        "mem_query",
        json!({"all": true, "max_bytes": 256}),
    );
    assert_eq!(result_text(&mcp_mid), cli_mid, "mid budget parity");
    assert!(
        cli_mid.len() <= 256,
        "len {} > 256: {cli_mid}",
        cli_mid.len()
    );
    assert!(cli_mid.contains("budget/note-"), "{cli_mid}");
    assert!(
        cli_mid.contains("[budget capped: ") && cli_mid.contains(" of 5 notes]"),
        "{cli_mid}"
    );

    // Value above 32768 clamps to 32768 and returns all 5 notes uncapped.
    let (code, cli_high, err) = cli_mem(&repo, &["query", "--all", "--max-bytes", "999999"]);
    assert_eq!(code, 0, "{err}");
    let mcp_high = call(
        &mut srv,
        3,
        "mem_query",
        json!({"all": true, "max_bytes": 999999}),
    );
    assert_eq!(result_text(&mcp_high), cli_high, "clamped high parity");
    assert!(!cli_high.contains("[budget capped:"), "{cli_high}");
}
