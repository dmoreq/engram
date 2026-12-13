//! MCP parity and validation for `impact` with `symbol` / `split_tests`.

use std::fs;

use serde_json::json;

use super::common::{eg_cmd, fixture, init_and_list_tools, result_text, rpc, spawn, strip_footer};

fn scope_repo(name: &str) -> super::common::TempRepo {
    let repo = fixture(name);
    fs::write(
        repo.join("target.py"),
        "def a():\n    pass\n\ndef b():\n    pass\n",
    )
    .unwrap();
    fs::write(
        repo.join("user.py"),
        "from target import a, b\n\ndef use_a():\n    a()\n\ndef use_b():\n    b()\n",
    )
    .unwrap();
    fs::write(
        repo.join("test_target.py"),
        "from target import a\n\ndef test_a():\n    a()\n",
    )
    .unwrap();
    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));
    repo
}

#[test]
fn impact_symbol_and_split_tests_mcp_parity() {
    let repo = scope_repo("mcp-impact-symbol");
    let cli_symbol = eg_cmd(&repo)
        .args(["impact", "target.py", "--symbol", "a", "--edges", "calls"])
        .output()
        .unwrap();
    assert_eq!(cli_symbol.status.code(), Some(0));
    let cli_symbol_out = String::from_utf8_lossy(&cli_symbol.stdout).into_owned();
    let cli_split = eg_cmd(&repo)
        .args(["impact", "target.py", "--split-tests", "--edges", "calls"])
        .output()
        .unwrap();
    assert_eq!(cli_split.status.code(), Some(0));
    let cli_split_out = String::from_utf8_lossy(&cli_split.stdout).into_owned();

    let mut srv = spawn(&repo);
    let _ = init_and_list_tools(&mut srv);

    let mcp_symbol = rpc(
        &mut srv,
        10,
        "tools/call",
        json!({"name": "impact", "arguments": {"file": "target.py", "symbol": "a", "edges": "calls"}}),
    );
    assert_eq!(mcp_symbol["result"]["isError"], false, "{mcp_symbol}");
    assert_eq!(strip_footer(&result_text(&mcp_symbol)), cli_symbol_out);

    let mcp_split = rpc(
        &mut srv,
        11,
        "tools/call",
        json!({"name": "impact", "arguments": {"file": "target.py", "split_tests": true, "edges": "calls"}}),
    );
    assert_eq!(mcp_split["result"]["isError"], false, "{mcp_split}");
    assert_eq!(strip_footer(&result_text(&mcp_split)), cli_split_out);

    // Validation: symbol conflicts with diff and requires file.
    let symbol_diff = rpc(
        &mut srv,
        12,
        "tools/call",
        json!({"name": "impact", "arguments": {"symbol": "a", "diff": true}}),
    );
    assert_eq!(symbol_diff["result"]["isError"], true, "{symbol_diff}");
    let symbol_no_file = rpc(
        &mut srv,
        13,
        "tools/call",
        json!({"name": "impact", "arguments": {"symbol": "a"}}),
    );
    assert_eq!(
        symbol_no_file["result"]["isError"], true,
        "{symbol_no_file}"
    );

    let _ = fs::remove_dir_all(&repo);
}
