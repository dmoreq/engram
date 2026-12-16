//! MCP in-process background lazy-embed worker tests (main repo vs linked worktree).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::json;

use super::common::*;

#[cfg(unix)]
fn install_judge_stub(dir: &Path, log_path: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let bin = dir.join("judge.sh");
    let script = format!(
        "#!/bin/sh\nwhile IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> '{}'\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{{\"decision\":\"duplicate\",\"similarity\":0.92}}' ;;\n    *) printf '%s\\n' '{{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}}' ;;\n  esac\ndone\n",
        log_path.display()
    );
    fs::write(&bin, script).unwrap();
    let mut perms = fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&bin, perms).unwrap();

    let models = dir.join("models");
    let py = models.join("python-6l");
    fs::create_dir_all(&py).unwrap();
    fs::write(py.join("model.safetensors"), "{}\n").unwrap();
    fs::write(
        models.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52}}}"#,
    )
    .unwrap();
    (bin, models)
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

fn embedding_count(repo: &Path) -> i64 {
    let Ok(conn) = engram::db::open_for_query(repo) else {
        return 0;
    };
    conn.query_row("SELECT COUNT(*) FROM symbol_embeddings", [], |r| r.get(0))
        .unwrap_or(0)
}

#[cfg(unix)]
#[test]
fn mcp_linked_worktree_skips_background_embed() {
    let base = super::common::mem_fixture("mcp-bg-wt");
    let main_repo = base.join("main");
    let wt_repo = base.join("wt");
    let scratch = base.join("scratch");
    fs::create_dir_all(&main_repo).unwrap();
    fs::create_dir_all(&scratch).unwrap();

    git(&main_repo, &["init", "-q"]);
    fs::write(
        main_repo.join("alpha.py"),
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n",
    )
    .unwrap();
    git(&main_repo, &["add", "alpha.py"]);
    git(
        &main_repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
    git(
        &main_repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-branch",
            wt_repo.to_str().unwrap(),
        ],
    );

    assert_eq!(
        eg_cmd(&wt_repo)
            .arg("build")
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );

    let judge_log = scratch.join("judge.log");
    let (bin, models) = install_judge_stub(&scratch, &judge_log);
    let mut srv = spawn_with_env(
        &wt_repo,
        true,
        &[
            ("EG_JUDGE_BIN", bin.as_path()),
            ("EG_ENGRAM_MODELS", models.as_path()),
        ],
    );
    let _ = rpc(
        &mut srv,
        1,
        "initialize",
        json!({"protocolVersion": "2024-11-05", "capabilities": {}}),
    );
    let search_resp = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "search", "arguments": {"terms": "collect"}}),
    );
    assert_eq!(search_resp["result"]["isError"], false, "{search_resp}");
    let reuse_resp = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({"name": "reuse", "arguments": {"all": true}}),
    );
    assert_eq!(reuse_resp["result"]["isError"], false, "{reuse_resp}");
    std::thread::sleep(Duration::from_millis(200));

    drop(srv);
    assert!(
        !judge_log.exists(),
        "linked worktree must not invoke background eg-judge"
    );
    assert_eq!(embedding_count(&wt_repo), 0);
    assert_eof_clean_exit(
        &wt_repo,
        &[
            ("EG_JUDGE_BIN", bin.as_path()),
            ("EG_ENGRAM_MODELS", models.as_path()),
        ],
    );
    let _ = fs::remove_dir_all(&base);
}

