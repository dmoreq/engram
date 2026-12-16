//! MCP stdio server: newline-delimited JSON-RPC 2.0 over stdin/stdout,
//! spawned by the agent host — eg still spawns no daemons. Tools correspond
//! to CLI subcommands and return the CLI's byte-identical stdout text;
//! `--compact` trims the exposed set. Tool schemas and the required-argument contract are rendered from the single `service::TOOL_SPECS`
//! table, and every call dispatches through `service::execute`, so the MCP
//! surface cannot drift from the CLI.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Value};

use crate::service::{
    from_tool_args, ParamKind, ParamSpec, Surface, ToolSpec, MAX_STR_ARRAY_ITEMS, TOOL_SPECS,
};

mod format;
use format::*;

mod handshake;

use handshake::{handle_initialize, infer_active_root, request_client_roots, root_from_path};

const PROTOCOL_VERSION: &str = "2025-06-18";

/// Tool registry rendered from the shared specs; `doctor` is deliberately
fn param_schema(param: &ParamSpec) -> (String, Value, bool) {
    let mut schema = match &param.kind {
        ParamKind::Str => json!({"type": "string"}),
        ParamKind::Int { min, max } => {
            let mut s = json!({"type": "integer", "minimum": min});
            if let Some(max) = max {
                s["maximum"] = json!(max);
            }
            s
        }
        ParamKind::Float { min, max } => {
            json!({"type": "number", "minimum": min, "maximum": max})
        }
        ParamKind::Bool => json!({"type": "boolean"}),
        ParamKind::StrArray => {
            json!({
                "type": "array",
                "items": {"type": "string"},
                "maxItems": MAX_STR_ARRAY_ITEMS
            })
        }
    };
    schema["description"] = json!(param.description);
    (param.name.to_string(), schema, param.required)
}

fn tool_schema(spec: &ToolSpec, compact: bool) -> Value {
    let mut props = serde_json::Map::new();
    let mut required: Vec<Value> = Vec::new();
    for param in spec.params {
        if compact && !param.compact {
            continue;
        }
        let (name, schema, is_required) = param_schema(param);
        props.insert(name, schema);
        if is_required {
            required.push(json!(param.name));
        }
    }
    props.entry("root").or_insert_with(|| {
        json!({
            "type": "string",
            "description": "Repo root",
        })
    });
    json!({
        "name": spec.name,
        "description": spec.description,
        "inputSchema": {
            "type": "object",
            "properties": Value::Object(props),
            "required": required,
        },
    })
}

fn tool_allowed(spec: &ToolSpec, compact: bool) -> bool {
    !compact || spec.compact
}

/// absent: `--invalidate` is reserved for the human CLI.
fn tools(compact: bool) -> Value {
    let list: Vec<Value> = TOOL_SPECS
        .iter()
        .filter(|spec| tool_allowed(spec, compact))
        .map(|spec| tool_schema(spec, compact))
        .collect();
    Value::Array(list)
}

struct McpState {
    root: Option<PathBuf>,
    /// True once the root came from `--root`, the launch directory, the
    /// handshake, or `roots/list`; false while it is only inferred per call.
    root_explicit: bool,
    client_supports_roots: bool,
    roots_queried: bool,
    judge: Option<crate::query::reuse::judge::JudgeSession>,
}

/// Serve until stdin closes. All protocol output goes to stdout; the only
/// stdout bytes ever written are complete JSON-RPC messages. One loop owns
/// the protocol state; tool dispatch is the only extraction boundary.
pub fn serve(root_arg: Option<&Path>, no_journal: bool, compact: bool) -> crate::error::Result<()> {
    let launch_root = crate::walk::discover_root(root_arg).ok();
    let mut state = McpState {
        root_explicit: launch_root.is_some(),
        root: launch_root,
        client_supports_roots: false,
        roots_queried: false,
        judge: None,
    };
    if no_journal {
        // Amendment 6 opt-out must hold on the MCP surface too (R6d A7).
        crate::journal::disable();
    }
    // One telemetry session tag per MCP connection: every journal line and
    // memory row this server writes carries it, so operators can trace a
    // single agent session across tools.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    crate::journal::set_mcp_session(&format!("mcp-{:x}-{:x}", std::process::id(), nanos));
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        match read_frame(&mut reader, &mut out, &mut buf)? {
            Frame::Eof => return Ok(()),
            Frame::Skip => continue,
            Frame::Message(msg) => handle_message(msg, &mut state, compact, &mut reader, &mut out)?,
        }
    }
}

