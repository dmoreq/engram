//! A server shared by several projects must not pin the first inferred root.

use super::common::*;
use serde_json::json;
use std::path::Path;
use std::process::{Command, Stdio};

fn git_init(repo: &Path) {
    let mut cmd = Command::new("git");
    for key in std::env::vars().map(|(k, _)| k).collect::<Vec<_>>() {
        if key.starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    let out = cmd.arg("init").arg("-q").arg(repo).output().unwrap();
    assert!(out.status.success());
}

/// `eg mcp` with the given launch directory and optional explicit `--root`.
fn spawn_at(cwd: &Path, root: Option<&Path>) -> Server {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eg"));
    if let Some(root) = root {
        command.arg("--root").arg(root);
    }
    command
        .current_dir(cwd)
        .env("ENGRAM_GLOBAL_DIR", cwd.join(".test_global"))
        .env("EG_AUTO_BUILD", "1")
        .env_remove("EG_AUTO_BUILD_MAX_FILES")
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let stdin = child.stdin.take().unwrap();
    let reader = std::io::BufReader::new(child.stdout.take().unwrap());
    Server {
        child,
        stdin,
        reader,
    }
}

fn journal_lines(repo: &Path) -> usize {
    std::fs::read_to_string(repo.join(".engram/usage.log")).map_or(0, |text| text.lines().count())
}

fn symbols_call(srv: &mut Server, id: u64, repo: &Path) {
    let file = repo.join("utils.py");
    let call = rpc(
        srv,
        id,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": file.to_string_lossy()}}),
    );
    assert_eq!(call["result"]["isError"], false, "{}", result_text(&call));
}

#[test]
fn inferred_root_follows_each_call_across_projects() {
    let a = fixture("root-infer-a");
    let b = fixture("root-infer-b");
    git_init(&a);
    git_init(&b);
    // Launch outside any repository so nothing is explicit.
    let launch = fixture("root-infer-launch");
    let mut srv = spawn_at(&launch, None);
    init_and_list_tools(&mut srv);

    symbols_call(&mut srv, 3, &a);
    assert_eq!((journal_lines(&a), journal_lines(&b)), (1, 0));
    symbols_call(&mut srv, 4, &b);
    assert_eq!(
        (journal_lines(&a), journal_lines(&b)),
        (1, 1),
        "the second project must not be routed to the first"
    );
}

#[test]
fn explicit_root_is_never_replaced_by_inference() {
    let a = fixture("root-explicit-a");
    let b = fixture("root-explicit-b");
    git_init(&a);
    git_init(&b);
    let mut srv = spawn_at(&a, Some(&a));
    init_and_list_tools(&mut srv);

    // The call is routed to the explicit root and fails there: b's file is
    // not part of a's index.
    let file = b.join("utils.py");
    let call = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({"name": "symbols", "arguments": {"file": file.to_string_lossy()}}),
    );
    assert_eq!(call["result"]["isError"], true);
    assert_eq!(
        journal_lines(&b),
        0,
        "an explicit --root stays authoritative"
    );
    assert_eq!(journal_lines(&a), 1);
}
