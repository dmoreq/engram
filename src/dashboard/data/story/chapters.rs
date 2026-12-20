//! Deterministic chapter segmentation and Replay row interleaving.

use std::collections::{HashMap, HashSet};

use crate::dashboard::data::pillar::measured_entry_saved;
use crate::dashboard::data::story::ledger::LedgerEntry;
use crate::error::ExitClass;
use crate::journal::UsageEntry;

pub const CHAPTER_GAP_SECS: f64 = 300.0;
pub const CHAPTER_JACCARD_MIN: f64 = 0.2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayRowKind {
    Call,
    HostDiscover { second_look: bool },
    HostEdit { count: usize },
}

#[derive(Debug, Clone)]
pub struct ReplayRow {
    pub ts: f64,
    pub kind: ReplayRowKind,
    pub tool: String,
    pub arg: String,
    pub result_text: String,
    pub latency_ms: Option<f64>,
    pub saved_tokens: usize,
    pub is_estimated: bool,
    pub exit_code: i64,
    pub exit_class: ExitClass,
    pub freshness: String,
    pub src_bytes: u64,
    pub output_bytes: usize,
    pub target_hint: Option<String>,
    pub chapter_idx: usize,
}

#[derive(Debug, Clone)]
pub struct Chapter {
    pub index: usize,
    pub start_ts: f64,
    pub title: String,
    pub calls: usize,
    pub saved_tokens: usize,
    pub rows: Vec<ReplayRow>,
}

pub(crate) fn entry_arg(e: &UsageEntry) -> String {
    if let Some(args) = e.args.as_ref() {
        for key in ["terms", "target", "symbol", "key", "path", "file"] {
            if let Some(s) = args.get(key).and_then(|v| v.as_str()) {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
        }
    }
    e.mem_keys.first().cloned().unwrap_or_default()
}

pub(crate) fn entry_target_dir(e: &UsageEntry) -> Option<String> {
    let raw = e
        .args
        .as_ref()
        .and_then(|a| {
            ["path", "file", "target"]
                .into_iter()
                .find_map(|k| a.get(k).and_then(|v| v.as_str()))
        })
        .unwrap_or("");
    let dir = raw.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    (!dir.is_empty()).then(|| format!("{dir}/"))
}

pub(crate) fn extract_terms(e: &UsageEntry) -> HashSet<String> {
    let mut set = HashSet::new();
    let mut push_tokens = |s: &str| {
        for tok in s.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-' && c != '/') {
            let low = tok.to_ascii_lowercase();
            if low.len() >= 2 {
                set.insert(low);
            }
        }
    };
    if let Some(args) = e.args.as_ref() {
        for key in ["terms", "target", "symbol", "path", "key"] {
            if let Some(s) = args.get(key).and_then(|v| v.as_str()) {
                push_tokens(s);
            }
        }
    }
    for mk in &e.mem_keys {
        push_tokens(mk);
    }
    set
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 1.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union == 0.0 {
        1.0
    } else {
        inter / union
    }
}

fn format_result_text(e: &UsageEntry) -> String {
    let class = ExitClass::of(e.exit_code);
    match class {
        ExitClass::Empty => "empty".to_string(),
        ExitClass::Error => format!("exit {}", e.exit_code),
        ExitClass::Ambiguous => "ambiguous".to_string(),
        ExitClass::Ok => {
            let shown = e.shown.unwrap_or(e.result_count).max(0);
            let total = e.total.max(shown);
            if e.tool == "mem_write" {
                "written".to_string()
            } else if e.tool == "mem_query" || e.tool == "mem_get" {
                format!("{shown} note")
            } else if e.tool == "context" {
                format!("{shown} card")
            } else if e.tool == "impact" {
                format!("{shown} file")
            } else if total > shown && shown > 0 {
                format!("{shown}/{total}")
            } else {
                format!("{shown}")
            }
        }
    }
}

fn call_row(e: &UsageEntry, chapter_idx: usize) -> ReplayRow {
    let (saved_tokens, is_estimated) = measured_entry_saved(e);
    let class = ExitClass::of(e.exit_code);
    let arg = entry_arg(e);
    let freshness = e
        .freshness
        .as_ref()
        .and_then(|f| f.state.clone())
        .unwrap_or_else(|| if e.stale { "stale" } else { "ok" }.to_string());
    let target_hint = (class == ExitClass::Empty && !arg.is_empty()).then(|| arg.clone());
    ReplayRow {
        ts: e.ts.unwrap_or(0.0),
        kind: ReplayRowKind::Call,
        tool: e.tool.clone(),
        arg,
        result_text: format_result_text(e),
        latency_ms: e.latency_us.map(|us| us / 1000.0),
        saved_tokens,
        is_estimated,
        exit_code: e.exit_code,
        exit_class: class,
        freshness,
        src_bytes: e.src_bytes,
        output_bytes: e.output_bytes.unwrap_or(0),
        target_hint,
        chapter_idx,
    }
}

