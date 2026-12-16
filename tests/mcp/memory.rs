//! Project memory over MCP (companion design, Phase 1): OQ1 puts mem_write +
//! mem_query in the default `eg mcp` tool set (ToolSpec::core); the other seven
//! stay behind --all-tools. Every call dispatches through service::execute, so
//! the result text is the CLI's stdout byte for byte.

use std::fs;

use serde_json::json;

use super::common::{
    cli_mem, init_and_list_tools, mem_fixture, notification, result_text, rpc, spawn_with,
    spawn_with_global,
};

#[test]
fn mem_core_tools_default_surface_and_byte_parity() {
    let repo = mem_fixture("core");
    // CLI reference output first (the server would journal its own calls).
    let (code, cli_write, cli_stderr) = cli_mem(
        &repo,
        &[
            "write",
            "parity-note",
            "--body",
            "the resolver keeps confidence tiers over resolved edges",
            "--kind",
            "decision",
            "--tags",
            "resolver confidence",
            "--refs",
            "src/query/callgraph.rs",
        ],
    );
    assert_eq!(code, 0, "{cli_write}{cli_stderr}");

    // spawn() defaults to --all-tools; the default surface needs spawn_with(false).
    let mut srv = spawn_with(&repo, false);
    let init = rpc(
        &mut srv,
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18"}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "engram");
    notification(&mut srv, "notifications/initialized");
    let list = rpc(&mut srv, 2, "tools/list", json!({}));
    let names: Vec<String> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for tool in ["mem_write", "mem_query", "mem_touch", "mem_get"] {
        assert!(
            names.contains(&tool.to_string()),
            "{tool} should be core: {names:?}"
        );
    }
    for tool in ["mem_delete", "mem_gc", "mem_export"] {
        assert!(
            !names.contains(&tool.to_string()),
            "{tool} stays behind --all-tools: {names:?}"
        );
    }

    // A second note via MCP (duplicate content under a new key shape).
    let call = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({
            "name": "mem_write",
            "arguments": {
                "key": "parity-note-2",
                "body": "memory notes are candidates, never proof",
                "kind": "fact"
            }
        }),
    );
    assert_eq!(call["result"]["isError"], false, "{}", result_text(&call));

    // mem_query over MCP is byte-identical to the CLI stdout.
    let (code, cli_query, _stderr) = cli_mem(&repo, &["query", "confidence", "tiers"]);
    assert_eq!(code, 0);
    let query_call = rpc(
        &mut srv,
        4,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"terms": "confidence tiers"}}),
    );
    assert_eq!(query_call["result"]["isError"], false);
    assert_eq!(result_text(&query_call), cli_query, "mem_query byte parity");

    // Bare mem_query with {} defaults to listing current notes (parity with query --all)
    let bare_query_call = rpc(
        &mut srv,
        5,
        "tools/call",
        json!({"name": "mem_query", "arguments": {}}),
    );
    assert_eq!(bare_query_call["result"]["isError"], false);
    assert!(result_text(&bare_query_call).contains("parity-note"));

    // Journal: MCP surface tag lands on mem tool rows.
    drop(srv);
    let log = fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    assert!(
        log.lines()
            .any(|l| l.contains("\"tool\":\"mem_write\"") && l.contains("\"surface\":\"mcp\"")),
        "{log}"
    );
}

#[test]
fn mem_all_tools_exposes_full_family_with_parity() {
    let repo = mem_fixture("all");
    let (code, _stdout, stderr) = cli_mem(
        &repo,
        &[
            "write",
            "export-me",
            "--body",
            "export parity body",
            "--kind",
            "fact",
        ],
    );
    assert_eq!(code, 0, "{stderr}");

    let mut srv = spawn_with(&repo, true);
    notification(&mut srv, "notifications/initialized");
    let list = rpc(&mut srv, 1, "tools/list", json!({}));
    let names: Vec<String> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for tool in ["mem_write", "mem_query", "mem_touch", "mem_get"] {
        assert!(
            names.contains(&tool.to_string()),
            "{tool} missing: {names:?}"
        );
    }

    // mem_get parity.
    let (code, cli_get, _stderr) = cli_mem(&repo, &["get", "export-me"]);
    assert_eq!(code, 0);
    let get = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "mem_get", "arguments": {"key": "export-me"}}),
    );
    assert_eq!(result_text(&get), cli_get, "mem_get byte parity");

    let (code, cli_all, _stderr) = cli_mem(&repo, &["query", "--all"]);
    assert_eq!(code, 0);
    assert!(cli_all.contains("export-me"), "{cli_all}");
    let all = rpc(
        &mut srv,
        8,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"all": true}}),
    );
    assert_eq!(result_text(&all), cli_all, "mem_query --all byte parity");

    // Error path: unknown key reaches the caller with the CLI's stderr text.
    let (code, _stdout, cli_err) = cli_mem(&repo, &["get", "missing"]);
    assert_eq!(code, 1);
    let missing = rpc(
        &mut srv,
        5,
        "tools/call",
        json!({"name": "mem_get", "arguments": {"key": "missing"}}),
    );
    assert_eq!(missing["result"]["isError"], true);
    assert!(
        result_text(&missing).contains("unknown memory key 'missing'"),
        "{}",
        result_text(&missing)
    );
    assert!(
        result_text(&missing).contains(cli_err.trim()),
        "{}",
        result_text(&missing)
    );
}

