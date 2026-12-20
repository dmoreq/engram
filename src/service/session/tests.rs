use super::*;

fn entry(ts: f64, session: &str) -> UsageEntry {
    UsageEntry {
        ts: Some(ts),
        session: Some(session.into()),
        ..Default::default()
    }
}

#[test]
fn scope_applies_since_and_session() {
    let all = vec![entry(10.0, "a"), entry(20.0, "a"), entry(30.0, "b")];
    assert_eq!(scope_entries(&all, Some(20), None).len(), 2);
    assert_eq!(scope_entries(&all, None, Some("a")).len(), 2);
    assert_eq!(scope_entries(&all, Some(20), Some("a")).len(), 1);
    assert_eq!(scope_entries(&all, None, None).len(), 3);
}

#[test]
fn scope_canonicalizes_desktop_agent_name() {
    let mut e = entry(10.0, "a");
    e.agent = Some("local-agent-mode-engram".into());
    assert_eq!(
        scope_entries(&[e], None, None)[0].agent.as_deref(),
        Some("claude-code")
    );
}

#[test]
fn index_health_is_none_without_index() {
    let dir = std::env::temp_dir().join(format!("eg-sess-idx-{}", std::process::id()));
    assert!(engine::engine_snapshot_with_health(&dir).1.is_none());
}

#[test]
fn measured_summary_aggregates_output_bytes_and_skips_diagnostics() {
    let mk = |tool: &str, bytes: Option<usize>, us: f64| UsageEntry {
        tool: tool.into(),
        ts: Some(100.0),
        repo: Some("/r".into()),
        latency_us: Some(us),
        output_bytes: bytes,
        ..Default::default()
    };
    let all = vec![
        mk("session", Some(9999), 1000.0),
        mk("search", Some(400), 10_000.0),
        mk("context", Some(800), 20_000.0),
        mk("mem_query", Some(600), 30_000.0),
    ];
    let f = AnalyticsFilter::default();
    let m = measured_summary(&all, 0.0, &f);
    assert_eq!(m["calls"], 3);
    assert_eq!(m["sized_calls"], 3);
    assert_eq!(m["avg_bytes"], 600);
    assert_eq!(m["p50_ms"], 20.0);
    assert_eq!(m["graph"]["calls"], 1);
    assert_eq!(m["search"]["avg_bytes"], 400);
    assert_eq!(m["memory"]["calls"], 1);
}

#[test]
fn timeline_tracks_pillar_bucket_counts() {
    let mk = |tool: &str, ts: f64| UsageEntry {
        tool: tool.into(),
        ts: Some(ts),
        repo: Some("/r".into()),
        ..Default::default()
    };
    let all = vec![
        mk("context", 100.0),
        mk("callers", 101.0),
        mk("search", 102.0),
        mk("reuse", 103.0),
        mk("mem_query", 104.0),
        mk("build", 105.0),
    ];
    let f = AnalyticsFilter::default();
    let buckets = timeline(&all, 100.0, 340.0, &f);
    assert_eq!(buckets.len(), TIMELINE_BUCKETS);
    assert_eq!(buckets[0]["calls"], 6);
    assert_eq!(buckets[0]["graph"], 2);
    assert_eq!(buckets[0]["reuse"], 2);
    assert_eq!(buckets[0]["memory"], 1);
    assert_eq!(buckets[TIMELINE_BUCKETS - 1]["graph"], 0);
}

#[test]
fn previous_json_includes_stale_counts_and_rate() {
    let mut view = AnalyticsView::default();
    view.summary.total_calls = 10;
    view.summary.stale_count = 2;
    view.summary.stale_rate_pct = 20.0;
    let prev = previous_json(Some(&view));
    assert_eq!(prev["stale"], 2);
    assert_eq!(prev["stale_rate_pct"], 20.0);
    assert!(previous_json(None).is_null());
}

#[test]
fn timeline_handles_empty_entries_without_div_by_zero() {
    let f = AnalyticsFilter::default();
    let buckets = timeline(&[], 100.0, 100.0, &f);
    assert_eq!(buckets.len(), TIMELINE_BUCKETS);
    assert_eq!(buckets[0]["calls"], 0);
    assert_eq!(buckets[0]["graph"], 0);
    assert_eq!(buckets[0]["reuse"], 0);
    assert_eq!(buckets[0]["memory"], 0);
}

#[test]
fn arch_counts_as_graph_and_window_totals_span_all_entries() {
    let mk = |tool: &str, ts: f64, src: usize, out: usize, net: usize| UsageEntry {
        tool: tool.into(),
        ts: Some(ts),
        repo: Some("/r".into()),
        src_bytes: src as u64,
        output_bytes: Some(out),
        net_saved_tokens: Some(net as u64),
        ..Default::default()
    };
    let mut all: Vec<UsageEntry> = (0..15)
        .map(|i| mk("search", 100.0 + i as f64, 1000, 100, 200))
        .collect();
    all.push(mk("arch", 115.0, 500, 50, 100));
    all.push(mk("session", 116.0, 9999, 9999, 9999));
    let f = AnalyticsFilter::default();
    let buckets = timeline(&all, 100.0, 340.0, &f);
    assert_eq!(buckets[1]["graph"], 1);
    let tot = window_totals(&all, 100.0, &f);
    assert_eq!(tot.src_bytes, 15 * 1000 + 500);
    assert_eq!(tot.out_bytes, 15 * 100 + 50);
    assert_eq!(tot.net_saved_tokens, 15 * 200 + 100);
}
