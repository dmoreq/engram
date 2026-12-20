//! Token-savings accounting: pricing model, per-tool savings arms, and the
//! number and percent formatting helpers for summary rows.

pub(crate) const PRICE_PER_TOKEN: f64 = 0.000003;
/// Cache-read cost multipliers applied to avoided context re-reads
/// (Anthropic/OpenAI prompt-cache read pricing sits in the 0.05x–0.10x range).
pub(crate) const CACHE_READ_LOW: f64 = 0.05;
pub(crate) const CACHE_READ_HIGH: f64 = 0.10;

/// Estimated tokens one rendered graph/context row replaces: a pointer the
/// agent would otherwise re-derive by reading the callee/caller source.
const GRAPH_ROW_TOKENS: usize = 350;
/// Estimated tokens one rendered search/symbol row replaces.
const SEARCH_ROW_TOKENS: usize = 300;
/// Estimated tokens one reuse hit replaces (candidate row plus its trimmed
/// code snippet).
const REUSE_RESULT_TOKENS: usize = 800;
/// Estimated tokens one reuse report replaces beyond its rows (the ranked
/// comparison prose the agent would otherwise write itself).
const REUSE_CALL_TOKENS: usize = 1200;
/// Estimated tokens one rendered symbol row replaces.
const SYMBOL_ROW_TOKENS: usize = 150;
/// Estimated tokens one retrieved memory note replaces (vs reading design docs).
const MEMORY_ROW_TOKENS: usize = 250;
/// Estimated tokens one successful build report replaces (the incremental
/// summary the agent would otherwise re-derive by re-running the build).
const BUILD_CALL_TOKENS: usize = 500;
/// Per-call overhead shared by every priced query arm: the result envelope,
/// staleness header, and pointer identity suffixes.
const QUERY_CALL_TOKENS: usize = 100;

/// Journaled tool names deliberately priced at zero: diagnostics, inventory
/// reports, and memory housekeeping replace no source-file read, so they
/// contribute no token-savings estimate. A new journaled tool must either
/// gain a pricing arm in `estimated_tokens_saved` or be listed here — pinned
/// by `service::tests::estimated_tokens_saved_covers_every_journaled_tool`.
pub const UNPRICED_TOOLS: &[&str] = &[
    "doctor",
    "usage",
    "session",
    "unresolved",
    "stats",
    "mem_write",
    "mem_touch",
    "mem_delete",
    "mem_export",
    "mem_import",
];

/// Estimated tokens one tool call saves the agent versus reading the same
/// result out of source files. The single coefficient table for BOTH telemetry
/// surfaces: `eg usage` aggregates journaled calls with it, and the MCP KPI
/// footer prices the single call it just rendered (subtracting that call's own
/// payload) — so the two surfaces cannot report contradictory numbers.
/// Net tokens saved after subtracting the tool output's own token cost (`output_bytes / 4`).
/// Returns `0` for duplicate calls and no-op builds.
pub fn net_tokens_saved(
    tool: &str,
    shown: usize,
    result_count: usize,
    output_bytes: usize,
    dup: bool,
    noop_build: bool,
) -> usize {
    if dup || noop_build {
        return 0;
    }
    estimated_tokens_saved(tool, shown, result_count, 1).saturating_sub(output_bytes / 4)
}

pub fn estimated_tokens_saved(
    tool: &str,
    shown: usize,
    result_count: usize,
    calls: usize,
) -> usize {
    match tool {
        "context" | "callers" | "callees" | "impact" | "imports" | "arch" => shown
            .saturating_mul(GRAPH_ROW_TOKENS)
            .saturating_add(calls.saturating_mul(QUERY_CALL_TOKENS)),
        "search" => shown
            .saturating_mul(SEARCH_ROW_TOKENS)
            .saturating_add(calls.saturating_mul(QUERY_CALL_TOKENS)),
        // An empty reuse result leaves the agent with the same work as
        // before: no rows were replaced, so no call overhead is priced.
        "reuse" if shown == 0 || result_count == 0 => 0,
        "reuse" => shown
            .saturating_mul(REUSE_RESULT_TOKENS)
            .saturating_add(calls.saturating_mul(REUSE_CALL_TOKENS)),
        "symbols" => shown.saturating_mul(SYMBOL_ROW_TOKENS),
        "mem_query" | "mem_get" if shown == 0 || result_count == 0 => 0,
        "mem_query" | "mem_get" => shown
            .saturating_mul(MEMORY_ROW_TOKENS)
            .saturating_add(calls.saturating_mul(QUERY_CALL_TOKENS)),
        "build" => calls.saturating_mul(BUILD_CALL_TOKENS),
        // Deliberately unpriced journaled tools (see UNPRICED_TOOLS).
        t if UNPRICED_TOOLS.contains(&t) => 0,
        // Legacy names from older journal generations, no longer dispatchable.
        _ => 0,
    }
}

pub(crate) fn format_number_with_commas(n: usize) -> String {
    let s = n.to_string();
    let mut result = String::new();
    let len = s.len();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(c);
    }
    result
}

pub(crate) fn percent(n: usize, d: usize) -> String {
    if d == 0 {
        "-".to_string()
    } else {
        format!("{:.1}%", 100.0 * n as f64 / d as f64)
    }
}

fn percentile_idx(len: usize, q: f64) -> usize {
    ((len as f64 * q).ceil() as usize)
        .saturating_sub(1)
        .min(len - 1)
}

/// `(p50, p95, avg)` in milliseconds; `None` when `lat_ms` is empty.
pub(crate) fn percentiles_ms(lat_ms: &mut [f64]) -> (Option<f64>, Option<f64>, Option<f64>) {
    if lat_ms.is_empty() {
        return (None, None, None);
    }
    lat_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = lat_ms.len();
    let p50 = lat_ms[percentile_idx(n, 0.50)];
    let p95 = lat_ms[percentile_idx(n, 0.95)];
    let avg = lat_ms.iter().sum::<f64>() / n as f64;
    (Some(p50), Some(p95), Some(avg))
}

pub(crate) fn format_ms(v: Option<f64>) -> String {
    match v {
        Some(n) => format!("{n:.1}ms"),
        None => "-".to_string(),
    }
}
