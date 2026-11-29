//! MCP parity and validation tests for `impact` with `diff` / `staged`.

use std::fs;

use serde_json::json;

use super::common::{eg_cmd, fixture, init_and_list_tools, result_text, rpc, spawn, strip_footer};

#[test]
fn impact_diff_mcp_parity_and_validation() {
    let repo = fixture("mcp-impact-diff");
    let git_run = |args: &[&str]| {
        let mut cmd = std::process::Command::new("git");
        for key in std::env::vars().map(|(k, _)| k).collect::<Vec<_>>() {
            if key.starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
        let st = cmd.arg("-C").arg(&repo).args(args).status().unwrap();
        assert!(st.success(), "git {args:?} failed");
    };
    git_run(&["init", "-q"]);
    git_run(&["config", "user.email", "t@example.com"]);
    git_run(&["config", "user.name", "T"]);
    git_run(&["add", "."]);
    git_run(&["commit", "-q", "-m", "init"]);

    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));

    fs::write(
        repo.join("utils.py"),
        "def normalize(text):\n    return text.strip().lower()\n\ndef caller():\n    return normalize('a')\n",
    )
    .unwrap();

    let cli_diff = eg_cmd(&repo).args(["impact", "--diff"]).output().unwrap();
    assert_eq!(cli_diff.status.code(), Some(0));
    let cli_stdout = String::from_utf8_lossy(&cli_diff.stdout).into_owned();

    let mut srv = spawn(&repo);
    let _ = init_and_list_tools(&mut srv);

    let mcp_diff = rpc(
        &mut srv,
        10,
        "tools/call",
        json!({"name": "impact", "arguments": {"diff": true}}),
    );
    assert_eq!(mcp_diff["result"]["isError"], false, "{mcp_diff}");
    assert_eq!(strip_footer(&result_text(&mcp_diff)), cli_stdout);

    // Reject file + diff and staged without diff
    let both = rpc(
        &mut srv,
        11,
        "tools/call",
        json!({"name": "impact", "arguments": {"file": "utils.py", "diff": true}}),
    );
    assert_eq!(both["result"]["isError"], true, "{both}");

    let staged_only = rpc(
        &mut srv,
        12,
        "tools/call",
        json!({"name": "impact", "arguments": {"staged": true}}),
    );
    assert_eq!(staged_only["result"]["isError"], true, "{staged_only}");

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn impact_cochange_mcp_parity() {
    let repo = fixture("mcp-impact-cochange");
    let git_run = |args: &[&str]| {
        let mut cmd = std::process::Command::new("git");
        for key in std::env::vars().map(|(k, _)| k).collect::<Vec<_>>() {
            if key.starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
        let st = cmd.arg("-C").arg(&repo).args(args).status().unwrap();
        assert!(st.success(), "git {args:?} failed");
    };
    git_run(&["init", "-q"]);
    git_run(&["config", "user.email", "t@example.com"]);
    git_run(&["config", "user.name", "T"]);

    for i in 0..3 {
        fs::write(repo.join("a.py"), format!("def alpha():\n    return {i}\n")).unwrap();
        fs::write(repo.join("b.py"), format!("def beta():\n    return {i}\n")).unwrap();
        git_run(&["add", "."]);
        git_run(&["commit", "-q", "-m", &format!("c{i}")]);
    }

    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));

    let cli_file = eg_cmd(&repo)
        .args(["impact", "a.py", "--co-change"])
        .output()
        .unwrap();
    assert_eq!(cli_file.status.code(), Some(0));
    let cli_file_out = String::from_utf8_lossy(&cli_file.stdout).into_owned();
    assert!(
        cli_file_out.contains("co-changed (git history):"),
        "{cli_file_out}"
    );
    assert!(
        cli_file_out.contains("b.py (P=1.00, n=3)"),
        "{cli_file_out}"
    );

    fs::write(repo.join("a.py"), "def alpha():\n    return 99\n").unwrap();
    let cli_diff = eg_cmd(&repo)
        .args(["impact", "--diff", "--co-change"])
        .output()
        .unwrap();
    assert_eq!(cli_diff.status.code(), Some(0));
    let cli_diff_out = String::from_utf8_lossy(&cli_diff.stdout).into_owned();
    assert!(
        cli_diff_out.contains("b.py (P=1.00, n=3)"),
        "{cli_diff_out}"
    );

    let mut srv = spawn(&repo);
    let _ = init_and_list_tools(&mut srv);

    let mcp_file = rpc(
        &mut srv,
        20,
        "tools/call",
        json!({"name": "impact", "arguments": {"file": "a.py", "co_change": true}}),
    );
    assert_eq!(mcp_file["result"]["isError"], false, "{mcp_file}");
    assert_eq!(strip_footer(&result_text(&mcp_file)), cli_file_out);

    let mcp_diff = rpc(
        &mut srv,
        21,
        "tools/call",
        json!({"name": "impact", "arguments": {"diff": true, "co_change": true}}),
    );
    assert_eq!(mcp_diff["result"]["isError"], false, "{mcp_diff}");
    assert_eq!(strip_footer(&result_text(&mcp_diff)), cli_diff_out);

    let _ = fs::remove_dir_all(&repo);
}
