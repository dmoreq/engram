//! Tool listing and byte-parity conformance between the MCP server and the CLI.

use std::fs;

use serde_json::json;

use super::common::{
    eg_cmd, fixture, init_and_list_tools, result_text, rpc, spawn, spawn_with, strip_footer,
};

#[test]
fn g10_initialize_tools_list_and_parity() {
    let repo = fixture("parity");
    // Build the index before capturing CLI references.
    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));
    // CLI reference outputs, captured before the server opens the journal.
    let cli_callers = eg_cmd(&repo)
        .args(["callers", "normalize"])
        .output()
        .unwrap();
    assert_eq!(cli_callers.status.code(), Some(0));
    let cli_symbols = eg_cmd(&repo)
        .args(["symbols", "utils.py"])
        .output()
        .unwrap();
    let cli_symbols_outline = eg_cmd(&repo)
        .args(["symbols", "utils.py", "--outline"])
        .output()
        .unwrap();
    let cli_search = eg_cmd(&repo)
        .args(["search", "normalize"])
        .output()
        .unwrap();
    let mut srv = spawn(&repo);
    let names = init_and_list_tools(&mut srv);
    assert_eq!(
        names,
        [
            "build",
            "callers",
            "callees",
            "context",
            "imports",
            "impact",
            "unresolved",
            "symbols",
            "reuse",
            "search",
            "mem_write",
            "mem_query",
            "mem_touch",
            "mem_get",
        ]
        .map(str::to_string)
    );
    assert!(
        !names.iter().any(|name| name == "doctor"),
        "doctor is not exposed (Amendment 8)"
    );

    // Byte parity with the CLI stdout.
    let callers = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({"name": "callers", "arguments": {"name": "normalize"}}),
    );
    assert_eq!(callers["result"]["isError"], false);
    assert_eq!(
        strip_footer(&result_text(&callers)),
        String::from_utf8_lossy(&cli_callers.stdout).into_owned()
    );
    assert!(result_text(&callers).contains("eg:"));

    let symbols = rpc(
        &mut srv,
        4,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "utils.py"}}),
    );
    assert_eq!(
        strip_footer(&result_text(&symbols)),
        String::from_utf8_lossy(&cli_symbols.stdout).into_owned()
    );
    assert!(result_text(&symbols).contains("eg:"));

    let symbols_outline = rpc(
        &mut srv,
        8,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": "utils.py", "outline": true}}),
    );
    assert_eq!(
        strip_footer(&result_text(&symbols_outline)),
        String::from_utf8_lossy(&cli_symbols_outline.stdout).into_owned()
    );
    assert!(result_text(&symbols_outline).contains("eg:"));

    let search = rpc(
        &mut srv,
        9,
        "tools/call",
        json!({"name": "search", "arguments": {"terms": "normalize"}}),
    );
    assert_eq!(
        strip_footer(&result_text(&search)),
        String::from_utf8_lossy(&cli_search.stdout).into_owned()
    );
    assert!(result_text(&search).contains("eg:"));

    // R6e: parity covers every pointer tool that does not depend on
    // wall-clock timings or journal state.
    for (tool, args, cli_args) in [
        (
            "callers",
            json!({"name": "normalize", "depth": 2}),
            vec!["callers", "normalize", "--depth", "2"],
        ),
        (
            "callees",
            json!({"name": "caller"}),
            vec!["callees", "caller"],
        ),
        (
            "context",
            json!({"name": "normalize", "body": true, "max_lines": 1}),
            vec!["context", "normalize", "--body", "--max-lines", "1"],
        ),
        (
            "impact",
            json!({"file": "utils.py"}),
            vec!["impact", "utils.py"],
        ),
        (
            "imports",
            json!({"file": "app.py"}),
            vec!["imports", "app.py"],
        ),
        ("reuse", json!({}), vec!["reuse"]),
    ] {
        let cli = eg_cmd(&repo).args(&cli_args).output().unwrap();
        assert_eq!(cli.status.code(), Some(0), "{tool} CLI failed");
        let via_mcp = rpc(
            &mut srv,
            13,
            "tools/call",
            json!({"name": tool, "arguments": args}),
        );
        let expected = format!(
            "{}{}",
            String::from_utf8_lossy(&cli.stdout),
            String::from_utf8_lossy(&cli.stderr)
        );
        assert_eq!(
            strip_footer(&result_text(&via_mcp)),
            expected,
            "{tool} byte parity"
        );
        assert!(result_text(&via_mcp).contains("eg:"));
    }

    // P8 no-result parity: imports on an unknown file (CLI stderr, MCP text).
    let cli_imports_missing = eg_cmd(&repo).args(["imports", "nope.py"]).output().unwrap();
    assert_eq!(cli_imports_missing.status.code(), Some(1));
    let imports_missing = rpc(
        &mut srv,
        15,
        "tools/call",
        json!({"name": "imports", "arguments": {"file": "nope.py"}}),
    );
    assert_eq!(imports_missing["result"]["isError"], true);
    assert_eq!(
        strip_footer(&result_text(&imports_missing)).trim_end(),
        String::from_utf8_lossy(&cli_imports_missing.stderr).trim_end()
    );
    assert!(result_text(&imports_missing).contains("eg:"));

    // G10 parity extends to context (Amendment 17).
    let cli_context = eg_cmd(&repo)
        .args(["context", "normalize"])
        .output()
        .unwrap();
    assert_eq!(cli_context.status.code(), Some(0));
    let context_call = rpc(
        &mut srv,
        15,
        "tools/call",
        json!({"name": "context", "arguments": {"name": "normalize"}}),
    );
    assert_eq!(
        strip_footer(&result_text(&context_call)),
        String::from_utf8_lossy(&cli_context.stdout).into_owned()
    );
    assert!(result_text(&context_call).contains("eg:"));

    let unknown = rpc(
        &mut srv,
        7,
        "tools/call",
        json!({"name": "doctor", "arguments": {}}),
    );
    assert_eq!(
        unknown["error"]["code"], -32602,
        "unregistered tool rejected"
    );

    let log = fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    let mcp_lines = log
        .lines()
        .filter(|l| l.contains("\"surface\":\"mcp\""))
        .count();
    assert_eq!(mcp_lines, 12, "{log}");

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn g10_ambiguous_carries_candidates_and_iserror() {
    let repo = fixture("ambiguous");
    fs::write(
        repo.join("a.py"),
        "class A:\n    def process(self):\n        return 1\n",
    )
    .unwrap();
    fs::write(
        repo.join("b.py"),
        "class B:\n    def process(self):\n        return 2\n",
    )
    .unwrap();
    eg_cmd(&repo).arg("build").output().unwrap();

    let mut srv = spawn(&repo);
    let resp = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({"name": "callers", "arguments": {"name": "process"}}),
    );
    assert_eq!(
        resp["result"]["isError"], true,
        "ambiguous name is an error result"
    );
    let text = result_text(&resp);
    assert!(text.contains("a.py:2 a.A.process"), "{text}");
    assert!(text.contains("b.py:2 b.B.process"), "{text}");
    assert!(text.contains("ambiguous name 'process'"), "{text}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn reuse_arguments_via_mcp() {
    let repo = fixture("mcp-reuse");
    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));
    let mut srv = spawn(&repo);

    let bad_paths = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": "not_an_array"}}),
    );
    assert_eq!(bad_paths["result"]["isError"], true, "{bad_paths}");
    let bad_limit = rpc(
        &mut srv,
        20,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["utils.py"], "limit": 101}}),
    );
    assert_eq!(bad_limit["result"]["isError"], true, "{bad_limit}");

    let ok = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["utils.py"]}}),
    );
    assert_eq!(ok["result"]["isError"], false, "{ok}");

    let explain = rpc(
        &mut srv,
        4,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["utils.py"], "explain": true}}),
    );
    assert_eq!(explain["result"]["isError"], false, "{explain}");
    assert!(
        result_text(&explain).contains("detector=D"),
        "explain must carry detector details: {}",
        result_text(&explain)
    );
    let _ = fs::remove_dir_all(&repo);
}