fn assert_eof_clean_exit(repo: &Path, envs: &[(&str, &Path)]) {
    use std::io::Write;
    use std::process::Stdio;

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_eg"));
    cmd.current_dir(repo)
        .args(["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{}}})
    )
    .unwrap();
    drop(stdin);
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
}

#[cfg(unix)]
#[test]
fn mcp_main_repo_background_embed_nonblocking_and_eof_clean() {
    let base = super::common::mem_fixture("mcp-bg-main");
    let main_repo = base.join("main");
    let scratch = base.join("scratch");
    fs::create_dir_all(&main_repo).unwrap();
    fs::create_dir_all(&scratch).unwrap();

    git(&main_repo, &["init", "-q"]);
    fs::write(
        main_repo.join("alpha.py"),
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n\ndef caller_one(rows):\n    return collect_names(rows)\n",
    )
    .unwrap();
    fs::write(
        main_repo.join("beta.py"),
        "def names_of(records):\n    def name_of(record):\n        return record.name\n\n    collected = [name_of(record) for record in records]\n    return collected\n",
    )
    .unwrap();
    git(&main_repo, &["add", "."]);
    git(
        &main_repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
    assert_eq!(
        eg_cmd(&main_repo)
            .arg("build")
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );

    let judge_log = scratch.join("judge.log");
    let (bin, models) = install_judge_stub(&scratch, &judge_log);
    let mut srv = spawn_with_env(
        &main_repo,
        true,
        &[
            ("EG_JUDGE_BIN", bin.as_path()),
            ("EG_ENGRAM_MODELS", models.as_path()),
        ],
    );
    let _ = rpc(
        &mut srv,
        1,
        "initialize",
        json!({"protocolVersion": "2024-11-05", "capabilities": {}}),
    );
    let search_resp = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "search", "arguments": {"terms": "collect"}}),
    );
    assert_eq!(search_resp["result"]["isError"], false, "{search_resp}");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && embedding_count(&main_repo) < 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        embedding_count(&main_repo) >= 2,
        "background worker should populate symbol_embeddings in main repo"
    );

    let deep_resp = rpc(
        &mut srv,
        3,
        "tools/call",
        json!({"name": "reuse", "arguments": {"paths": ["beta.py"], "deep": true, "explain": true}}),
    );
    assert_eq!(deep_resp["result"]["isError"], false, "{deep_resp}");
    let deep_text = result_text(&deep_resp);
    assert!(deep_text.contains("detector=D5"), "{deep_text}");

    let rebuild_resp = rpc(
        &mut srv,
        4,
        "tools/call",
        json!({"name": "build", "arguments": {"force": true}}),
    );
    assert_eq!(rebuild_resp["result"]["isError"], false, "{rebuild_resp}");

    drop(srv);
    assert_eof_clean_exit(
        &main_repo,
        &[
            ("EG_JUDGE_BIN", bin.as_path()),
            ("EG_ENGRAM_MODELS", models.as_path()),
        ],
    );
    let _ = fs::remove_dir_all(&base);
}