#[test]
fn global_memory_mcp_protocol_parity() {
    let repo = mem_fixture("mcp-global-memory");
    let global_dir = mem_fixture("mcp-global-eg");
    let mut srv = spawn_with_global(&repo, &global_dir);
    init_and_list_tools(&mut srv);

    // 1. mem_write with global: true
    let write_res = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({
            "name": "mem_write",
            "arguments": {
                "key": "user_pref",
                "body": "Language: Vietnamese. Style: Concise.",
                "kind": "decision",
                "global": true
            }
        }),
    );
    assert_eq!(write_res["result"]["isError"], false, "{write_res}");
    let text = result_text(&write_res);
    assert!(text.contains("ok: 'user_pref' rev 1 written"), "{text}");

    // Global file exists, local file does not
    assert!(global_dir.join("memory.db").exists());
    assert!(!repo.join(".engram/memory.db").exists());

    // 2. mem_query without global flag (layered query) returns the global note tagged [global]
    let query_res = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({
            "name": "mem_query",
            "arguments": {
                "terms": "Vietnamese"
            }
        }),
    );
    assert_eq!(query_res["result"]["isError"], false, "{query_res}");
    let text = result_text(&query_res);
    assert!(text.contains("user_pref r1 decision "));
    assert!(text.contains(" [global]"), "{text}");
    assert!(text.contains("Language: Vietnamese"), "{text}");

    // 3. mem_get with global: true
    let get_res = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({
            "name": "mem_get",
            "arguments": {
                "key": "user_pref",
                "global": true
            }
        }),
    );
    assert_eq!(get_res["result"]["isError"], false, "{get_res}");
    let text = result_text(&get_res);
    assert!(text.contains("user_pref r1 decision "));
    assert!(text.contains(" [global]"), "{text}");
    assert!(text.contains("revs: 1"), "{text}");

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&global_dir);
}