/// `usage` must default to the CLI's non-quality summary on both surfaces.
/// Default MCP profile: the 14 core navigation and memory tools.
#[test]
fn default_mcp_exposes_core_navigation_tools() {
    let repo = fixture("core");
    let mut srv = spawn_with(&repo, false);
    let names = init_and_list_tools(&mut srv);
    let expected = [
        "build",
        "callers",
        "callees",
        "context",
        "imports",
        "impact",
        "unresolved",
        "symbols",
        "reuse",
        "search",
        "mem_write",
        "mem_query",
        "mem_touch",
        "mem_get",
    ];
    assert_eq!(names, expected.map(str::to_string));

    for denied_name in ["usage", "mem_delete", "path"] {
        let denied = rpc(
            &mut srv,
            3,
            "tools/call",
            json!({"name": denied_name, "arguments": {"key": "k"}}),
        );
        assert_eq!(denied["error"]["code"], -32602);
        assert!(denied["error"]["message"]
            .as_str()
            .unwrap()
            .contains(&format!("unknown tool '{denied_name}'")));
    }
    let _ = fs::remove_dir_all(&repo);
}

/// Compact MCP profile (`--compact`): the 10 essential agent tools only.
#[test]
fn compact_mcp_exposes_ten_essential_tools() {
    let repo = fixture("compact");
    let mut srv = super::common::spawn_compact(&repo);
    let init = rpc(
        &mut srv,
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18"}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "engram");
    super::common::notification(&mut srv, "notifications/initialized");
    let list = rpc(&mut srv, 2, "tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    let expected = [
        "build",
        "callers",
        "context",
        "impact",
        "symbols",
        "reuse",
        "search",
        "mem_write",
        "mem_query",
        "mem_get",
    ];
    assert_eq!(names, expected.map(str::to_string));

    let mem_query = tools.iter().find(|t| t["name"] == "mem_query").unwrap();
    let props = mem_query["inputSchema"]["properties"].as_object().unwrap();
    for k in ["compact", "max_bytes"] {
        assert!(props.contains_key(k), "missing {k}");
    }
    for k in ["ref", "kind", "local", "stale"] {
        assert!(!props.contains_key(k), "should hide {k}");
    }
    let mem_write = tools.iter().find(|t| t["name"] == "mem_write").unwrap();
    let write_props = mem_write["inputSchema"]["properties"].as_object().unwrap();
    assert!(
        write_props.contains_key("confirm"),
        "confirm must be exposed in --compact"
    );
    let hidden_ok = rpc(
        &mut srv,
        4,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"all": true, "kind": "fact", "local": true, "stale": false}}),
    );
    assert!(
        result_text(&hidden_ok).contains("no-memory")
            && !result_text(&hidden_ok).contains("unknown argument")
    );

    for denied_name in ["callees", "imports", "usage", "mem_touch", "path"] {
        let denied = rpc(
            &mut srv,
            3,
            "tools/call",
            json!({"name": denied_name, "arguments": {}}),
        );
        assert_eq!(denied["error"]["code"], -32602);
    }
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn mem_query_error_prefix_matches_cli() {
    // A dedicated fixture: g10_initialize_tools_list_and_parity shares
    // `fixture("parity")` and parallel runs would race on that directory.
    let repo = fixture("mcp-mem-query-prefix");
    let mut srv = spawn(&repo);

    // An invalid kind must surface the CLI's exact prefix (`mem query`), not
    // the MCP tool name (`mem_query`).
    let resp = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"terms": "anything", "kind": "bogus"}}),
    );
    assert_eq!(resp["result"]["isError"], true, "{resp}");
    let text = result_text(&resp);
    assert!(text.contains("mem query: kind must be one of"), "{text}");
    assert!(!text.contains("mem_query:"), "{text}");

    // Byte parity with the CLI surface for the same invalid argument (the
    // server wraps the message in the shared `eg: usage: ` renderer).
    let cli = eg_cmd(&repo)
        .args(["mem", "query", "anything", "--kind", "bogus"])
        .output()
        .unwrap();
    assert_eq!(cli.status.code(), Some(2));
    let cli_err = String::from_utf8_lossy(&cli.stderr);
    assert_eq!(cli_err.trim(), text.trim(), "CLI: {cli_err} | MCP: {text}");
    let _ = fs::remove_dir_all(&repo);
}

