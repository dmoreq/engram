//! Layer 2 semantic judge: `eg reuse --deep` asks a local `eg-judge` binary
//! for verdicts via a bounded `eg-judge serve` NDJSON session.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::*;

pub mod client;
pub mod f16;
pub(crate) mod lazy_embed;
pub(crate) mod registry;
pub(crate) mod verdict;
pub(crate) mod veto;

pub use client::JudgeSession;
use client::SendOutcome;
use registry::{language_name, Registry};
use verdict::{apply_verdicts, parse_verdict};

const MAX_JUDGED: usize = 100;
/// Verdict shape a vetoed pair returns without an `eg-judge` round-trip.
const VETOED_VERDICT: &str = r#"{"decision":"distinct","similarity":0.0}"#;
pub(crate) const MIN_EMBED_LINES: usize = 5;

pub(crate) fn is_embeddable_span(start: i64, end: i64) -> bool {
    end.saturating_sub(start).saturating_add(1) >= MIN_EMBED_LINES as i64
}

pub(crate) fn slice_lines<S: std::borrow::Borrow<str>>(
    lines: &[S],
    start: usize,
    end: usize,
) -> Option<String> {
    let s = start.max(1) - 1;
    let e = end.max(s + 1).min(lines.len());
    (s < lines.len()).then(|| lines[s..e].join("\n"))
}

pub(crate) fn slice_safe_body(
    root: &Path,
    canon_root: &Path,
    file_cache: &mut HashMap<String, Option<Vec<String>>>,
    file: &str,
    start: i64,
    end: i64,
) -> Option<String> {
    if start < 1 || end < start {
        return None;
    }
    let lines = file_cache
        .entry(file.to_string())
        .or_insert_with(|| read_safe_lines(root, canon_root, file))
        .as_ref()?;
    slice_lines(lines, start as usize, end as usize)
}

pub(crate) fn ensure_session(
    session: &mut Option<JudgeSession>,
) -> std::result::Result<&mut JudgeSession, String> {
    let binary =
        find_bin().ok_or_else(|| "eg-judge binary not found; set EG_JUDGE_BIN".to_string())?;
    let registry = Registry::discover()?;
    if session
        .as_ref()
        .is_some_and(|s| s.registry().stamps_differ(&registry))
    {
        *session = None;
    }
    if session.is_none() {
        *session = Some(JudgeSession::new(binary, registry));
    }
    Ok(session.as_mut().expect("session initialized"))
}

pub(crate) fn judge_pair_cached(
    sess: &mut JudgeSession,
    cache: &HashMap<String, String>,
    newly_cached: &mut Vec<(String, String)>,
    lang: &str,
    left: &str,
    right: &str,
) -> (Option<String>, bool) {
    if veto::single_site_veto(left, right, lang) {
        return (Some(VETOED_VERDICT.to_string()), false);
    }
    let key = pair_key(sess.registry(), lang, left, right);
    if let Some(cached) = cache.get(&key) {
        return (Some(cached.clone()), false);
    }
    match sess.similarity_outcome(lang, left, right) {
        SendOutcome::Ok(raw) => {
            let valid = parse_verdict(&raw).is_some();
            if valid {
                newly_cached.push((key, raw.clone()));
            }
            (Some(raw), !valid)
        }
        SendOutcome::Oversized | SendOutcome::Failed => (None, true),
    }
}

#[derive(Default)]
struct JudgeSummary {
    reviewed: usize,
    rejected: usize,
    promoted: usize,
    failed: usize,
    loc: usize,
}

pub(super) fn apply(
    ctx: &QueryCtx<'_>,
    scope: &target::ResolvedScope,
    pool: &mut Vec<ReuseCandidate>,
    opts: &ReuseOpts,
    allowed: &HashSet<(String, String)>,
    session: &mut Option<JudgeSession>,
    freshness: &mut freshness::FreshnessReport,
) -> Result<(Option<String>, bool)> {
    if !opts.deep {
        return Ok((None, false));
    }
    let sess = match ensure_session(session) {
        Ok(sess) => sess,
        Err(note) => return Ok((Some(format!("eg: judge unavailable: {note}")), false)),
    };
    let (indices, pairs, skipped_lang) = collect_judge_pairs(ctx, pool, allowed, sess.registry());
    let mut cache = crate::journal::load_judge_cache(ctx.root);
    let mut newly_cached = Vec::new();
    let mut summary = arbitrate_pairs(sess, pool, &indices, &pairs, &mut cache, &mut newly_cached);

    lazy_embed::populate_missing_embeddings(ctx, sess);
    let d5_stats = detectors::d5::detect(ctx, scope, pool, sess, &cache, &mut newly_cached);
    crate::journal::store_judge_cache(ctx.root, &newly_cached);
    summary.reviewed += d5_stats.verified;
    summary.failed += d5_stats.failed;
    let d5_truncated = d5_stats.truncated.is_some();
    let d5_cap_note = d5_stats
        .truncated
        .map(|(shown, total)| format!("d5 capped at {shown} of {total} targets"));

    if pairs.is_empty() && d5_stats.candidates.is_empty() && d5_stats.verified == 0 {
        set_judge_journal(false, 0, 0, 0, 0);
        return Ok((
            Some(format_empty_judge_note(
                skipped_lang,
                d5_cap_note.as_deref(),
            )),
            d5_truncated,
        ));
    }
    merge_d5_candidates(
        ctx,
        scope,
        pool,
        opts.check_freshness,
        d5_stats.candidates,
        freshness,
        &mut summary,
    )?;
    Ok((
        Some(format_judge_summary(
            &summary,
            skipped_lang,
            d5_cap_note.as_deref(),
        )),
        d5_truncated,
    ))
}

