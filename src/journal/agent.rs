//! Caller attribution: which agent invoked `eg`.
//!
//! Identity comes from the MCP handshake when present, then from an explicit
//! override, then from the environment markers the agent CLIs export to the
//! shells they spawn. Editor markers are deliberately narrow: Zed sets
//! `TERM_PROGRAM`/`ZED_TERM` for every terminal it opens, so those would label
//! a human typing in Zed as an agent. Only `ZED_ENVIRONMENT=worktree-shell`,
//! which the agent worktree shell sets, is trusted.
//!
//! Only a marker's presence is read, never its value: several of these
//! variables ship secrets. The one value read is `CLAUDE_CODE_SESSION_ID`, an
//! opaque id used as the session tag.

use std::cell::RefCell;

thread_local! {
    static CURRENT_AGENT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Sanitized environment tag: trimmed and capped at 64.
pub(crate) fn env_tag(key: &str) -> String {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().chars().take(64).collect())
        .unwrap_or_default()
}

/// Process-lifetime MCP session id: pinned once per `eg mcp` connection so
/// every telemetry line of one session shares a stable tag. No uuid crate:
/// the tag is a pid+clock token.
static MCP_SESSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Session attribution for memory rows and journal lines: an explicit
/// `$ENGRAM_SESSION` override wins over the process-lifetime MCP session id.
/// A plain CLI call falls back to the session id Claude Code exports to its
/// shells. An MCP server never does: one server process can outlive a session
/// and serve several repositories, so its inherited id would misattribute.
pub fn session_tag() -> String {
    resolve_session_tag(
        env_tag("ENGRAM_SESSION"),
        MCP_SESSION.get().map(String::as_str),
        env_tag("CLAUDE_CODE_SESSION_ID"),
    )
}

fn resolve_session_tag(explicit: String, mcp: Option<&str>, host: String) -> String {
    if !explicit.is_empty() {
        explicit
    } else {
        mcp.map_or(host, str::to_string)
    }
}

/// Pin the MCP session id for this process.
pub fn set_mcp_session(tag: &str) {
    let _ = MCP_SESSION.set(tag.to_string());
}

/// Set active agent context for subsequent journal invocations in this process
/// (e.g. from the MCP handshake `clientInfo.name`).
pub fn set_agent_context(name: &str) {
    if let Some(agent) = canonical_agent(name) {
        CURRENT_AGENT.with(|a| *a.borrow_mut() = Some(agent));
    }
}

const LOCAL_AGENT_MODE_PREFIX: &str = "local-agent-mode-";

/// Alias -> canonical slug. A client may identify itself with a product name
/// (`antigravity-client`), a binary name (`claude`), or a spelling variant;
/// without one table the dashboard splits one agent across several rows.
const AGENT_ALIASES: &[(&str, &str)] = &[
    ("antigravity", "antigravity"),
    ("antigravity-client", "antigravity"),
    ("claude", "claude-code"),
    ("claude-code", "claude-code"),
    ("claudecode", "claude-code"),
    ("claude_code", "claude-code"),
    ("codex", "codex"),
    ("opencode", "opencode"),
    ("zed", "zed"),
    ("zcode", "zcode"),
    ("user", "user"),
];

/// One canonical spelling for a caller-reported name. An unknown name is kept
/// as written (trimmed and capped): an operator's `ENGRAM_AGENT` tag must
/// survive even when it is not in the table.
///
/// Terminal safety: before the cap, control characters (C0/C1, including
/// `ESC`) and bidi/format characters are stripped, so MCP `clientInfo.name`
/// and `ENGRAM_AGENT` values can no longer carry escape payloads into `eg
/// monitor`'s raw-mode renderer or the web tags. Residual: journal lines
/// already written before this filter are not rewritten — the filter protects
/// new writes only (same-user data, matching the worktree-pointer residual).
pub(crate) fn canonical_agent(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some((_, canonical)) = AGENT_ALIASES.iter().find(|(alias, _)| *alias == lower) {
        return Some((*canonical).to_string());
    }
    // Claude desktop's local agent mode reports `local-agent-mode-<server>`
    // as the MCP client name; it is Claude Code driving the server.
    if lower.starts_with(LOCAL_AGENT_MODE_PREFIX) {
        return Some("claude-code".to_string());
    }
    let safe: String = trimmed
        .chars()
        .filter(|c| is_safe_agent_char(*c))
        .take(32)
        .collect();
    if safe.is_empty() {
        return None;
    }
    Some(safe)
}

