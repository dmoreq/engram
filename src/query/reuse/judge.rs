//! Phase 5 hardened judge: `eg reuse --judge` asks a local `eg-judge` binary
//! for verdicts via a bounded `eg-judge serve` NDJSON session.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::*;

pub mod client;
pub mod f16;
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

pub(crate) fn slice_lines(lines: &[String], start: usize, end: usize) -> Option<String> {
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

pub(super) fn apply(
    ctx: &QueryCtx<'_>,
    scope: &target::ResolvedScope,
    pool: &mut Vec<ReuseCandidate>,
    opts: &ReuseOpts,
    allowed: &HashSet<(String, String)>,
    session: &mut Option<JudgeSession>,
    freshness: &mut freshness::FreshnessReport,
) -> Result<Option<String>> {
    if !opts.judge {
        return Ok(None);
    }
    let sess = match ensure_session(session) {
        Ok(sess) => sess,
        Err(note) => return Ok(Some(format!("eg: judge unavailable: {note}"))),
    };
    let (indices, pairs, skipped_lang) = collect_judge_pairs(ctx, pool, allowed, sess.registry());
    let mut cache = crate::journal::load_judge_cache(ctx.root);
    let mut newly_cached = Vec::new();
    let mut reviewed = 0usize;
    let mut rejected = 0usize;
    let mut promoted = 0usize;
    let mut failed = 0usize;
    let mut loc = 0usize;

    if !pairs.is_empty() {
        let mut lines: Vec<Option<String>> = Vec::with_capacity(pairs.len());
        for (lang, left, right) in &pairs {
            let before = newly_cached.len();
            let (raw, is_err) =
                judge_pair_cached(sess, &cache, &mut newly_cached, lang, left, right);
            if newly_cached.len() > before {
                if let Some((k, v)) = newly_cached.last() {
                    cache.insert(k.clone(), v.clone());
                }
            }
            if is_err && raw.is_none() {
                reviewed += 1;
                failed += 1;
            }
            lines.push(raw);
        }
        let outcome = apply_verdicts(pool, &indices, &lines);
        reviewed += outcome.reviewed;
        rejected += outcome.rejected;
        promoted += outcome.promoted;
        failed += outcome.failed;
        loc += outcome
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
    }

    let d5_stats = detectors::d5::detect(ctx, scope, pool, sess, &cache, &mut newly_cached);
    crate::journal::store_judge_cache(ctx.root, &newly_cached);
    reviewed += d5_stats.verified;
    failed += d5_stats.failed;

    if pairs.is_empty() && d5_stats.candidates.is_empty() && d5_stats.verified == 0 {
        set_judge_journal(false, 0, 0, 0, 0);
        return Ok(Some(if skipped_lang > 0 {
            format!(
                "eg: judge: 0 judgeable candidates ({skipped_lang} skipped unsupported-language)"
            )
        } else {
            "eg: judge: 0 judgeable candidates".to_string()
        }));
    }

    let mut d5_pool = d5_stats.candidates;
    if !d5_pool.is_empty() {
        if opts.check_freshness {
            let d5_fresh = freshness::evaluate(ctx, scope, &mut d5_pool)?;
            freshness.merge(d5_fresh);
        }
        promoted += d5_pool
            .iter()
            .filter(|c| c.confidence.rank() >= ReuseConfidence::Medium.rank())
            .count();
        pool.extend(d5_pool);
    }

    let successes = reviewed.saturating_sub(failed);
    set_judge_journal(successes > 0, reviewed, rejected, failed, loc);
    if successes == 0 {
        return Ok(Some(
            "eg: judge unavailable: arbitration failed; static result kept".to_string(),
        ));
    }
    let mut note = format!("eg: judge: reviewed {reviewed}, rejected {rejected}");
    if promoted > 0 {
        note.push_str(&format!(", promoted {promoted}"));
    }
    if skipped_lang > 0 {
        note.push_str(&format!(", skipped {skipped_lang} unsupported-language"));
    }
    if failed > 0 {
        note.push_str(&format!(", {failed} failed"));
    }
    Ok(Some(note))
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
        if let Some((cr, left, right)) = canon_root.as_deref().and_then(|cr| {
            let l = source(
                ctx.root,
                cr,
                &mut file_cache,
                &candidate.file,
                candidate.line,
                candidate.line_end,
            )?;
            let r = source(
                ctx.root,
                cr,
                &mut file_cache,
                &candidate.canonical_file,
                candidate.canonical_line,
                candidate.canonical_line_end,
            )?;
            Some((cr, l, r))
        }) {
            let _ = cr;
            indices.push(index);
            pairs.push((lang, left, right));
        }
    }
    (indices, pairs, skipped_lang)
}

pub(super) fn is_available() -> bool {
    find_bin().is_some() && Registry::discover().is_ok()
}

pub(super) fn is_judgeable(candidate: &ReuseCandidate) -> bool {
    matches!(
        candidate.confidence,
        ReuseConfidence::Low | ReuseConfidence::Provisional | ReuseConfidence::Medium
    )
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

fn source(
    root: &Path,
    canon_root: &Path,
    file_cache: &mut HashMap<String, Option<Vec<String>>>,
    file: &str,
    start: i64,
    end: i64,
) -> Option<String> {
    slice_safe_body(root, canon_root, file_cache, file, start, end)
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
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

    #[test]
    fn find_bin_falls_back_to_cargo_bin_when_not_on_path() {
        let root = temp_root("judge-find-bin");
        let empty_path = root.join("empty-path");
        make_dir_all(&empty_path).unwrap();
        let cargo_bin = root.join(".cargo/bin/eg-judge");
        make_dir_all(cargo_bin.parent().unwrap()).unwrap();
        write_file(&cargo_bin, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&cargo_bin).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&cargo_bin, perms).unwrap();
        }

        let found = find_bin_with(None, Some(empty_path.as_os_str()), Some(root.as_os_str()));
        assert_eq!(found.as_deref(), Some(cargo_bin.as_path()));
        let found_empty_env = find_bin_with(Some(""), None, Some(root.as_os_str()));
        assert_eq!(found_empty_env.as_deref(), Some(cargo_bin.as_path()));

        remove_tree(&root);
    }

    #[cfg(unix)]
    #[test]
    fn session_stdout_over_16kib_does_not_deadlock() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("judge-child-16k");
        let script = root.join("eg-judge");
        let pad = "a".repeat(20 * 1024);
        let body = format!(
            "#!/bin/sh\nwhile IFS= read -r _; do\n  printf '{{\"decision\":\"duplicate\",\"similarity\":0.9,\"pad\":\"{pad}\"}}\\n'\ndone\n"
        );
        write_file(&script, body.as_bytes()).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let models = root.join("models");
        let py_dir = models.join("python-6l");
        make_dir_all(&py_dir).unwrap();
        write_file(py_dir.join("model.safetensors"), b"{}").unwrap();
        write_file(
            models.join("index.json"),
            br#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52}}}"#,
        )
        .unwrap();

        let mut session = JudgeSession::new(script, Registry::load(&models).unwrap());
        let SendOutcome::Ok(line) =
            session.similarity_outcome("python", "def a(): pass", "def b(): pass")
        else {
            panic!("must not deadlock on >16 KiB stdout line");
        };
        assert!(line.len() > 20 * 1024);
        remove_tree(&root);
    }
}
