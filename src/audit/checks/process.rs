//! Process-waste checks over `usage.log`: repeat query loops, stale bursts,
//! and unused core MCP tools. Strictly read-only over journaled events.

use std::collections::{HashSet, VecDeque};

use crate::audit::collect::ProcessEvent;

use super::*;

const REPEAT_WINDOW_SECS: i64 = 60;
const REPEAT_MIN_CONSECUTIVE: usize = 3;
const STALE_MIN_CONSECUTIVE: usize = 4;
const UNUSED_CORE_MIN_CALLS: usize = 50;

fn sorted_events(data: &AuditData) -> Vec<&ProcessEvent> {
    let mut events: Vec<&ProcessEvent> = data.window_metrics.events.iter().collect();
    events.sort_by_key(|e| e.ts);
    events
}

/// Count distinct >= 3 consecutive zero-result or same-error runs within 60s.
fn count_repeat_loops(events: &[&ProcessEvent]) -> usize {
    let mut loops = 0usize;
    let mut run_key: Option<(&str, Option<i64>)> = None;
    let mut window: VecDeque<i64> = VecDeque::new();
    let mut in_loop = false;

    for e in events {
        if e.result_count != 0 && e.exit_code < 2 {
            run_key = None;
            window.clear();
            in_loop = false;
            continue;
        }
        let err_key = (e.exit_code >= 2).then_some(e.exit_code);
        let key = (e.tool.as_str(), err_key);
        if run_key != Some(key) {
            run_key = Some(key);
            window.clear();
            in_loop = false;
        }
        window.push_back(e.ts);
        while window
            .front()
            .is_some_and(|&t| e.ts - t > REPEAT_WINDOW_SECS)
        {
            window.pop_front();
        }
        if window.len() >= REPEAT_MIN_CONSECUTIVE {
            if !in_loop {
                loops += 1;
                in_loop = true;
            }
        } else {
            in_loop = false;
        }
    }
    loops
}

/// Detect >= 3 consecutive calls to the same tool with `result_count == 0`
/// (or same non-zero error exit code >= 2) within 60 seconds.
pub(super) fn repeat_query_loop(data: &AuditData) -> CheckResult {
    let events = sorted_events(data);
    if events.len() < REPEAT_MIN_CONSECUTIVE {
        return check(CheckSpec {
            id: "process.repeat_query_loop",
            dimension: "process",
            status: Status::Insufficient,
            value: None,
            unit: "loops",
            threshold: lower(0.0, None, None),
            action: "usage",
            message: format!(
                "only {} calls in window; need {REPEAT_MIN_CONSECUTIVE}",
                events.len()
            ),
        });
    }

    let loops = count_repeat_loops(&events);
    let threshold = lower(0.0, None, None);
    let value = loops as f64;
    check(CheckSpec { id: "process.repeat_query_loop", dimension: "process", status: threshold.evaluate(value, None), value: Some(value), unit: "loops", threshold, action: "usage", message: format!("{loops} repeat zero-result/error loops (>= {REPEAT_MIN_CONSECUTIVE} within {REPEAT_WINDOW_SECS}s)") })
}

/// Detect >= 4 consecutive queries reporting `stale` without an intervening `build`.
pub(super) fn stale_burst(data: &AuditData) -> CheckResult {
    let events = sorted_events(data);
    if events.len() < STALE_MIN_CONSECUTIVE {
        return check(CheckSpec {
            id: "process.stale_burst",
            dimension: "process",
            status: Status::Insufficient,
            value: None,
            unit: "bursts",
            threshold: lower(0.0, None, None),
            action: "usage",
            message: format!(
                "only {} calls in window; need {STALE_MIN_CONSECUTIVE}",
                events.len()
            ),
        });
    }

    let mut bursts = 0usize;
    let mut consecutive = 0usize;
    for e in &events {
        if e.tool == "build" || !e.stale {
            consecutive = 0;
            continue;
        }
        consecutive += 1;
        if consecutive == STALE_MIN_CONSECUTIVE {
            bursts += 1;
        }
    }

    let threshold = lower(0.0, None, None);
    let value = bursts as f64;
    check(CheckSpec { id: "process.stale_burst", dimension: "process", status: threshold.evaluate(value, None), value: Some(value), unit: "bursts", threshold, action: "usage", message: format!("{bursts} stale bursts (>= {STALE_MIN_CONSECUTIVE} consecutive stale queries without build)") })
}

/// When total calls >= 50 in window, report core MCP tools with 0 calls
/// (suggesting `eg mcp --compact`).
pub(super) fn unused_core_tools(data: &AuditData) -> CheckResult {
    let total = data.window_metrics.entries;
    if total < UNUSED_CORE_MIN_CALLS {
        return check(CheckSpec {
            id: "process.unused_core_tools",
            dimension: "process",
            status: Status::Insufficient,
            value: None,
            unit: "tools",
            threshold: lower(0.0, None, None),
            action: "usage",
            message: format!("only {total} calls in window; need {UNUSED_CORE_MIN_CALLS}"),
        });
    }

    let seen: HashSet<&str> = data
        .window_metrics
        .events
        .iter()
        .map(|e| e.tool.as_str())
        .collect();
    let unused: Vec<&str> = crate::service::TOOL_SPECS
        .iter()
        .filter(|spec| spec.core && !seen.contains(spec.name))
        .map(|spec| spec.name)
        .collect();

    let threshold = lower(0.0, None, None);
    let count = unused.len();
    let msg = if count == 0 {
        format!("all core MCP tools used across {total} calls")
    } else {
        let preview = if count <= 5 {
            unused.join(", ")
        } else {
            format!("{}, ...", unused[..5].join(", "))
        };
        format!("{count} core MCP tools had 0 calls in {total} calls ({preview}); consider omitting unused tools from the active MCP profile")
    };
    check(CheckSpec {
        id: "process.unused_core_tools",
        dimension: "process",
        status: threshold.evaluate(count as f64, None),
        value: Some(count as f64),
        unit: "tools",
        threshold,
        action: "usage",
        message: msg,
    })
}