/// A character that survives into a stored agent name: neither a Unicode
/// control character nor a bidi/format character that passes `is_control()`
/// but would flip terminal rendering or spoof attribution.
fn is_safe_agent_char(c: char) -> bool {
    if c.is_control() {
        return false;
    }
    !matches!(c,
        '\u{202A}'..='\u{202E}'   // bidi embedding and override
        | '\u{2066}'..='\u{2069}' // bidi isolate
        | '\u{200B}'..='\u{200F}' // zero-width and directional marks
        | '\u{FEFF}'              // byte-order mark / zero-width no-break space
    )
}

/// Env markers the agent CLIs export to the shells they spawn, innermost agent
/// first: Claude Code hosted inside Zed sets both `CLAUDECODE` and the Zed
/// marker, and the agent must win over the editor.
///
/// ZCode desktop exports `ZCODE_APP_VERSION` and `ZCODE_PROCESS_LABEL` into
/// every shell its tools spawn; without them an agent-driven call falls back
/// to `user` and the dashboard cannot tell the driver from a human terminal.
/// `ZCODE_MANAGED_PACKAGE` covers the packaged-agent variant.
const AGENT_MARKERS: &[(&str, &str)] = &[
    ("CLAUDECODE", "claude-code"),
    ("CODEX_TOOL_CALL_ID", "codex"),
    ("ZCODE_MANAGED_PACKAGE", "zcode"),
    ("ZCODE_APP_VERSION", "zcode"),
    ("ZCODE_PROCESS_LABEL", "zcode"),
    ("OPENCODE_CLIENT", "opencode"),
    ("ANTIGRAVITY_AGENT", "antigravity"),
];

/// The one Zed marker that identifies the agent worktree shell rather than
/// every terminal the editor opens.
const ZED_WORKTREE_SHELL: &str = "worktree-shell";

/// True when an agent launcher marker is present in the process environment.
pub fn has_agent_env_marker() -> bool {
    has_agent_env_marker_with(|key| std::env::var(key).ok())
}

/// True when the caller is a coding agent via MCP handshake (`clientInfo`),
/// explicit `ENGRAM_AGENT` override (other than `"user"`), or an environment
/// launcher marker.
pub fn has_agent_context() -> bool {
    CURRENT_AGENT.with(|a| a.borrow().as_deref().is_some_and(|n| n != "user"))
        || std::env::var("ENGRAM_AGENT")
            .ok()
            .as_deref()
            .and_then(canonical_agent)
            .is_some_and(|n| n != "user")
        || has_agent_env_marker()
}

fn has_agent_env_marker_with(lookup: impl Fn(&str) -> Option<String>) -> bool {
    AGENT_MARKERS.iter().any(|(key, _)| lookup(key).is_some())
        || lookup("ZED_ENVIRONMENT").as_deref() == Some(ZED_WORKTREE_SHELL)
}

/// Detect the calling agent identity from explicit context, environment markers,
/// or fall back to `"user"`.
pub fn detect_agent() -> String {
    identify(CURRENT_AGENT.with(|a| a.borrow().clone()), |key| {
        std::env::var(key).ok()
    })
}

fn identify(current: Option<String>, lookup: impl Fn(&str) -> Option<String>) -> String {
    if let Some(agent) = current {
        return agent;
    }
    // An explicit operator tag beats detection: an agent that exports it must
    // not be renamed by whichever marker its launcher happens to leave behind.
    if let Some(raw) = lookup("ENGRAM_AGENT") {
        if let Some(agent) = canonical_agent(&raw) {
            return agent;
        }
    }
    for (key, name) in AGENT_MARKERS {
        if lookup(key).is_some() {
            return (*name).to_string();
        }
    }
    if lookup("ZED_ENVIRONMENT").as_deref() == Some(ZED_WORKTREE_SHELL) {
        return "zed".to_string();
    }
    "user".to_string()
}

#[cfg(test)]
mod session_tag_tests {
    use super::resolve_session_tag;

    #[test]
    fn session_tag_prefers_override_then_mcp_then_host() {
        let tag = |explicit: &str, mcp: Option<&str>, host: &str| {
            resolve_session_tag(explicit.to_string(), mcp, host.to_string())
        };
        assert_eq!(tag("task", Some("mcp-1"), "host"), "task");
        assert_eq!(tag("", Some("mcp-1"), "host"), "mcp-1");
        assert_eq!(tag("", None, "host"), "host");
        assert_eq!(tag("", None, ""), "");
    }
}
