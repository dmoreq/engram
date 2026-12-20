//! MCP connection bootstrap: the initialize handshake, root resolution
//! (file URIs, percent-decoding, git-ancestor search), and the tools/call
//! argument gate. Protocol framing lives in the parent module.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{read_frame, write_result, Frame, McpState, PROTOCOL_VERSION};

pub(super) fn handle_initialize(
    params: Option<&Value>,
    root: &mut Option<PathBuf>,
    id: Option<Value>,
    out: &mut impl Write,
) -> std::io::Result<bool> {
    if let Some(p) = params {
        if let Some(client_name) = p
            .get("clientInfo")
            .and_then(|c| c.get("name"))
            .and_then(|n| n.as_str())
        {
            crate::journal::set_agent_context(client_name);
        }
    }
    let client_supports_roots = params
        .and_then(|p| p.get("capabilities"))
        .and_then(|c| c.get("roots"))
        .is_some_and(|r| !r.is_null() && r.as_bool() != Some(false));
    if root.is_none() {
        if let Some(p) = params {
            let root_candidate = p
                .get("rootUri")
                .and_then(|u| u.as_str())
                .or_else(|| p.get("rootPath").and_then(|u| u.as_str()))
                .or_else(|| {
                    p.get("workspaceFolders")
                        .and_then(|wf| wf.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|f| f.get("uri"))
                        .and_then(|u| u.as_str())
                });
            if let Some(uri) = root_candidate {
                if let Some(r) = root_from_uri(uri) {
                    *root = Some(r);
                }
            }
        }
    }
    let requested = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(|v| v.as_str());
    let negotiated = match requested {
        Some(v) if v == PROTOCOL_VERSION => v,
        _ => PROTOCOL_VERSION,
    };
    let result = json!({
        "protocolVersion": negotiated,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "engram", "version": env!("CARGO_PKG_VERSION")},
    });
    write_result(out, id, result)?;
    Ok(client_supports_roots)
}

/// Resolve a `file://` URI or raw path string to an active repository root.
pub(super) fn root_from_uri(uri: &str) -> Option<PathBuf> {
    let path_str = percent_decode(uri.strip_prefix("file://").unwrap_or(uri));
    root_from_path(Path::new(&path_str))
}

/// Decode percent-encoded bytes in a file URI path. Invalid escapes pass
/// through untouched; output stays lossy UTF-8 like the rest of the surface.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(decoded) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(decoded);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Active-root fallback shared by initialize and tools/call, resolved through
/// the shared `RepoRef` resolver: a nested `.engram/` store wins over the
/// enclosing git root (matching the CLI), and a subdirectory resolves to its
/// repository instead of standing in for one.
pub(super) fn root_from_path(start: &Path) -> Option<PathBuf> {
    crate::repo::RepoRef::resolve(Some(start))
        .ok()
        .map(|r| r.root().to_path_buf())
}