fn arbitrate_pairs(
    sess: &mut JudgeSession,
    pool: &mut Vec<ReuseCandidate>,
    indices: &[usize],
    pairs: &[(String, String, String)],
    cache: &mut HashMap<String, String>,
    newly_cached: &mut Vec<(String, String)>,
) -> JudgeSummary {
    let mut summary = JudgeSummary::default();
    if pairs.is_empty() {
        return summary;
    }
    let mut lines: Vec<Option<String>> = Vec::with_capacity(pairs.len());
    for (lang, left, right) in pairs {
        let before = newly_cached.len();
        let (raw, is_err) = judge_pair_cached(sess, cache, newly_cached, lang, left, right);
        if newly_cached.len() > before {
            if let Some((k, v)) = newly_cached.last() {
                cache.insert(k.clone(), v.clone());
            }
        }
        if is_err && raw.is_none() {
            summary.reviewed += 1;
            summary.failed += 1;
        }
        lines.push(raw);
    }
    let outcome = apply_verdicts(pool, indices, &lines);
    summary.reviewed += outcome.reviewed;
    summary.rejected += outcome.rejected;
    summary.promoted += outcome.promoted;
    summary.failed += outcome.failed;
    summary.loc += outcome
        .reject_indices
        .iter()
        .filter_map(|&i| pool.get(i))
        .map(|c| (c.line_end - c.line).max(0) as usize)
        .sum::<usize>();
    let mut index = 0usize;
    pool.retain(|_| {
        let keep = !outcome.reject_indices.contains(&index);
        index += 1;
        keep
    });
    summary
}

fn merge_d5_candidates(
    ctx: &QueryCtx<'_>,
    scope: &target::ResolvedScope,
    pool: &mut Vec<ReuseCandidate>,
    check_freshness: bool,
    mut d5_pool: Vec<ReuseCandidate>,
    freshness: &mut freshness::FreshnessReport,
    summary: &mut JudgeSummary,
) -> Result<()> {
    if d5_pool.is_empty() {
        return Ok(());
    }
    if check_freshness {
        let d5_fresh = freshness::evaluate(ctx, scope, &mut d5_pool)?;
        freshness.merge(d5_fresh);
    }
    summary.promoted += d5_pool
        .iter()
        .filter(|c| c.confidence.rank() >= ReuseConfidence::Medium.rank())
        .count();
    pool.extend(d5_pool);
    Ok(())
}

fn format_empty_judge_note(skipped_lang: usize, cap_note: Option<&str>) -> String {
    let mut msg = if skipped_lang > 0 {
        format!("eg: judge: 0 judgeable candidates ({skipped_lang} skipped unsupported-language)")
    } else {
        "eg: judge: 0 judgeable candidates".to_string()
    };
    if let Some(cap) = cap_note {
        msg.push_str(&format!(" ({cap})"));
    }
    msg
}

fn format_judge_summary(
    summary: &JudgeSummary,
    skipped_lang: usize,
    cap_note: Option<&str>,
) -> String {
    let successes = summary.reviewed.saturating_sub(summary.failed);
    set_judge_journal(
        successes > 0,
        summary.reviewed,
        summary.rejected,
        summary.failed,
        summary.loc,
    );
    if successes == 0 {
        return "eg: judge unavailable: arbitration failed; static result kept".to_string();
    }
    let mut note = format!(
        "eg: judge: reviewed {}, rejected {}",
        summary.reviewed, summary.rejected
    );
    if summary.promoted > 0 {
        note.push_str(&format!(", promoted {}", summary.promoted));
    }
    if skipped_lang > 0 {
        note.push_str(&format!(", skipped {skipped_lang} unsupported-language"));
    }
    if summary.failed > 0 {
        note.push_str(&format!(", {} failed", summary.failed));
    }
    if let Some(cap) = cap_note {
        note.push_str(&format!(", {cap}"));
    }
    note
}

