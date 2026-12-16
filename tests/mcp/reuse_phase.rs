//! Reuse MCP parity and judge/allowlist surface tests.

use std::fs;

use serde_json::json;

use super::common::*;

#[test]
fn mcp_allowlist_write_requires_confirm() {
    let repo = fixture("mcp-reuse-allowlist-confirm");
    let mut srv = spawn(&repo);
    let rejected = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({
            "name": "mem_write",
            "arguments": {
                "key": "reuse-allow/a->b",
                "body": "intentional",
                "kind": "decision"
            }
        }),
    );
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    let accepted = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({
            "name": "mem_write",
            "arguments": {
                "key": "reuse-allow/a->b",
                "body": "intentional",
                "kind": "decision",
                "confirm": true
            }
        }),
    );
    assert_eq!(accepted["result"]["isError"], false, "{accepted}");
    let _ = fs::remove_dir_all(&repo);
}

#[cfg(unix)]
#[test]
fn mcp_reuse_judge_note_is_merged() {
    use std::os::unix::fs::PermissionsExt;

    let repo = super::common::mem_fixture("mcp-reuse-judge");
    fs::write(
        repo.join("gray_a.py"),
        "def normalize(value):\n    return value\n\ndef parse_token_value_data_extra(value):\n    return normalize(value)\n",
    )
    .unwrap();
    fs::write(
        repo.join("gray_b.py"),
        "def normalize(value):\n    return value\n\ndef parse_token_value(value):\n    return normalize(value)\n",
    )
    .unwrap();
    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));
    let bin = repo.join("judge.sh");
    fs::write(
        &bin,
        "#!/bin/sh\nwhile IFS= read -r _; do\n  printf '%s\\n' '{\"decision\":\"distinct\",\"similarity\":0.2}'\ndone\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&bin, perms).unwrap();
    let models = repo.join("models");
    let py = models.join("python-6l");
    fs::create_dir_all(&py).unwrap();
    fs::write(py.join("model.safetensors"), "{}\n").unwrap();
    fs::write(
        models.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52}}}"#,
    )
    .unwrap();

    let mut srv = spawn_with_env(
        &repo,
        true,
        &[
            ("EG_JUDGE_BIN", bin.as_path()),
            ("EG_ENGRAM_MODELS", models.as_path()),
        ],
    );
    let judged = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["gray_b.py"], "deep": true}}),
    );
    assert_eq!(judged["result"]["isError"], false, "{judged}");
    let text = result_text(&judged);
    assert!(text.contains("eg: judge: reviewed 1, rejected 1"), "{text}");
    assert!(text.contains("0 duplication candidate(s) found"), "{text}");

    let args_log = repo.join("args.log");
    fs::write(
        &bin,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nwhile IFS= read -r line; do\n  printf '%s\\n' '{{\"decision\":\"duplicate\",\"similarity\":0.9}}'\ndone\n",
            args_log.display()
        ),
    )
    .unwrap();
    let models2 = repo.join("models2");
    fs::create_dir_all(models2.join("python-6l")).unwrap();
    fs::write(models2.join("python-6l/model.safetensors"), "{}\n").unwrap();
    fs::write(
        models2.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.77}}}"#,
    )
    .unwrap();
    fs::write(
        models.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.88}}}"#,
    )
    .unwrap();
    let reloaded = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["gray_b.py"], "deep": true}}),
    );
    assert_eq!(reloaded["result"]["isError"], false, "{reloaded}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn mcp_reuse_phase1_parity() {
    let repo = fixture("mcp-reuse-phase1");
    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));

    let cli_ok = eg_cmd(&repo)
        .args(["reuse", "utils.py", "--explain"])
        .output()
        .unwrap();
    assert_eq!(cli_ok.status.code(), Some(0));

    let mut srv = spawn(&repo);
    let ok = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["utils.py"], "explain": true}}),
    );
    assert_eq!(ok["result"]["isError"], false, "{ok}");
    let expected_ok = format!(
        "{}{}",
        String::from_utf8_lossy(&cli_ok.stdout),
        String::from_utf8_lossy(&cli_ok.stderr)
    );
    assert_eq!(strip_footer(&result_text(&ok)), expected_ok);

    let cli_err = eg_cmd(&repo)
        .args(["reuse", "missing.py"])
        .output()
        .unwrap();
    assert_eq!(cli_err.status.code(), Some(1));
    let err = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["missing.py"]}}),
    );
    assert_eq!(err["result"]["isError"], true, "{err}");
    assert_eq!(
        strip_footer(&result_text(&err)),
        String::from_utf8_lossy(&cli_err.stderr).into_owned()
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn mcp_cross_pillar_callers_and_mem_query_parity() {
    let repo = super::common::mem_fixture("mcp-cross-pillar");
    fs::write(repo.join("leaf.py"), "def leaf_fn(x):\n    return x + 1\n").unwrap();
    fs::write(
        repo.join("mid.py"),
        "from leaf import leaf_fn\n\ndef mid_fn(x):\n    return leaf_fn(x)\n",
    )
    .unwrap();
    fs::write(
        repo.join("top.py"),
        "from mid import mid_fn\n\ndef top_fn(x):\n    return mid_fn(x)\n",
    )
    .unwrap();
    let build = eg_cmd(&repo).arg("build").output().unwrap();
    assert_eq!(build.status.code(), Some(0));

    let write_note = eg_cmd(&repo)
        .args([
            "mem",
            "write",
            "leaf-rule",
            "--kind",
            "gotcha",
            "--refs",
            "leaf.py#leaf.leaf_fn",
            "--body",
            "Never pass negative values to leaf_fn",
        ])
        .output()
        .unwrap();
    assert_eq!(write_note.status.code(), Some(0));

    let cli_callers = eg_cmd(&repo).args(["callers", "mid_fn"]).output().unwrap();
    assert_eq!(cli_callers.status.code(), Some(0));
    let cli_mem = eg_cmd(&repo)
        .args(["mem", "query", "mid_fn", "--local"])
        .output()
        .unwrap();
    assert_eq!(cli_mem.status.code(), Some(0));

    let mut srv = spawn(&repo);
    let mcp_callers = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({"name": "callers", "arguments": {"name": "mid_fn"}}),
    );
    assert_eq!(mcp_callers["result"]["isError"], false, "{mcp_callers}");
    assert_eq!(
        strip_footer(&result_text(&mcp_callers)),
        String::from_utf8_lossy(&cli_callers.stdout)
    );

    let mcp_mem = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"terms": "mid_fn", "local": true}}),
    );
    assert_eq!(mcp_mem["result"]["isError"], false, "{mcp_mem}");
    assert_eq!(
        strip_footer(&result_text(&mcp_mem)),
        String::from_utf8_lossy(&cli_mem.stdout)
    );
    let _ = fs::remove_dir_all(&repo);
}
