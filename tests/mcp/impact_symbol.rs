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

    // Validation: symbol conflicts with diff, and empty selectors fail.
    let symbol_diff = rpc(
        &mut srv,
        12,
        "tools/call",
        json!({"name": "impact", "arguments": {"symbol": "a", "diff": true}}),
    );
    assert_eq!(symbol_diff["result"]["isError"], true, "{symbol_diff}");
    let empty_impact = rpc(
        &mut srv,
        13,
        "tools/call",
        json!({"name": "impact", "arguments": {}}),
    );
    assert_eq!(empty_impact["result"]["isError"], true, "{empty_impact}");

    // Symbol-only impact (omitted or empty file) works with CLI/MCP byte parity.
    let cli_sym_only = eg_cmd(&repo)
        .args([
            "impact",
            "--symbol",
            "a",
            "--split-tests",
            "--edges",
            "calls",
        ])
        .output()
        .unwrap();
    assert_eq!(cli_sym_only.status.code(), Some(0));
    let cli_sym_only_out = String::from_utf8_lossy(&cli_sym_only.stdout).into_owned();
    assert!(cli_sym_only_out.contains("symbol resolved: 'a' -> target.a"));

    let mcp_sym_only = rpc(
        &mut srv,
        14,
        "tools/call",
        json!({"name": "impact", "arguments": {"symbol": "a", "split_tests": true, "edges": "calls"}}),
    );
    assert_eq!(mcp_sym_only["result"]["isError"], false, "{mcp_sym_only}");
    assert_eq!(strip_footer(&result_text(&mcp_sym_only)), cli_sym_only_out);

    let cli_sym_empty_b = eg_cmd(&repo)
        .args([
            "impact",
            "--symbol",
            "b",
            "--split-tests",
            "--edges",
            "calls",
        ])
        .output()
        .unwrap();
    assert_eq!(cli_sym_empty_b.status.code(), Some(0));
    let cli_sym_empty_b_out = String::from_utf8_lossy(&cli_sym_empty_b.stdout).into_owned();

    let mcp_sym_empty_file = rpc(
        &mut srv,
        15,
        "tools/call",
        json!({"name": "impact", "arguments": {"file": "", "symbol": "b", "split_tests": true, "edges": "calls"}}),
    );
    assert_eq!(
        mcp_sym_empty_file["result"]["isError"], false,
        "{mcp_sym_empty_file}"
    );
    assert_eq!(
        strip_footer(&result_text(&mcp_sym_empty_file)),
        cli_sym_empty_b_out
    );

    let cli_empty = eg_cmd(&repo).args(["impact"]).output().unwrap();
    assert_eq!(cli_empty.status.code(), Some(2));
    let cli_diff_sym = eg_cmd(&repo)
        .args(["impact", "--diff", "--symbol", "a"])
        .output()
        .unwrap();
    assert_eq!(cli_diff_sym.status.code(), Some(2));

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn symbols_ranked_and_context_hops_mcp_parity() {
    let repo = fixture("ppr-mcp-parity");
    fs::write(
        repo.join("mod.py"),
        "def leaf():\n    return 1\n\ndef mid():\n    return leaf()\n\ndef top():\n    return mid()\n",
    )
    .unwrap();
    assert_eq!(
        eg_cmd(&repo).arg("build").output().unwrap().status.code(),
        Some(0)
    );

    let cli_ranked = eg_cmd(&repo)
        .args(["symbols", ".", "--ranked", "--max-tokens", "200"])
        .output()
        .unwrap();
    assert_eq!(cli_ranked.status.code(), Some(0));

    let cli_ego = eg_cmd(&repo)
        .args(["context", "top", "leaf", "--hops", "2"])
        .output()
        .unwrap();
    assert_eq!(cli_ego.status.code(), Some(0));

    let mut srv = spawn(&repo);
    init_and_list_tools(&mut srv);

    let mcp_ranked = rpc(
        &mut srv,
        20,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": ".", "ranked": true, "max_tokens": 200}}),
    );
    assert_eq!(mcp_ranked["result"]["isError"], false, "{mcp_ranked}");
    assert_eq!(
        strip_footer(&result_text(&mcp_ranked)),
        String::from_utf8_lossy(&cli_ranked.stdout)
    );

    let mcp_ego = rpc(
        &mut srv,
        21,
        "tools/call",
        json!({"name": "context", "arguments": {"names": ["top", "leaf"], "hops": 2}}),
    );
    assert_eq!(mcp_ego["result"]["isError"], false, "{mcp_ego}");
    assert_eq!(
        strip_footer(&result_text(&mcp_ego)),
        String::from_utf8_lossy(&cli_ego.stdout)
    );

    let _ = fs::remove_dir_all(&repo);
}