fn set_judge_journal(judged: bool, rev: usize, rej: usize, fail: usize, loc: usize) {
    crate::journal::set_judged(judged);
    crate::journal::set_judge_counts(crate::journal::JudgeJournalCounts {
        reviewed: rev,
        rejected: rej,
        failed: fail,
        rejected_loc: loc,
    });
}

fn collect_judge_pairs(
    ctx: &QueryCtx<'_>,
    pool: &[ReuseCandidate],
    allowed: &HashSet<(String, String)>,
    registry: &Registry,
) -> (Vec<usize>, Vec<(String, String, String)>, usize) {
    let canon_root = std::fs::canonicalize(ctx.root).ok();
    let mut file_cache: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let mut indices = Vec::new();
    let mut pairs = Vec::new();
    let mut skipped_lang = 0usize;
    for (index, candidate) in pool.iter().enumerate() {
        if pairs.len() >= MAX_JUDGED
            || !is_judgeable(candidate)
            || (!allowed.is_empty() && allowlist::is_allowed(allowed, candidate))
        {
            continue;
        }
        let Some(lang) = language_name(candidate.lang)
            .filter(|name| registry.languages.contains_key(*name))
            .map(str::to_string)
        else {
            skipped_lang += 1;
            continue;
        };
        if let Some((left, right)) = canon_root.as_deref().and_then(|cr| {
            let l = slice_safe_body(
                ctx.root,
                cr,
                &mut file_cache,
                &candidate.file,
                candidate.line,
                candidate.line_end,
            )?;
            let r = slice_safe_body(
                ctx.root,
                cr,
                &mut file_cache,
                &candidate.canonical_file,
                candidate.canonical_line,
                candidate.canonical_line_end,
            )?;
            Some((l, r))
        }) {
            indices.push(index);
            pairs.push((lang, left, right));
        }
    }
    (indices, pairs, skipped_lang)
}

pub(crate) fn is_available() -> bool {
    find_bin().is_some() && Registry::discover().is_ok()
}

pub(super) fn is_judgeable(candidate: &ReuseCandidate) -> bool {
    match candidate.detector {
        DetectorId::D2 | DetectorId::D3 => true,
        DetectorId::D1 => matches!(
            candidate.confidence,
            ReuseConfidence::Low | ReuseConfidence::Provisional | ReuseConfidence::Medium
        ),
        DetectorId::D4
        | DetectorId::D5
        | DetectorId::DAst
        | DetectorId::YagniOrphan
        | DetectorId::YagniSingleImpl => false,
    }
}

pub(crate) fn find_bin() -> Option<PathBuf> {
    find_bin_with(
        std::env::var("EG_JUDGE_BIN").ok().as_deref(),
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_bin_with(
    bin_env: Option<&str>,
    path_env: Option<&std::ffi::OsStr>,
    home_env: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if let Some(value) = bin_env.filter(|v| !v.is_empty()) {
        let path = PathBuf::from(value);
        return (path.is_absolute() && is_executable_file(&path)).then_some(path);
    }
    if let Some(paths) = path_env {
        if let Some(found) = std::env::split_paths(paths)
            .map(|dir| dir.join("eg-judge"))
            .find(|candidate| is_executable_file(candidate))
        {
            return Some(found);
        }
    }
    let cargo_bin = PathBuf::from(home_env?)
        .join(".cargo")
        .join("bin")
        .join("eg-judge");
    is_executable_file(&cargo_bin).then_some(cargo_bin)
}

/// Cache key for one judged pair: the two texts plus the language's model_stamp,
/// so updating index.json thresholds/max_len or weights re-judges stale pairs.
pub(crate) fn pair_key(registry: &Registry, language: &str, left: &str, right: &str) -> String {
    let stamp = registry
        .languages
        .get(language)
        .map(|spec| spec.model_stamp.as_str())
        .unwrap_or("");
    let mut buf = Vec::with_capacity(left.len() + right.len() + stamp.len() + 16);
    buf.extend_from_slice(stamp.as_bytes());
    buf.push(0x1f);
    buf.extend_from_slice(left.as_bytes());
    buf.push(0x1f);
    buf.extend_from_slice(right.as_bytes());
    format!("{:016x}", crate::hash::fnv1a64(&buf))
}

pub(crate) fn read_safe_lines(root: &Path, canon_root: &Path, file: &str) -> Option<Vec<String>> {
    if !crate::query::staleness::safe_index_path(file) {
        return None;
    }
    let abs = root.join(file);
    let meta = std::fs::symlink_metadata(&abs).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > crate::walk::MAX_FILE_SIZE {
        return None;
    }
    let canon = std::fs::canonicalize(&abs).ok()?;
    if !canon.starts_with(canon_root) {
        return None;
    }
    let bytes = crate::walk::read_bounded(&canon).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some(text.lines().map(str::to_string).collect())
}

#[cfg(test)]
mod tests;
