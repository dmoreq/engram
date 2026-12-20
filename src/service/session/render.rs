use crate::dashboard::data::types::AnalyticsView;
use serde_json::{json, Value};

pub(super) fn previous_json(prev: Option<&AnalyticsView>) -> Value {
    prev.map_or(Value::Null, |v| {
        let s = &v.summary;
        json!({"calls": s.total_calls, "saved_tokens": s.saved_tokens, "reliability_pct": s.reliability_pct, "p95_ms": s.p95_ms, "stale": s.stale_count, "stale_rate_pct": s.stale_rate_pct})
    })
}

pub(super) fn text_summary(doc: &Value) -> String {
    let n = |k: &str| doc[k].as_u64().unwrap_or(0);
    format!(
        "eg session: {} calls, {} errors, {} misses, {} tokens saved (est.)\n",
        n("calls"),
        n("errors"),
        n("misses"),
        n("saved_tokens")
    )
}