/// One bounded input frame: a parsed message, a skipped frame (error already
/// written), or end of input.
enum Frame {
    Eof,
    Skip,
    Message(Value),
}

/// Read one newline-delimited frame. The MCP input is untrusted: the 8 MiB
/// cap keeps memory bounded, and an oversized frame is drained in chunks so
/// the next request still starts at a clean line.
fn read_frame(
    reader: &mut impl BufRead,
    out: &mut impl Write,
    buf: &mut Vec<u8>,
) -> std::io::Result<Frame> {
    const MAX_FRAME_BYTES: u64 = 8 * 1024 * 1024;
    buf.clear();
    let read = reader
        .by_ref()
        .take(MAX_FRAME_BYTES + 1)
        .read_until(b'\n', buf)?;
    if read == 0 {
        return Ok(Frame::Eof);
    }
    let newline_seen = buf.last() == Some(&b'\n');
    if read as u64 > MAX_FRAME_BYTES {
        // Drain the rest of the oversized frame. If the bounded read already
        // consumed the delimiter, do not drain: the next line is a fresh request.
        if !newline_seen {
            drain_oversized_frame(reader)?;
        }
        write_error(out, Some(Value::Null), -32600, "frame too large")?;
        return Ok(Frame::Skip);
    }
    let frame = match std::str::from_utf8(buf) {
        Ok(text) => text.trim(),
        Err(_) => {
            write_error(out, Some(Value::Null), -32700, "parse error")?;
            return Ok(Frame::Skip);
        }
    };
    if frame.is_empty() {
        return Ok(Frame::Skip);
    }
    match serde_json::from_str(frame) {
        Ok(v) => Ok(Frame::Message(v)),
        Err(_) => {
            write_error(out, Some(Value::Null), -32700, "parse error")?;
            Ok(Frame::Skip)
        }
    }
}

/// Drain an oversized frame chunk by chunk until its newline delimiter (or
/// EOF), so the next request starts at a clean line.
fn drain_oversized_frame(reader: &mut impl BufRead) -> std::io::Result<()> {
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        let nl = chunk.iter().position(|&b| b == b'\n');
        let take = nl.map(|i| i + 1).unwrap_or(chunk.len());
        reader.consume(take);
        if nl.is_some() {
            break;
        }
    }
    Ok(())
}

/// Validate the JSON-RPC envelope guards (object shape, protocol version, a
/// string method) and return the frame id with its method; `None` when the
/// frame was rejected (the error reply is already written) or is a client
/// response without a method (silently ignored). Every early return matches
/// the original `continue`: the loop reads the next frame.
fn validate_envelope(
    msg: &Value,
    out: &mut impl Write,
) -> std::io::Result<Option<(Option<Value>, String)>> {
    if !msg.is_object() {
        write_error(out, Some(Value::Null), -32600, "invalid request")?;
        return Ok(None);
    }
    let id = msg.get("id").cloned();
    if msg.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
        write_error(out, id, -32600, "invalid request: jsonrpc must be \"2.0\"")?;
        return Ok(None);
    }
    let Some(method_value) = msg.get("method") else {
        // A client response carries result/error and no method; ignore it.
        // Any other envelope without a method is an invalid request.
        if msg.get("result").is_none() && msg.get("error").is_none() {
            write_error(out, id, -32600, "invalid request: missing method")?;
        }
        return Ok(None);
    };
    let Some(method) = method_value.as_str().map(str::to_string) else {
        write_error(out, id, -32600, "invalid request: method must be a string")?;
        return Ok(None);
    };
    Ok(Some((id, method)))
}

