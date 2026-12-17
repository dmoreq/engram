//! Anti-reinvention detection engine (D1-D4).
//! Referencing RepoReuse (arXiv:2609.35357) and codebase-minimalism.
//! Deterministic structural duplicate detectors.

mod allowlist;
mod ast_veto;
mod corpus;
mod detectors;
mod finalize;
mod freshness;
mod guards;
mod index;
pub mod judge;
mod target;
mod tokens;
mod types;
mod yagni;

use std::cell::Cell;
use std::collections::HashSet;

use rusqlite::Connection;

use crate::error::{EgError, Result};
pub(crate) use crate::query::sanitize;
use crate::query::QueryCtx;

use corpus::{load_callees, load_symbols, precompute_d1_callee_ids, select_targets};
use detectors::{Corpus, DETECTORS};
use index::CorpusIndex;

pub(crate) use detectors::is_raw_client;
pub use detectors::DetectorId;
pub(crate) use guards::{language_family_for, LangFamily};
use tokens::{build_name_stoplist, build_stoplist};
pub(crate) use types::ReuseOpts;
pub use types::{ReasonCode, ReuseConfidence, ReuseCounts, ReuseRunArgs};

/// Analysis output before confidence filtering and display truncation.
pub(super) struct ReuseReport {
    pub(super) pool: Vec<ReuseCandidate>,
    pub(super) counts: ReuseCounts,
    pub(super) freshness: freshness::FreshnessReport,
    pub(super) path_matches: usize,
    pub(super) stderr: String,
}

#[derive(Debug, Clone)]
pub struct ReuseCandidate {
    pub detector: DetectorId,
    pub symbol: String,
    pub file: String,
    pub line: i64,
    pub line_end: i64,
    pub canonical: String,
    pub canonical_file: String,
    pub canonical_line: i64,
    pub canonical_line_end: i64,
    pub canonical_callers: i64,
    pub overlap_pct: Option<u64>,
    pub shared_items: Vec<String>,
    pub raw_client: Option<String>,
    pub confidence: ReuseConfidence,
    pub reasons: Vec<ReasonCode>,
    pub lang: LangFamily,
    pub judge_similarity: Option<f32>,
}

impl ReuseCandidate {
    pub fn hint_line(&self) -> String {
        // The caller tail every detector renders the same way.
        let tail = format!(
            "([callers={}] in {}:{})",
            self.canonical_callers,
            sanitize(&self.canonical_file),
            self.canonical_line
        );
        let symbol = sanitize(&self.symbol);
        let canonical = sanitize(&self.canonical);
        match self.detector {
            // D1/D2 share the overlap template and differ only in the noun.
            DetectorId::D1 | DetectorId::D2 => format!(
                "symbol '{}' shares {}% {} with existing '{}' {}",
                symbol,
                self.overlap_pct.unwrap_or(0),
                if self.detector == DetectorId::D1 {
                    "callee footprint"
                } else {
                    "interface token overlap"
                },
                canonical,
                tail
            ),
            DetectorId::D3 => format!(
                "symbol '{}' bypasses canonical client '{}' to call raw external client {} {}",
                symbol,
                canonical,
                sanitize(self.raw_client.as_deref().unwrap_or("unknown")),
                tail
            ),
            DetectorId::D4 => format!(
                "symbol '{}' is a pass-through wrapper around existing '{}' {}",
                symbol, canonical, tail
            ),
            DetectorId::D5 => format!(
                "symbol '{}' is semantically similar to existing '{}' {}",
                symbol, canonical, tail
            ),
            DetectorId::DAst => format!(
                "symbol '{}' shares {}% AST structure with existing '{}' {}",
                symbol,
                self.overlap_pct.unwrap_or(0),
                canonical,
                tail
            ),
            DetectorId::YagniOrphan => format!(
                "symbol '{}' is a newly added 0-caller helper (in {}:{})",
                symbol,
                sanitize(&self.file),
                self.line
            ),
            DetectorId::YagniSingleImpl => format!(
                "symbol '{}' is a newly added trait/interface with <=1 implementation (in {}:{})",
                symbol,
                sanitize(&self.file),
                self.line
            ),
        }
    }