/// Query the client's workspace roots via `roots/list` once per connection
/// when `initialize` omitted `rootUri` and the client declared `capabilities.roots`.
fn request_client_roots(
    root: &mut Option<PathBuf>,
    roots_queried: &mut bool,
    pending_frames: &mut std::collections::VecDeque<Value>,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> std::io::Result<()> {
    const ROOTS_REQ_ID: &str = "eg-roots-1";
    const MAX_PENDING_FRAMES: usize = 64;
    *roots_queried = true;
    let req = json!({
        "jsonrpc": "2.0",
        "id": ROOTS_REQ_ID,
        "method": "roots/list",
        "params": {},
    });
    writeln!(out, "{req}")?;
    out.flush()?;
    let mut buf = Vec::new();
    loop {
        let msg = match read_frame(reader, out, &mut buf)? {
            Frame::Eof => return Ok(()),
            Frame::Skip => continue,
            Frame::Message(msg) => msg,
        };
        if msg.get("id").and_then(|v| v.as_str()) != Some(ROOTS_REQ_ID) {
            pending_frames.push_back(msg);
            if pending_frames.len() >= MAX_PENDING_FRAMES {
                return Ok(());
            }
            continue;
        }
        if let Some(resolved) = first_resolvable_root(&msg) {
            *root = Some(resolved);
        }
        return Ok(());
    }
}

/// First `roots/list` entry whose `file://` URI resolves to a repository root.
fn first_resolvable_root(msg: &Value) -> Option<PathBuf> {
    msg.get("result")?
        .get("roots")?
        .as_array()?
        .iter()
        .filter_map(|entry| entry.get("uri").and_then(|u| u.as_str()))
        .find_map(root_from_uri)
}

/// Pick the repository for a call that carries no `root` override.
///
/// An `explicit` root (`--root`, the launch directory, `rootUri`, or
/// `roots/list`) is final. Otherwise the root is a guess and is re-inferred
/// from every call that names a path: one server can be shared by several
/// projects, so the first guess must not outlive its call. A call without a
/// path keeps the last guess.
fn infer_active_root(root: &mut Option<PathBuf>, explicit: bool, arguments: &Value) {
    if explicit && root.is_some() {
        return;
    }
    let path_candidate = arguments
        .get("file")
        .or_else(|| arguments.get("path"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            arguments
                .get("paths")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.iter().find_map(|item| item.as_str()))
        })
        .or_else(|| {
            arguments
                .get("refs")
                .and_then(|v| v.as_str())
                .and_then(|s| s.split_whitespace().next())
                .filter(|s| !s.is_empty() && !s.starts_with("symbol:") && !s.starts_with("key:"))
        });
    if let Some(file_val) = path_candidate {
        let p = Path::new(file_val);
        let dir = if p.is_dir() {
            p
        } else {
            p.parent().unwrap_or(p)
        };
        let start = if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|c| c.join(dir))
                .unwrap_or_else(|_| dir.to_path_buf())
        };
        if let Ok(r) = crate::walk::discover_root(Some(&start)) {
            *root = Some(r);
            return;
        }
    }
    if root.is_none() {
        if let Ok(r) = crate::walk::discover_root(None) {
            *root = Some(r);
        }
    }
}

/// Journal a missing-required-argument error under the best-known root.
pub(super) fn journal_arg_error(tool_name: &str, arguments: &Value, state_root: Option<&Path>) {
    let opt_root = arguments
        .get("root")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let p = Path::new(s);
            root_from_path(p).unwrap_or_else(|| p.to_path_buf())
        })
        .or_else(|| state_root.map(Path::to_path_buf));
    let Some(r) = opt_root.as_deref() else {
        crate::journal::record_global_error("mcp", tool_name, 2);
        return;
    };
    crate::journal::begin("mcp", tool_name, &Vec::new());
    crate::journal::set_outcome("error");
    crate::journal::finalize(Some(r), 2, 0);
}

/// The per-call `root` override; `Err` carries the -32602 message.
pub(super) fn parse_override_root(arguments: &Value) -> Result<Option<PathBuf>, &'static str> {
    match arguments.get("root") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => {
            let p = Path::new(s);
            Ok(Some(root_from_path(p).unwrap_or_else(|| p.to_path_buf())))
        }
        Some(Value::String(_)) => Err("root must be a non-empty string"),
        Some(_) => Err("root must be a string"),
    }
}

/// Resolve the connection root for a call without an override: query the
/// client's roots once, then infer from the call's path arguments.
pub(super) fn resolve_state_root(
    state: &mut McpState,
    arguments: &Value,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> std::io::Result<Option<PathBuf>> {
    if state.root.is_none() && state.client_supports_roots && !state.roots_queried {
        request_client_roots(
            &mut state.root,
            &mut state.roots_queried,
            &mut state.pending_frames,
            reader,
            out,
        )?;
        state.root_explicit |= state.root.is_some();
    }
    infer_active_root(&mut state.root, state.root_explicit, arguments);
    Ok(state.root.clone())
}