/// Dispatch one validated JSON-RPC message; the envelope guards live in
/// `validate_envelope` and already wrote any error reply.
fn handle_message(
    msg: Value,
    state: &mut McpState,
    compact: bool,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> std::io::Result<()> {
    if let Some(j) = state.judge.as_mut() {
        j.reap_if_idle(std::time::Duration::from_secs(300));
    }
    let Some((id, method)) = validate_envelope(&msg, out)? else {
        return Ok(());
    };
    match method.as_str() {
        "initialize" => {
            state.client_supports_roots =
                handle_initialize(msg.get("params"), &mut state.root, id, out)?;
            state.root_explicit |= state.root.is_some();
        }
        "initialized" | "notifications/initialized" => {}
        "ping" => {
            write_result(out, id, json!({}))?;
        }
        "tools/list" => {
            write_result(out, id, json!({"tools": tools(compact)}))?;
        }
        "tools/call" => {
            let params = msg.get("params").cloned().unwrap_or(Value::Null);
            handle_tools_call(&params, state, compact, id, reader, out)?;
        }
        _ => {
            write_error(out, id, -32601, &format!("method not found: {method}"))?;
        }
    }
    Ok(())
}

/// One `tools/call`: validate the tool name and required args, run the tool
/// behind a panic boundary, and write the result.
fn handle_tools_call(
    params: &Value,
    state: &mut McpState,
    compact: bool,
    id: Option<Value>,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> std::io::Result<()> {
    let tool_name = params
        .get("name")
        .and_then(|n| n.as_str())
        .map(str::to_string);
    let Some(tool_name) = tool_name else {
        return write_error(out, id, -32602, "missing tool name");
    };
    if !TOOL_SPECS
        .iter()
        .any(|t| tool_allowed(t, compact) && t.name == tool_name)
    {
        return write_error(out, id, -32602, &format!("unknown tool '{tool_name}'"));
    }
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(v) if v.is_object() => v.clone(),
        Some(_) => {
            return write_error(out, id, -32602, "arguments must be an object");
        }
    };
    // Protocol-level invalid params (R7 L4): a missing required string must
    // be -32602, not a downstream "symbol '' not in index" tool result that
    // masks client bugs. Still journal the usage error so parity and error
    // telemetry stay accurate.
    if let Some(reason) = missing_required_arg(&tool_name, &arguments) {
        let opt_root = arguments
            .get("root")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let p = Path::new(s);
                root_from_path(p).unwrap_or_else(|| p.to_path_buf())
            })
            .or_else(|| state.root.clone());
        if let Some(r) = opt_root.as_deref() {
            crate::journal::begin("mcp", &tool_name, &Vec::new());
            crate::journal::set_outcome("error");
            crate::journal::finalize(Some(r), 2, 0);
        } else {
            crate::journal::record_global_error("mcp", &tool_name, 2);
        }
        return write_error(out, id, -32602, &reason);
    }
    let override_root = match arguments.get("root") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() => {
            let p = Path::new(s);
            Some(root_from_path(p).unwrap_or_else(|| p.to_path_buf()))
        }
        Some(Value::String(_)) => {
            return write_error(out, id, -32602, "root must be a non-empty string");
        }
        Some(_) => {
            return write_error(out, id, -32602, "root must be a string");
        }
    };
    let active_root = if let Some(ref r) = override_root {
        r.as_path()
    } else {
        if state.root.is_none() && state.client_supports_roots && !state.roots_queried {
            request_client_roots(&mut state.root, &mut state.roots_queried, reader, out)?;
            state.root_explicit |= state.root.is_some();
        }
        infer_active_root(&mut state.root, state.root_explicit, &arguments);
        let Some(active_root) = state.root.as_deref() else {
            crate::journal::record_global_error("mcp", &tool_name, 2);
            return write_result(
                out,
                id,
                json!({
                    "content": [{"type": "text", "text": "eg: usage: no git root ancestor found — initialize MCP with rootUri, pass root, or run inside a git repository\n"}],
                    "isError": true
                }),
            );
        };
        active_root
    };
    let (text, is_error, latency_ms, shown) =
        run_tool_journaled(active_root, &tool_name, &arguments, &mut state.judge);
    let text = format_mcp_output(&tool_name, text, is_error, shown, latency_ms);
    write_result(
        out,
        id,
        json!({"content": [{"type": "text", "text": text}], "isError": is_error}),
    )
}