    pub fn format_text(&self, explain: bool) -> String {
        let mut line = format!(
            "{} [confidence={}]",
            self.hint_line(),
            self.confidence.as_str()
        );
        if explain {
            let mut reasons: Vec<&str> = self.reasons.iter().map(|r| r.as_str()).collect();
            reasons.sort_unstable();
            line.push_str(&format!(
                " detector={}; reasons=[{}]",
                self.detector.as_str(),
                reasons.join(",")
            ));
            if let Some(sim) = self.judge_similarity {
                line.push_str(&format!("; judge_sim={sim:.3}"));
            }
        }
        if !self.shared_items.is_empty() {
            let label = match self.detector {
                DetectorId::D1 => "shared callees",
                DetectorId::D2 => "shared tokens",
                DetectorId::D3 => "client bypass",
                DetectorId::D4
                | DetectorId::D5
                | DetectorId::DAst
                | DetectorId::YagniOrphan
                | DetectorId::YagniSingleImpl => "details",
            };
            let items: Vec<String> = self
                .shared_items
                .iter()
                .map(|item| sanitize(item))
                .collect();
            line.push_str(&format!("\n  {}: [{}]", label, items.join(", ")));
        }
        line
    }
    /// Ordering rank used by the CLI and dashboard lists. D3/D4 carry no
    /// measured overlap, but they keep the historical rank (90/100) so the
    /// default `--limit` still surfaces wrappers; only the displayed metric
    /// was removed.
    fn sort_rank(&self) -> u64 {
        self.overlap_pct.unwrap_or(match self.detector {
            DetectorId::D3 => 90,
            DetectorId::D4 => 100,
            DetectorId::DAst => 85,
            DetectorId::YagniOrphan | DetectorId::YagniSingleImpl => 80,
            DetectorId::D5 => self
                .judge_similarity
                .map(|s| (s * 100.0).round() as u64)
                .unwrap_or(0),
            DetectorId::D1 | DetectorId::D2 => 0,
        })
    }
}

/// Detect up to 3 non-failing advisory lines for modified symbols during incremental build.
pub fn detect_hints(ctx: &QueryCtx<'_>, new_names: &HashSet<String>) -> Result<Vec<String>> {
    if new_names.is_empty() {
        return Ok(Vec::new());
    }
    let opts = ReuseOpts::for_hints();
    let scope = target::ResolvedScope {
        paths: Vec::new(),
        symbols: new_names.clone(),
        files: Vec::new(),
        path_matches: 0,
    };
    let mut session = None;
    let report = analyze_corpus_with(ctx, &opts, &scope, &mut session)?;
    Ok(report
        .pool
        .iter()
        .take(opts.limit)
        .map(|c| format!("eg: reuse-hint: {}", c.hint_line()))
        .collect())
}

pub(crate) use finalize::reuse_hints_for_paths;

pub(crate) fn load_allowlist(ctx: &QueryCtx<'_>) -> HashSet<(String, String)> {
    allowlist::load(ctx)
}
pub(crate) fn is_allowlisted(pairs: &HashSet<(String, String)>, c: &ReuseCandidate) -> bool {
    allowlist::is_allowed(pairs, c)
}

/// Run `eg reuse` across the whole repository or specified paths.
pub fn run_reuse(ctx: &QueryCtx<'_>, args: ReuseRunArgs) -> Result<crate::query::LineQuery> {
    let mut session = None;
    run_reuse_with_session(ctx, args, &mut session)
}

/// Run `eg reuse` reusing a caller-owned `JudgeSession` (used by `eg mcp`).
pub fn run_reuse_with_session(
    ctx: &QueryCtx<'_>,
    args: ReuseRunArgs,
    session: &mut Option<judge::JudgeSession>,
) -> Result<crate::query::LineQuery> {
    let opts = ReuseOpts::from_run_args(args)?;
    if opts.paths.is_empty() && !opts.all {
        let diff = yagni::resolve_diff_scope(ctx)?;
        if diff.scope.files.is_empty() {
            if !diff.unindexed_sources.is_empty() && crate::autobuild::enabled() {
                return Err(EgError::NoResults(format!(
                    "path '{}' not indexed",
                    diff.unindexed_sources[0]
                )));
            }
            crate::journal::set_mode("scan");
            crate::journal::set_reuse_counts(crate::journal::ReuseJournalCounts::default());
            return Ok(crate::query::LineQuery::new(
                Vec::new(),
                "eg: no changed indexed files in git diff; pass --all to scan the entire repository\n"
                    .to_string(),
                0,
            ));
        }
        let report = analyze_corpus_with_diff(ctx, &opts, &diff.scope, Some(&diff), session)?;
        return finalize::finalize(ctx, report, &opts);
    }
    let scope = target::resolve_scope(ctx, &opts.paths)?;
    let mut diff = if !opts.paths.is_empty() && !opts.all {
        yagni::resolve_diff_scope_for_files(ctx, &scope.files)?
    } else {
        None
    };
    if let Some(ref mut d) = diff {
        if !scope.symbols.is_empty() {
            d.scope.symbols = scope.symbols.clone();
        }
    }
    let report = analyze_corpus_with_diff(ctx, &opts, &scope, diff.as_ref(), session)?;
    finalize::finalize(ctx, report, &opts)
}

