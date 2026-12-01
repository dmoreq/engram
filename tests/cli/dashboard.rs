//! Integration tests: read-only dashboard server, static routes, security guards, and APIs.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

use engram::dashboard::server::handle_client;

use super::common::*;

fn send_req(raw: &[u8], log_path: &Path, root: Option<&Path>, global: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let log = log_path.to_path_buf();
    let root_buf = root.map(Path::to_path_buf);
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let _ = handle_client(stream, &log, root_buf.as_deref(), global);
    });
    let mut client = TcpStream::connect(addr).unwrap();
    client.write_all(raw).unwrap();
    let mut resp = String::new();
    client.read_to_string(&mut resp).unwrap();
    handle.join().unwrap();
    resp
}

#[test]
fn dashboard_static_routes_and_head_method() {
    let repo = temp_repo("dash-static");
    let log = repo.join(".engram/usage.log");

    let html = send_req(
        b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n",
        &log,
        None,
        true,
    );
    assert!(html.starts_with("HTTP/1.1 200 OK"), "{html}");
    assert!(html.contains("text/html"), "{html}");
    assert!(html.contains("<script src=\"/app.js\"></script>"), "{html}");

    let css = send_req(
        b"GET /style.css?v=123 HTTP/1.1\r\nHost: localhost\r\n\r\n",
        &log,
        None,
        true,
    );
    assert!(css.starts_with("HTTP/1.1 200 OK"), "{css}");
    assert!(css.contains("body {"), "{css}");

    let js = send_req(
        b"GET /app.js HTTP/1.1\r\nHost: 127.0.0.1:8080\r\n\r\n",
        &log,
        None,
        true,
    );
    assert!(js.starts_with("HTTP/1.1 200 OK"), "{js}");
    assert!(js.contains("/api/summary"), "{js}");

    let head = send_req(
        b"HEAD /style.css HTTP/1.1\r\nHost: localhost\r\n\r\n",
        &log,
        None,
        true,
    );
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert!(head.ends_with("\r\n\r\n"), "HEAD must have no body: {head}");

    let gone = send_req(
        b"GET /events HTTP/1.1\r\nHost: localhost\r\n\r\n",
        &log,
        None,
        true,
    );
    assert!(gone.starts_with("HTTP/1.1 404 Not Found"), "{gone}");
}

#[test]
fn dashboard_security_guards_host_method_and_tracked_dir() {
    let repo = temp_repo("dash-sec");
    let log = repo.join(".engram/usage.log");

    // Non-loopback and missing Host must return 403 Forbidden.
    for req in [
        &b"GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n"[..],
        &b"GET / HTTP/1.1\r\n\r\n"[..],
        &b"GET / HTTP/1.1\r\nHost: 0.0.0.0:8080\r\n\r\n"[..],
    ] {
        let resp = send_req(req, &log, None, true);
        assert!(resp.starts_with("HTTP/1.1 403 Forbidden"), "{resp}");
    }

    // Mutating methods (POST) are rejected with 405 Method Not Allowed.
    let post = send_req(
        b"POST /api/memory/touch HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n{}",
        &log,
        None,
        true,
    );
    assert!(
        post.starts_with("HTTP/1.1 405 Method Not Allowed"),
        "{post}"
    );

    // CLI refuses non-loopback --host.
    let out = eg(&repo)
        .args(["dashboard", "--host", "0.0.0.0"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn dashboard_api_endpoints_return_summary_memories_and_reuse() {
    let repo = temp_repo("dash-api");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib.rs"), "pub fn alpha() {}\n").unwrap();
    let (code, _, _) = mem_write(&repo, "dash-note", "dashboard memory note", "fact");
    assert_eq!(code, 0);

    let log = repo.join(".engram/usage.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let repo_str = repo.to_string_lossy();
    let line = serde_json::json!({
        "ts": 1700000001.0,
        "tool": "callers",
        "repo": repo_str.as_ref(),
        "repo_name": "dash-api",
        "agent": "codex",
        "shown": 2,
        "result_count": 2,
        "latency_us": 1200.0,
        "exit_code": 0
    });
    fs::write(&log, format!("{line}\n")).unwrap();

    let sum_resp = send_req(
        b"GET /api/summary HTTP/1.1\r\nHost: localhost\r\n\r\n",
        &log,
        Some(&repo),
        false,
    );
    assert!(sum_resp.starts_with("HTTP/1.1 200 OK"), "{sum_resp}");
    let sum_body = sum_resp.split("\r\n\r\n").nth(1).unwrap();
    let sum_json: serde_json::Value = serde_json::from_str(sum_body).unwrap();
    assert_eq!(sum_json["total_calls"], 1);
    assert_eq!(sum_json["agent_aggs"]["codex"]["calls"], 1);

    let mem_resp = send_req(
        b"GET /api/memories HTTP/1.1\r\nHost: localhost\r\n\r\n",
        &log,
        Some(&repo),
        false,
    );
    assert!(mem_resp.starts_with("HTTP/1.1 200 OK"), "{mem_resp}");
    let mem_body = mem_resp.split("\r\n\r\n").nth(1).unwrap();
    let mem_json: serde_json::Value = serde_json::from_str(mem_body).unwrap();
    assert!(
        mem_json["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["key"] == "dash-note"),
        "{mem_json}"
    );

    let reuse_resp = send_req(
        b"GET /api/reuse HTTP/1.1\r\nHost: localhost\r\n\r\n",
        &log,
        Some(&repo),
        false,
    );
    assert!(reuse_resp.starts_with("HTTP/1.1 200 OK"), "{reuse_resp}");
    let reuse_body = reuse_resp.split("\r\n\r\n").nth(1).unwrap();
    let reuse_json: serde_json::Value = serde_json::from_str(reuse_body).unwrap();
    assert!(reuse_json["candidates"].is_array(), "{reuse_json}");
    assert!(reuse_json["summary"].is_object(), "{reuse_json}");
}
