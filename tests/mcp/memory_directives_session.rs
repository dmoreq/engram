//! Adversarial MCP session tests: directive push gating, multi-root isolation,
//! tool-name domain inference, `--compact` surface, and CLI/MCP parity.

use std::fs;

use serde_json::json;

use super::common::{
    cli_mem, init_and_list_tools, mem_fixture, result_text, rpc, spawn_compact, spawn_with,
    spawn_with_global,
};

#[test]
fn tc_c04_c06_filtered_mem_query_error_and_multi_root_do_not_drop_directives() {
    let repo_a = mem_fixture("mcp-adv-a");
    let repo_b = mem_fixture("mcp-adv-b");
    let global_dir = mem_fixture("mcp-adv-g");

    fs::create_dir_all(repo_a.join("src")).unwrap();
    fs::write(repo_a.join("src/lib.rs"), "pub fn alpha() {}\n").unwrap();
    fs::create_dir_all(repo_b.join("src")).unwrap();
    fs::write(repo_b.join("src/lib.rs"), "pub fn beta() {}\n").unwrap();

    // Global `always` directive so `build` receives it after error + filtered `mem_query`.
    let mut srv = spawn_with_global(&repo_a, &global_dir);
    init_and_list_tools(&mut srv);

    let g_write = rpc(
        &mut srv,
        10,
        "tools/call",
        json!({"name": "mem_write", "arguments": {
            "key": "code-style", "kind": "directive", "tags": "always",
            "body": "DO: keep functions small\nAVOID: 200-line blocks", "global": true
        }}),
    );
    assert_eq!(g_write["result"]["isError"], false);

    // Local `fact` note so filtered mem_query(kind="fact") succeeds without pinning directives.
    let f_write = rpc(
        &mut srv,
        11,
        "tools/call",
        json!({"name": "mem_write", "arguments": {
            "key": "a-fact", "kind": "fact", "body": "alpha helper lives in lib.rs"
        }}),
    );
    assert_eq!(f_write["result"]["isError"], false);

    // TC-C05: Failed call (`isError: true`) does NOT consume directives_sent.
    let err_call = rpc(
        &mut srv,
        12,
        "tools/call",
        json!({"name": "mem_get", "arguments": {"key": "does-not-exist"}}),
    );
    assert_eq!(err_call["result"]["isError"], true);
    assert!(!result_text(&err_call).contains("code-style"));

    // TC-C04: Filtered `mem_query` with `kind: "fact"` suppresses Channel 1 pinning,
    // so it must NOT mark repo_a's directives as sent.
    let filtered_q = rpc(
        &mut srv,
        13,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"terms": "alpha", "kind": "fact"}}),
    );
    assert_eq!(filtered_q["result"]["isError"], false);
    assert!(
        !result_text(&filtered_q).contains("code-style"),
        "{}",
        result_text(&filtered_q)
    );

    // Next successful call on repo_a still receives `code-style`.
    let b_a = rpc(
        &mut srv,
        14,
        "tools/call",
        json!({"name": "build", "arguments": {}}),
    );
    assert_eq!(b_a["result"]["isError"], false, "{}", result_text(&b_a));
    assert!(
        result_text(&b_a).contains("key=code-style [directive]"),
        "{}",
        result_text(&b_a)
    );
    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
    let _ = fs::remove_dir_all(&global_dir);
}