fn filter_allowlisted(
    pool: &mut Vec<ReuseCandidate>,
    allowed: &HashSet<(String, String)>,
    show_suppressed: bool,
) -> usize {
    if allowed.is_empty() {
        return 0;
    }
    if show_suppressed {
        return pool
            .iter()
            .filter(|c| allowlist::is_allowed(allowed, c))
            .count();
    }
    let mut suppressed = 0usize;
    pool.retain(|candidate| {
        if allowlist::is_allowed(allowed, candidate) {
            suppressed += 1;
            false
        } else {
            true
        }
    });
    suppressed
}

/// Analysis entry point: load the corpus, run guards/detectors, and attach
/// per-pair freshness. Display truncation belongs to `finalize`.
pub(super) fn analyze_corpus_with(
    ctx: &QueryCtx<'_>,
    opts: &ReuseOpts,
    scope: &target::ResolvedScope,
    session: &mut Option<judge::JudgeSession>,
) -> Result<ReuseReport> {
    analyze_corpus_with_diff(ctx, opts, scope, None, session)
}

pub(super) fn analyze_corpus_with_diff(
    ctx: &QueryCtx<'_>,
    opts: &ReuseOpts,
    scope: &target::ResolvedScope,
    diff: Option<&yagni::DiffScope>,
    session: &mut Option<judge::JudgeSession>,
) -> Result<ReuseReport> {
    let (mut pool, _total, guarded_out) = analyze_corpus(
        ctx.root,
        ctx.conn,
        scope.path_filter(),
        scope.target_names(),
        crate::query::MAX_LIMIT,
    )?;
    if let Some(d) = diff {
        yagni::collect_yagni_diff_candidates_into(ctx, &mut pool, d)?;
    }
    let allowed = if pool.is_empty() && !opts.deep {
        HashSet::new()
    } else {
        allowlist::load(ctx)
    };
    // Evaluate freshness before judge::apply so stale/unknown canonicals are
    // demoted and never promoted by a semantic duplicate verdict.
    let mut freshness = if opts.check_freshness {
        freshness::evaluate(ctx, scope, &mut pool)?
    } else {
        freshness::FreshnessReport::default()
    };
    // Judge BEFORE allowlist filtering and the confidence gate so D5 semantic
    // clones are arbitrated, freshness-checked, and suppressed uniformly.
    let (judge_note, d5_truncated) = judge::apply(
        ctx,
        scope,
        &mut pool,
        opts,
        &allowed,
        session,
        &mut freshness,
    )?;
    let suppressed = filter_allowlisted(&mut pool, &allowed, opts.show_suppressed);
    let below_threshold = pool
        .iter()
        .filter(|c| c.confidence.rank() < opts.min_confidence.rank())
        .count();
    pool.retain(|c| c.confidence.rank() >= opts.min_confidence.rank());
    let total = pool.len() + below_threshold;
    let counts = ReuseCounts {
        guarded_out,
        below_threshold,
        total,
        suppressed,
        truncated: d5_truncated,
        ..ReuseCounts::default()
    };
    Ok(ReuseReport {
        pool,
        counts,
        freshness,
        path_matches: scope.path_matches,
        stderr: judge_note.map(|n| format!("{n}\n")).unwrap_or_default(),
    })
}