/// `unresolved` is a core tool now, and its `internal` flag must produce the
/// same bytes as the CLI flag.
#[test]
fn unresolved_internal_matches_cli() {
    use std::process::Command;

    let repo = fixture("unresolved-internal");
    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));

    // Inject one resolver gap (name exists in the index) and one true miss.
    let db = repo.join(".engram/index.db");
    let sql = "INSERT INTO unresolved_calls(file_id, dst_name, kind, site_line) \
               SELECT id, 'normalize', 'call', 9 FROM files WHERE path = 'utils.py';\n\
               INSERT INTO unresolved_calls(file_id, dst_name, kind, site_line) \
               SELECT id, 'ghost', 'call', 10 FROM files WHERE path = 'utils.py';";
    let out = Command::new("sqlite3").arg(&db).arg(sql).output().unwrap();
    assert!(out.status.success(), "sqlite3 failed: {out:?}");

    let mut srv = spawn(&repo);
    let names = init_and_list_tools(&mut srv);
    assert!(names.iter().any(|n| n == "unresolved"), "{names:?}");

    for (cli_args, tool_args, id) in [
        (
            vec!["unresolved", "--names", "--internal"],
            json!({"name": "unresolved", "arguments": {"names": true, "internal": true}}),
            20,
        ),
        (
            vec!["unresolved", "--internal"],
            json!({"name": "unresolved", "arguments": {"internal": true}}),
            21,
        ),
        (
            vec!["unresolved", "--names"],
            json!({"name": "unresolved", "arguments": {"names": true}}),
            22,
        ),
    ] {
        let cli = eg_cmd(&repo).args(&cli_args).output().unwrap();
        assert_eq!(cli.status.code(), Some(0), "{cli_args:?} failed");
        let resp = rpc(&mut srv, id, "tools/call", tool_args);
        assert_eq!(
            strip_footer(&result_text(&resp)),
            format!(
                "{}{}",
                String::from_utf8_lossy(&cli.stdout),
                String::from_utf8_lossy(&cli.stderr)
            ),
            "{cli_args:?} byte parity"
        );
    }

    let internal = eg_cmd(&repo)
        .args(["unresolved", "--names", "--internal"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&internal.stdout);
    assert!(stdout.contains("normalize [internal]"), "{stdout}");
    assert!(!stdout.contains("ghost"), "{stdout}");
}