#[test]
fn tc_b04_c06_c07_mcp_tool_domain_and_multi_root_isolation() {
    let repo_a = mem_fixture("mcp-mr-a");
    let repo_b = mem_fixture("mcp-mr-b");
    let global_dir = mem_fixture("mcp-mr-g");

    fs::create_dir_all(repo_a.join("src")).unwrap();
    fs::write(repo_a.join("src/lib.rs"), "pub fn alpha() {}\n").unwrap();
    fs::create_dir_all(repo_b.join("src")).unwrap();
    fs::write(repo_b.join("src/lib.rs"), "pub fn beta() {}\n").unwrap();

    // Build both indexes via CLI before starting MCP so `search` is the first MCP read call.
    assert_eq!(
        super::common::eg_cmd(&repo_a)
            .arg("build")
            .status()
            .unwrap()
            .code(),
        Some(0)
    );
    assert_eq!(
        super::common::eg_cmd(&repo_b)
            .arg("build")
            .status()
            .unwrap()
            .code(),
        Some(0)
    );

    let mut srv = spawn_with_global(&repo_a, &global_dir);
    init_and_list_tools(&mut srv);

    // Seed global `code` directive + global `always` directive + repo_b local shadow.
    assert_eq!(
        rpc(
            &mut srv,
            10,
            "tools/call",
            json!({"name": "mem_write", "arguments": {
                "key": "code-rule", "kind": "directive", "tags": "code",
                "body": "DO: reuse helpers\nAVOID: duplicate logic", "global": true
            }})
        )["result"]["isError"],
        false
    );
    assert_eq!(
        rpc(
            &mut srv,
            11,
            "tools/call",
            json!({"name": "mem_write", "arguments": {
                "key": "repo-rule", "kind": "directive", "tags": "always",
                "body": "DO: global default\nAVOID: global bad", "global": true
            }})
        )["result"]["isError"],
        false
    );
    assert_eq!(
        rpc(
            &mut srv,
            12,
            "tools/call",
            json!({"name": "mem_write", "arguments": {
                "root": repo_b.to_str().unwrap(),
                "key": "repo-rule", "kind": "directive", "tags": "always",
                "body": "DO: repo_b shadow\nAVOID: repo_b bad"
            }})
        )["result"]["isError"],
        false
    );

    // Filtered `mem_query(kind="fact")` (no results -> isError: true) does not consume repo_a.
    let _ = rpc(
        &mut srv,
        13,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"terms": "x", "kind": "fact"}}),
    );

    // First read on repo_a via `search`: `tool_name="search"` maps to `code`, so both `code-rule` and `repo-rule` appear!
    let s_a = rpc(
        &mut srv,
        14,
        "tools/call",
        json!({"name": "search", "arguments": {"terms": "alpha"}}),
    );
    assert_eq!(s_a["result"]["isError"], false, "{}", result_text(&s_a));
    let txt_a = result_text(&s_a);
    assert!(txt_a.contains("key=code-rule [directive]"), "{txt_a}");
    assert!(txt_a.contains("global default"), "{txt_a}");

    // Second call on repo_a does NOT repeat directives.
    let sym_a = rpc(
        &mut srv,
        15,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "src/lib.rs"}}),
    );
    assert!(!result_text(&sym_a).contains("key=code-rule [directive]"));

    // First call on repo_b in the SAME MCP session receives repo_b's shadowed directives!
    let s_b = rpc(
        &mut srv,
        16,
        "tools/call",
        json!({"name": "search", "arguments": {"root": repo_b.to_str().unwrap(), "terms": "beta"}}),
    );
    assert_eq!(s_b["result"]["isError"], false, "{}", result_text(&s_b));
    let txt_b = result_text(&s_b);
    assert!(txt_b.contains("repo_b shadow"), "{txt_b}");
    assert!(!txt_b.contains("global default"), "{txt_b}");

    let _ = fs::remove_dir_all(&repo_a);
    let _ = fs::remove_dir_all(&repo_b);
    let _ = fs::remove_dir_all(&global_dir);
}

#[test]
fn tc_f03_f04_compact_surface_and_cli_mcp_byte_parity() {
    let repo = mem_fixture("mcp-compact-parity");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn f() {}\n").unwrap();

    // Seed an existing note so mem_write emits a `hint:` line on both surfaces.
    let (c, o1, e1) = cli_mem(
        &repo,
        &[
            "write",
            "n1",
            "--kind",
            "fact",
            "--refs",
            "src/lib.rs",
            "--body",
            "first note on lib.rs",
        ],
    );
    assert_eq!(c, 0, "{o1}{e1}");

    let mut compact_srv = spawn_compact(&repo);
    let names = init_and_list_tools(&mut compact_srv);
    assert!(names.contains(&"mem_get".to_string()), "{names:?}");
    assert!(names.contains(&"mem_write".to_string()), "{names:?}");
    assert!(names.contains(&"mem_query".to_string()), "{names:?}");
    assert!(!names.contains(&"mem_touch".to_string()), "{names:?}");

    // Calling hidden `mem_touch` in --compact returns JSON-RPC -32602.
    let touch_res = rpc(
        &mut compact_srv,
        20,
        "tools/call",
        json!({"name": "mem_touch", "arguments": {"key": "n1"}}),
    );
    assert_eq!(touch_res["error"]["code"], -32602, "{touch_res}");

    // Full MCP server for byte-parity check.
    let mut srv = spawn_with(&repo, true);
    init_and_list_tools(&mut srv);

    let (c, cli_w, e) = cli_mem(
        &repo,
        &[
            "write",
            "n2",
            "--kind",
            "gotcha",
            "--refs",
            "src/lib.rs",
            "--body",
            "second note with hint",
        ],
    );
    assert_eq!(c, 0, "{e}");
    let mcp_w = rpc(
        &mut srv,
        30,
        "tools/call",
        json!({"name": "mem_write", "arguments": {
            "key": "n2-mcp", "kind": "gotcha", "refs": "src/lib.rs", "body": "second note with hint"
        }}),
    );
    assert!(
        result_text(&mcp_w).contains("hint: 2 other note(s) anchor 'src/lib.rs'"),
        "{}",
        result_text(&mcp_w)
    );
    assert!(
        cli_w.contains("hint: 1 other note(s) anchor 'src/lib.rs'"),
        "{cli_w}"
    );

    // mem_get byte parity.
    let (c, cli_get, e) = cli_mem(&repo, &["get", "n1"]);
    assert_eq!(c, 0, "{e}");
    let mcp_get = rpc(
        &mut srv,
        31,
        "tools/call",
        json!({"name": "mem_get", "arguments": {"key": "n1"}}),
    );
    assert_eq!(result_text(&mcp_get), cli_get, "mem_get byte parity");

    // mem_query adaptive + compact byte parity.
    let (c, cli_q, e) = cli_mem(&repo, &["query", "--all", "--max-bytes", "300"]);
    assert_eq!(c, 0, "{e}");
    let mcp_q = rpc(
        &mut srv,
        32,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"all": true, "max_bytes": 300}}),
    );
    assert_eq!(result_text(&mcp_q), cli_q, "mem_query adaptive byte parity");

    let _ = fs::remove_dir_all(&repo);
}