pub(crate) fn analyze_corpus(
    root: &std::path::Path,
    conn: &Connection,
    path_filter: Option<&[String]>,
    target_names: Option<&HashSet<String>>,
    limit: usize,
) -> Result<(Vec<ReuseCandidate>, usize, usize)> {
    let mut symbols = load_symbols(conn)?;
    if symbols.len() < 2 {
        return Ok((Vec::new(), 0, 0));
    }

    let target_ids: Vec<i64> = select_targets(&symbols, path_filter, target_names)
        .into_iter()
        .map(|s| s.id)
        .collect();
    if target_ids.is_empty() {
        return Ok((Vec::new(), 0, 0));
    }

    let df_all_excl = load_callees(conn, &mut symbols)?;
    let stopset = build_stoplist(&symbols);
    let name_stopset = build_name_stoplist(&symbols);
    for sym in symbols.values_mut() {
        // `all_callees` stays unfiltered: D4 needs the true distinct-callee
        // count, and a stoplisted constructor must still disqualify a
        // pass-through wrapper.
        sym.resolved_callees
            .retain(|c| !stopset.contains(c.as_str()));
        sym.name_tokens
            .retain(|token| !name_stopset.contains(token));
    }
    precompute_d1_callee_ids(&mut symbols);

    let mut targets: Vec<&corpus::SymbolData> = target_ids
        .into_iter()
        .filter_map(|id| symbols.get(&id))
        .collect();
    // Duplicate qualnames across files race for the same deduped pair; sort by
    // the full identity so the surviving target (and its freshness) is stable.
    targets.sort_by(|a, b| {
        a.qualname
            .cmp(&b.qualname)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line_start.cmp(&b.line_start))
    });
    let index = CorpusIndex::build(&symbols);
    let corpus = Corpus {
        root,
        symbols: &symbols,
        index: &index,
        df_all_excl: &df_all_excl,
        guarded_out: Cell::new(0),
        scoped: path_filter.is_some() || target_names.is_some(),
        veto_cache: ast_veto::VetoCache::default(),
    };
    let mut candidates = Vec::new();
    let mut seen_pairs: HashSet<String> = HashSet::new();

    for target in &targets {
        // Every detector weighs in; the strongest confidence wins. A first-hit
        // break silently hid a stronger verdict from a later detector whenever
        // an earlier one matched.
        let mut best: Option<ReuseCandidate> = None;
        for detect in DETECTORS {
            if let Some(c) = detect(target, &corpus) {
                best = Some(match best {
                    None => c,
                    Some(previous) if previous.confidence.rank() >= c.confidence.rank() => previous,
                    _ => c,
                });
            }
        }
        if let Some(c) = best {
            accept_candidate(c, &mut seen_pairs, &mut candidates);
        }
    }

    sort_candidates(&mut candidates);
    let total = candidates.len();
    let guarded_out = corpus.guarded_out.get();
    candidates.truncate(limit);
    Ok((candidates, total, guarded_out))
}

pub(super) fn sort_candidates(pool: &mut [ReuseCandidate]) {
    pool.sort_by(|a, b| {
        b.confidence
            .rank()
            .cmp(&a.confidence.rank())
            .then_with(|| b.sort_rank().cmp(&a.sort_rank()))
            .then_with(|| b.canonical_callers.cmp(&a.canonical_callers))
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.canonical.cmp(&b.canonical))
            .then_with(|| a.canonical_file.cmp(&b.canonical_file))
            .then_with(|| a.canonical_line.cmp(&b.canonical_line))
    });
}

/// Dedup the (symbol, canonical) pair and push. A repeated pair is dropped;
/// the target keeps its highest-confidence detector verdict.
fn accept_candidate(
    candidate: ReuseCandidate,
    seen_pairs: &mut HashSet<String>,
    out: &mut Vec<ReuseCandidate>,
) {
    // Ordered key: a scoped scan can reach the same pair from either side.
    // Qualnames only, so duplicate definitions of one qualname stay collapsed.
    let mut ends = [candidate.symbol.clone(), candidate.canonical.clone()];
    ends.sort();
    let key = format!("{}|{}", ends[0], ends[1]);
    if seen_pairs.insert(key) {
        out.push(candidate);
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize;

    #[test]
    fn sanitize_escapes_backslash_before_named_controls() {
        assert_eq!(sanitize(r"a\b"), r"a\\b");
        assert_eq!(sanitize("a\nb\tc"), r"a\nb\tc");
        assert_eq!(sanitize("a\u{1b}b\u{7f}"), r"a\x1bb\x7f");
        assert_eq!(sanitize("a\u{202e}b"), r"a\u{202e}b");
    }
}