/// Panic boundary + journal tail of one `tools/call`: one tool must not kill
/// the server (R6d A7), and the journal line is finalized on the panic path
/// too (the pending line is still armed; non-panic paths were finalized in
/// the service). Returns the tool text, the error flag, the footer latency,
/// and the service-arm shown count.
fn run_tool_journaled(
    root: &Path,
    tool_name: &str,
    arguments: &Value,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> (String, bool, f64, Option<usize>) {
    let started = Instant::now();
    // Panic isolation (R6d A7): one tool must not kill the server.
    let (text, is_error, exit_code, shown) =
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            call_tool(root, tool_name, arguments, false, judge)
        })) {
            Ok(v) => v,
            Err(_) => {
                *judge = None;
                (
                    "eg: internal: tool panicked — server still running\n".to_string(),
                    true,
                    6,
                    None,
                )
            }
        };
    let latency_us = started.elapsed().as_micros() as u64;
    let latency_ms = latency_us as f64 / 1000.0;
    // Finalize covers the panic path (the pending journal line is still
    // armed); non-panic paths were finalized in the service.
    crate::journal::finalize(Some(root), exit_code, latency_us);
    (text, is_error, latency_ms, shown)
}

/// Required-argument check rendered from the shared specs (protocol-level
/// validation mirrors inputSchema `required`).
fn missing_required_arg(tool: &str, args: &Value) -> Option<String> {
    let spec = TOOL_SPECS.iter().find(|t| t.name == tool)?;
    for param in spec.params {
        if !param.required {
            continue;
        }
        let absent = match &param.kind {
            ParamKind::StrArray => args
                .get(param.name)
                .and_then(|v| v.as_array())
                .map(|a| a.is_empty())
                .unwrap_or(true),
            ParamKind::Str => args
                .get(param.name)
                .and_then(|v| v.as_str())
                .map(|v| v.trim().is_empty())
                .unwrap_or(true),
            _ => args.get(param.name).is_none(),
        };
        if absent {
            let hint = if param.name == "terms" && args.get("query").is_some() {
                " (did you mean 'terms' instead of 'query'?)"
            } else {
                ""
            };
            return Some(format!(
                "missing required argument '{}' for tool '{tool}'{hint}",
                param.name
            ));
        }
    }
    None
}

/// Render one tool result: (text, is_error, exit_code, shown items). Success
/// text is the CLI's stdout; error text is the CLI's stdout (caveat/candidates)
/// followed by its stderr diagnostic — Amendment 8's error contract.
fn call_tool(
    root: &Path,
    tool: &str,
    args: &Value,
    no_journal: bool,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> (String, bool, i32, Option<usize>) {
    let outcome = from_tool_args(tool, args).map(|cmd| {
        let exec =
            crate::service::execute_with_judge(&cmd, Some(root), Surface::Mcp, !no_journal, judge);
        (exec.stdout, exec.stderr, exec.exit_code, exec.shown)
    });
    match outcome {
        Ok((mut stdout, stderr, 0, shown)) => {
            if !stderr.is_empty() {
                if !stdout.is_empty() && !stdout.ends_with('\n') {
                    stdout.push('\n');
                }
                stdout.push_str(&stderr);
            }
            (stdout, false, 0, shown)
        }
        Ok((stdout, stderr, code, _shown)) => {
            let mut text = stdout;
            text.push_str(&stderr);
            (text, true, code, None)
        }
        Err(e) => {
            if !no_journal {
                crate::journal::begin("mcp", tool, &Vec::new());
                crate::journal::set_outcome("error");
            }
            (format!("{e}\n"), true, e.exit_code(), None)
        }
    }
}