#[test]
fn linked_worktree_shares_main_repo_memory_db_read_and_write() {
    let repo = mem_fixture("wt-main");
    let wt = std::env::temp_dir().join(format!(
        "engram-wt-child-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&wt);

    // Commit one file so `git worktree add` can check out a linked branch.
    fs::write(repo.join("README.md"), "init\n").unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.email", "test@example.com"],
        vec!["config", "user.name", "Test"],
        vec!["add", "README.md"],
        vec!["commit", "-m", "init"],
        vec!["worktree", "add", "-b", "wt-branch", wt.to_str().unwrap()],
    ] {
        let mut cmd = std::process::Command::new("git");
        for key in std::env::vars().map(|(k, _)| k).collect::<Vec<_>>() {
            if key.starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
        let ok = cmd
            .current_dir(&repo)
            .args(&args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?} failed");
    }

    // 1. Write note in main repo -> readable from linked worktree.
    let (code, out, err) = cli_mem(
        &repo,
        &[
            "write",
            "main-decision",
            "--body",
            "shared across linked worktrees",
            "--kind",
            "decision",
        ],
    );
    assert_eq!(code, 0, "{out}{err}");

    let (code, out, err) = cli_mem(&wt, &["query", "shared across"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("main-decision"), "worktree query: {out}");

    // 2. Write note from linked worktree -> lands in main repo and is visible there.
    let (code, out, err) = cli_mem(
        &wt,
        &[
            "write",
            "wt-gotcha",
            "--body",
            "worktree learning persists",
            "--kind",
            "gotcha",
        ],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        !wt.join(".engram/memory.db").exists(),
        "linked worktree must write to main .engram/memory.db, not its own"
    );

    let (code, out, err) = cli_mem(&repo, &["query", "worktree learning"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("wt-gotcha"), "main query: {out}");

    let mut rm_cmd = std::process::Command::new("git");
    for key in std::env::vars().map(|(k, _)| k).collect::<Vec<_>>() {
        if key.starts_with("GIT_") {
            rm_cmd.env_remove(key);
        }
    }
    let _ = rm_cmd
        .current_dir(&repo)
        .args(["worktree", "remove", "--force", wt.to_str().unwrap()])
        .status();
    let _ = fs::remove_dir_all(&wt);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn mcp_v6_directive_first_call_and_write_hints_parity() {
    let repo = mem_fixture("mcp-v6-directives");
    let global_dir = mem_fixture("mcp-v6-directives-global");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn alpha() {}\n").unwrap();
    let mut srv = spawn_with_global(&repo, &global_dir);
    init_and_list_tools(&mut srv);

    // Seed global + local shadow directive (`always`).
    let g_dir = rpc(
        &mut srv,
        10,
        "tools/call",
        json!({"name": "mem_write", "arguments": {
            "key": "style-always", "kind": "directive", "tags": "always",
            "body": "DO: global rule\nAVOID: global bad", "global": true
        }}),
    );
    assert_eq!(g_dir["result"]["isError"], false, "{g_dir}");

    // mem_write does NOT emit session directives and does NOT consume directives_sent.
    let g_txt = result_text(&g_dir);
    assert!(!g_txt.contains("key=style-always [directive]"), "{g_txt}");

    // Local shadow + missing AVOID: hint + tag overlap hint.
    let l_dir = rpc(
        &mut srv,
        11,
        "tools/call",
        json!({"name": "mem_write", "arguments": {
            "key": "style-always", "kind": "directive", "tags": "always",
            "refs": "src/lib.rs", "body": "DO: local rule"
        }}),
    );
    assert_eq!(l_dir["result"]["isError"], false, "{l_dir}");
    let l_txt = result_text(&l_dir);
    assert!(
        l_txt.contains("hint: directive has no 'AVOID:' line"),
        "{l_txt}"
    );

    // Second directive sharing `always` tag + `src/lib.rs` ref emits both overlap hints.
    let l_dir2 = rpc(
        &mut srv,
        12,
        "tools/call",
        json!({"name": "mem_write", "arguments": {
            "key": "style-second", "kind": "directive", "tags": "always",
            "refs": "src/lib.rs", "body": "DO: second\nAVOID: bloat"
        }}),
    );
    let l2_txt = result_text(&l_dir2);
    assert!(
        l2_txt.contains("hint: existing directive(s) share tag 'always' (style-always)"),
        "{l2_txt}"
    );
    assert!(
        l2_txt.contains("hint: 1 other note(s) anchor 'src/lib.rs' (style-always)"),
        "{l2_txt}"
    );

    // Build index, then first `symbols` call receives session directive once (local shadows global).
    let b = rpc(
        &mut srv,
        13,
        "tools/call",
        json!({"name": "build", "arguments": {}}),
    );
    assert_eq!(b["result"]["isError"], false, "{b}");
    let b_txt = result_text(&b);
    assert!(b_txt.contains("key=style-always [directive]"), "{b_txt}");
    assert!(b_txt.contains("local rule"), "{b_txt}");
    assert!(!b_txt.contains("global rule"), "{b_txt}");

    // Second call (`symbols`) in same session does NOT re-emit session directives.
    let sym = rpc(
        &mut srv,
        14,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "src/lib.rs"}}),
    );
    assert_eq!(sym["result"]["isError"], false, "{sym}");
    assert!(
        !result_text(&sym).contains("key=style-always [directive]"),
        "{}",
        result_text(&sym)
    );

    // mem_query compact parity.
    let (code, cli_compact, err) = cli_mem(
        &repo,
        &["query", "--all", "--compact", "--max-bytes", "320"],
    );
    assert_eq!(code, 0, "{err}");
    let mcp_compact = rpc(
        &mut srv,
        15,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"all": true, "compact": true, "max_bytes": 320}}),
    );
    assert_eq!(result_text(&mcp_compact), cli_compact, "compact parity");

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&global_dir);
}