#[cfg(unix)]
fn init_main_repo_with_funcs(main_repo: &Path, count: usize) {
    git(main_repo, &["init", "-q"]);
    let mut src = String::new();
    for i in 0..count {
        src.push_str(&format!(
            "def compute_item_{i}(rows):\n    total = 0\n    for row in rows:\n        total += row + {i}\n    return total\n\n"
        ));
    }
    fs::write(main_repo.join("alpha.py"), src).unwrap();
    git(main_repo, &["add", "."]);
    git(
        main_repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
    assert_eq!(
        eg_cmd(main_repo)
            .arg("build")
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
}

#[cfg(unix)]
#[test]
fn mcp_bg_embed_concurrent_search_build_and_mem_query_skip_rescan() {
    let base = super::common::mem_fixture("mcp-bg-concurrent");
    let main_repo = base.join("main");
    let scratch = base.join("scratch");
    fs::create_dir_all(&main_repo).unwrap();
    fs::create_dir_all(&scratch).unwrap();
    init_main_repo_with_funcs(&main_repo, 10);

    let judge_log = scratch.join("judge.log");
    let (bin, models) = install_judge_stub(&scratch, &judge_log);
    let mut srv = spawn_with_env(
        &main_repo,
        true,
        &[
            ("EG_JUDGE_BIN", bin.as_path()),
            ("EG_ENGRAM_MODELS", models.as_path()),
        ],
    );
    let _ = rpc(
        &mut srv,
        1,
        "initialize",
        json!({"protocolVersion": "2024-11-05", "capabilities": {}}),
    );
    for id in 2..=4 {
        let resp = rpc(
            &mut srv,
            id,
            "tools/call",
            json!({"name": "search", "arguments": {"terms": "compute"}}),
        );
        assert_eq!(resp["result"]["isError"], false, "{resp}");
    }
    let build_resp = rpc(
        &mut srv,
        5,
        "tools/call",
        json!({"name": "build", "arguments": {"force": true}}),
    );
    assert_eq!(build_resp["result"]["isError"], false, "{build_resp}");
    let search_after = rpc(
        &mut srv,
        6,
        "tools/call",
        json!({"name": "search", "arguments": {"terms": "compute"}}),
    );
    assert_eq!(search_after["result"]["isError"], false, "{search_after}");

    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline && embedding_count(&main_repo) < 10 {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(embedding_count(&main_repo), 10);

    let lines_before = fs::read_to_string(&judge_log)
        .unwrap_or_default()
        .lines()
        .count();
    // Mutate source on disk without rebuilding index.db (`BUILT_AT` unchanged):
    // neither `mem_query` nor a subsequent `search` should re-scan/re-embed.
    let edited = fs::read_to_string(main_repo.join("alpha.py"))
        .unwrap()
        .replace("total = 0", "total = 1");
    fs::write(main_repo.join("alpha.py"), edited).unwrap();

    let mw = rpc(
        &mut srv,
        7,
        "tools/call",
        json!({"name": "mem_write", "arguments": {"key": "k1", "body": "note", "kind": "gotcha"}}),
    );
    assert_eq!(mw["result"]["isError"], false, "{mw}");
    let mq = rpc(
        &mut srv,
        8,
        "tools/call",
        json!({"name": "mem_query", "arguments": {"terms": "note"}}),
    );
    assert_eq!(mq["result"]["isError"], false, "{mq}");
    let s2 = rpc(
        &mut srv,
        9,
        "tools/call",
        json!({"name": "search", "arguments": {"terms": "compute"}}),
    );
    assert_eq!(s2["result"]["isError"], false, "{s2}");
    std::thread::sleep(Duration::from_millis(200));

    let lines_after = fs::read_to_string(&judge_log)
        .unwrap_or_default()
        .lines()
        .count();
    assert_eq!(
        lines_after, lines_before,
        "mem_query/cached search must not re-embed"
    );
    drop(srv);
    let _ = fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn mcp_bg_embed_recovers_after_judge_crash_and_rebuild() {
    use std::os::unix::fs::PermissionsExt;

    let base = super::common::mem_fixture("mcp-bg-crash");
    let main_repo = base.join("main");
    let scratch = base.join("scratch");
    fs::create_dir_all(&main_repo).unwrap();
    fs::create_dir_all(&scratch).unwrap();
    init_main_repo_with_funcs(&main_repo, 2);

    let ready_marker = scratch.join("ready");
    let bin = scratch.join("judge-flaky.sh");
    let script = format!(
        "#!/bin/sh\nif [ ! -f '{0}' ]; then\n  exit 1\nfi\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{{\"decision\":\"duplicate\",\"similarity\":0.92}}' ;;\n    *) printf '%s\\n' '{{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}}' ;;\n  esac\ndone\n",
        ready_marker.display()
    );
    fs::write(&bin, script).unwrap();
    let mut perms = fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&bin, perms).unwrap();
    let models = scratch.join("models");
    let py = models.join("python-6l");
    fs::create_dir_all(&py).unwrap();
    fs::write(py.join("model.safetensors"), "{}\n").unwrap();
    fs::write(
        models.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52}}}"#,
    )
    .unwrap();

    let mut srv = spawn_with_env(
        &main_repo,
        true,
        &[
            ("EG_JUDGE_BIN", bin.as_path()),
            ("EG_ENGRAM_MODELS", models.as_path()),
        ],
    );
    let _ = rpc(
        &mut srv,
        1,
        "initialize",
        json!({"protocolVersion": "2024-11-05", "capabilities": {}}),
    );
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(embedding_count(&main_repo), 0);

    fs::write(&ready_marker, b"ok\n").unwrap();
    let search = rpc(
        &mut srv,
        2,
        "tools/call",
        json!({"name": "search", "arguments": {"terms": "compute"}}),
    );
    assert_eq!(search["result"]["isError"], false, "{search}");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && embedding_count(&main_repo) < 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(embedding_count(&main_repo), 2);
    drop(srv);
    let _ = fs::remove_dir_all(&base);
}