enum TimelineEvent<'a> {
    Call(&'a UsageEntry, f64),
    Discover(f64, bool),
    Edit(f64, String),
}

impl TimelineEvent<'_> {
    fn ts(&self) -> f64 {
        match self {
            Self::Call(_, t) | Self::Discover(t, _) | Self::Edit(t, _) => *t,
        }
    }
}

fn chapter_title(term_freq: &HashMap<String, usize>, dirs: &[String], fallback: &str) -> String {
    if let Some((term, _)) = term_freq
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
    {
        return term.clone();
    }
    if let Some(dir) = dirs.first() {
        return dir.clone();
    }
    fallback.to_string()
}

pub(crate) fn build_chapters(
    calls: &[&UsageEntry],
    ledger: Option<&[LedgerEntry]>,
    second_look_indices: &HashSet<usize>,
) -> Vec<Chapter> {
    if calls.is_empty() {
        return Vec::new();
    }
    let min_ts = calls
        .iter()
        .filter_map(|e| e.ts)
        .fold(f64::INFINITY, f64::min);
    let max_ts = calls
        .iter()
        .filter_map(|e| e.ts)
        .fold(f64::NEG_INFINITY, f64::max);

    let mut events: Vec<TimelineEvent<'_>> = calls
        .iter()
        .map(|e| TimelineEvent::Call(e, e.ts.unwrap_or(0.0)))
        .collect();
    if let Some(list) = ledger {
        for (idx, le) in list.iter().enumerate() {
            let t = le.t as f64;
            if min_ts.is_finite() && (t < min_ts - 60.0 || t > max_ts + 60.0) {
                continue;
            }
            if le.k == "discover" {
                events.push(TimelineEvent::Discover(
                    t,
                    second_look_indices.contains(&idx),
                ));
            } else if le.k == "edit" {
                events.push(TimelineEvent::Edit(
                    t,
                    le.repo.clone().unwrap_or_else(|| "file".into()),
                ));
            }
        }
    }
    events.sort_by(|a, b| {
        a.ts()
            .partial_cmp(&b.ts())
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut chapters: Vec<Chapter> = Vec::new();
    let mut cur_rows: Vec<ReplayRow> = Vec::new();
    let mut cur_terms: HashSet<String> = HashSet::new();
    let mut term_freq: HashMap<String, usize> = HashMap::new();
    let mut cur_dirs: Vec<String> = Vec::new();
    let mut recent_terms: Vec<HashSet<String>> = Vec::new();
    let mut cur_calls = 0usize;
    let mut cur_saved = 0usize;
    let mut cur_start = events[0].ts();
    let mut last_ts = cur_start;
    let mut prev_was_mem_write = false;
    let mut prev_was_edit = false;
    let mut first_tool = String::new();

    let flush = |chapters: &mut Vec<Chapter>,
                 rows: &mut Vec<ReplayRow>,
                 freq: &mut HashMap<String, usize>,
                 dirs: &mut Vec<String>,
                 terms: &mut HashSet<String>,
                 recent: &mut Vec<HashSet<String>>,
                 start: f64,
                 call_count: usize,
                 saved: usize,
                 fb: &str| {
        if rows.is_empty() {
            return;
        }
        let idx = chapters.len() + 1;
        for r in rows.iter_mut() {
            r.chapter_idx = idx;
        }
        chapters.push(Chapter {
            index: idx,
            start_ts: start,
            title: chapter_title(freq, dirs, fb),
            calls: call_count,
            saved_tokens: saved,
            rows: std::mem::take(rows),
        });
        freq.clear();
        dirs.clear();
        terms.clear();
        recent.clear();
    };

    for ev in events {
        let t = ev.ts();
        let gap_split = !cur_rows.is_empty() && (t - last_ts) > CHAPTER_GAP_SECS;
        let is_build_open =
            matches!(&ev, TimelineEvent::Call(e, _) if e.tool == "build") && !cur_rows.is_empty();
        let term_split = match &ev {
            TimelineEvent::Call(e, _)
                if !cur_rows.is_empty()
                    && !prev_was_mem_write
                    && !matches!(e.tool.as_str(), "mem_write" | "mem_touch") =>
            {
                let et = extract_terms(e);
                !cur_terms.is_empty()
                    && !et.is_empty()
                    && jaccard(&et, &cur_terms) < CHAPTER_JACCARD_MIN
            }
            _ => false,
        };
        let edit_open =
            matches!(&ev, TimelineEvent::Edit(..)) && !prev_was_edit && prev_was_mem_write;
        let _ = edit_open;
        if gap_split || prev_was_mem_write || is_build_open || term_split {
            flush(
                &mut chapters,
                &mut cur_rows,
                &mut term_freq,
                &mut cur_dirs,
                &mut cur_terms,
                &mut recent_terms,
                cur_start,
                cur_calls,
                cur_saved,
                &first_tool,
            );
            cur_calls = 0;
            cur_saved = 0;
            cur_start = t;
            first_tool.clear();
        }
        last_ts = t;
        match ev {
            TimelineEvent::Call(e, _) => {
                let row = call_row(e, chapters.len() + 1);
                cur_calls += 1;
                cur_saved += row.saved_tokens;
                if first_tool.is_empty() {
                    first_tool = e.tool.clone();
                }
                let et = extract_terms(e);
                for tok in &et {
                    *term_freq.entry(tok.clone()).or_default() += 1;
                    cur_terms.insert(tok.clone());
                }
                recent_terms.push(et);
                if let Some(d) = entry_target_dir(e) {
                    cur_dirs.push(d);
                }
                prev_was_mem_write = e.tool == "mem_write";
                prev_was_edit = false;
                cur_rows.push(row);
            }
            TimelineEvent::Discover(ts, sl) => {
                prev_was_mem_write = false;
                prev_was_edit = false;
                cur_rows.push(ReplayRow {
                    ts,
                    kind: ReplayRowKind::HostDiscover { second_look: sl },
                    tool: "rg/grep".into(),
                    arg: "(host)".into(),
                    result_text: if sl { "second look" } else { "" }.into(),
                    latency_ms: None,
                    saved_tokens: 0,
                    is_estimated: false,
                    exit_code: 0,
                    exit_class: ExitClass::Ok,
                    freshness: String::new(),
                    src_bytes: 0,
                    output_bytes: 0,
                    target_hint: None,
                    chapter_idx: chapters.len() + 1,
                });
            }
            TimelineEvent::Edit(ts, label) => {
                prev_was_mem_write = false;
                prev_was_edit = true;
                if let Some(last) = cur_rows.last_mut() {
                    if let ReplayRowKind::HostEdit { count } = &mut last.kind {
                        if last.arg == label {
                            *count += 1;
                            continue;
                        }
                    }
                }
                cur_rows.push(ReplayRow {
                    ts,
                    kind: ReplayRowKind::HostEdit { count: 1 },
                    tool: "edit".into(),
                    arg: label,
                    result_text: String::new(),
                    latency_ms: None,
                    saved_tokens: 0,
                    is_estimated: false,
                    exit_code: 0,
                    exit_class: ExitClass::Ok,
                    freshness: String::new(),
                    src_bytes: 0,
                    output_bytes: 0,
                    target_hint: None,
                    chapter_idx: chapters.len() + 1,
                });
            }
        }
    }
    flush(
        &mut chapters,
        &mut cur_rows,
        &mut term_freq,
        &mut cur_dirs,
        &mut cur_terms,
        &mut recent_terms,
        cur_start,
        cur_calls,
        cur_saved,
        &first_tool,
    );
    chapters
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(ts: f64, tool: &str, arg: &str, exit: i64, net: u64) -> UsageEntry {
        UsageEntry {
            tool: tool.into(),
            ts: Some(ts),
            exit_code: exit,
            net_saved_tokens: Some(net),
            shown: Some(5),
            result_count: 5,
            args: Some(serde_json::json!({ "target": arg, "terms": arg })),
            ..Default::default()
        }
    }

    #[test]
    fn chapters_split_on_gap_and_mem_write() {
        let a = call(100.0, "search", "alpha", 0, 100);
        let b = call(120.0, "context", "alpha", 0, 200);
        let c = call(130.0, "mem_write", "note-a", 0, 0);
        let d = call(140.0, "search", "beta", 0, 300);
        let e = call(600.0, "impact", "gamma", 0, 150);
        let ch = build_chapters(&[&a, &b, &c, &d, &e], None, &HashSet::new());
        assert_eq!(ch.len(), 3);
        assert_eq!(ch[0].calls, 3);
        assert_eq!(ch[1].calls, 1);
        assert_eq!(ch[2].calls, 1);
    }
}
