//! Shared 3-pillar mapping and measured token-savings calculation used by
//! both `eg dashboard` and `eg session`.

use crate::error::ExitClass;
use crate::journal::{
    estimated_tokens_saved, UsageEntry, CACHE_READ_HIGH, CACHE_READ_LOW, PRICE_PER_TOKEN,
};

/// Unified three-pillar rollup shared by the Story TUI and `eg session`.
/// `build` and diagnostic commands map to `None` and are excluded from savings shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoryPillar {
    Graph,
    Reuse,
    Memory,
}

impl StoryPillar {
    pub const ALL: [StoryPillar; 3] = [Self::Graph, Self::Reuse, Self::Memory];

    pub fn label(self) -> &'static str {
        match self {
            Self::Graph => "Graph",
            Self::Reuse => "Reuse",
            Self::Memory => "Memory",
        }
    }
}

/// Map a journaled tool name to its unified 3-pillar bucket (matches
/// `service::session::session_pillar`):
/// `Graph` = navigation tools & `symbols`, `Reuse` = `search` & `reuse`, `Memory` = `mem_*`.
pub fn story_pillar(tool: &str) -> Option<StoryPillar> {
    match tool {
        "arch" | "callers" | "callees" | "context" | "impact" | "imports" | "symbols" => {
            Some(StoryPillar::Graph)
        }
        "search" | "reuse" => Some(StoryPillar::Reuse),
        t if t.starts_with("mem_") => Some(StoryPillar::Memory),
        _ => None,
    }
}

/// Return `(saved_tokens, is_estimated)` for a single journal entry.
/// Prefers measured `net_saved_tokens`; falls back per-line to
/// `estimated_tokens_saved` only when `net_saved_tokens` is absent.
pub(crate) fn measured_entry_saved(e: &UsageEntry) -> (usize, bool) {
    if ExitClass::of(e.exit_code) != ExitClass::Ok {
        return (0, false);
    }
    if let Some(net) = e.net_saved_tokens {
        return (net as usize, false);
    }
    let result_count = e.result_count.max(0) as usize;
    let shown = e.shown.unwrap_or(e.result_count).max(0) as usize;
    (
        estimated_tokens_saved(&e.tool, shown, result_count, 1),
        true,
    )
}

/// Cache-weighted avoided-cost dollar range `(low, high)` for `saved_tokens`.
pub fn dollars_range(saved_tokens: usize) -> (f64, f64) {
    let base = saved_tokens as f64 * PRICE_PER_TOKEN;
    (base * CACHE_READ_LOW, base * CACHE_READ_HIGH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pillar_mapping_matches_story_contract() {
        for tool in [
            "arch", "callers", "callees", "context", "impact", "imports", "symbols",
        ] {
            assert_eq!(story_pillar(tool), Some(StoryPillar::Graph), "{tool}");
        }
        assert_eq!(story_pillar("search"), Some(StoryPillar::Reuse));
        assert_eq!(story_pillar("reuse"), Some(StoryPillar::Reuse));
        assert_eq!(story_pillar("mem_query"), Some(StoryPillar::Memory));
        assert_eq!(story_pillar("mem_write"), Some(StoryPillar::Memory));
        assert_eq!(story_pillar("build"), None);
        assert_eq!(story_pillar("doctor"), None);
        assert_eq!(story_pillar("usage"), None);
    }

    #[test]
    fn measured_entry_saved_prefers_net_and_flags_fallback() {
        let measured = UsageEntry {
            tool: "search".into(),
            exit_code: 0,
            net_saved_tokens: Some(420),
            shown: Some(5),
            result_count: 5,
            ..Default::default()
        };
        assert_eq!(measured_entry_saved(&measured), (420, false));

        let fallback = UsageEntry {
            tool: "search".into(),
            exit_code: 0,
            net_saved_tokens: None,
            shown: Some(2),
            result_count: 2,
            ..Default::default()
        };
        assert_eq!(
            measured_entry_saved(&fallback),
            (estimated_tokens_saved("search", 2, 2, 1), true)
        );

        let empty = UsageEntry {
            tool: "search".into(),
            exit_code: 1,
            net_saved_tokens: Some(999),
            ..Default::default()
        };
        assert_eq!(measured_entry_saved(&empty), (0, false));
    }
}
