//! Phase 5 hardened judge: `eg reuse --judge` asks a local `eg-judge` binary
//! for a verdict on gray-zone candidates via one bounded NDJSON child batch.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

mod verdict;

use verdict::{apply_verdicts, parse_verdict};

const MAX_JUDGED: usize = 40;
const TIMEOUT: Duration = Duration::from_millis(20_000);
const MAX_INPUT: usize = 256 * 1024;
const MAX_OUTPUT: usize = 256 * 1024;

struct Setup {
    binary: PathBuf,
    model: PathBuf,
    recipe: Option<PathBuf>,
    home: Option<String>,
}

pub(super) fn apply(
    ctx: &QueryCtx<'_>,
    pool: &mut Vec<ReuseCandidate>,
    enabled: bool,
    allowed: &HashSet<(String, String)>,
) -> Option<String> {
    if !enabled {
        return None;
    }
    let setup = match detect_setup() {
        Ok(setup) => setup,
        Err(note) => return Some(format!("eg: judge unavailable: {note}")),
    };
    let (indices, pairs) = collect_judge_pairs(ctx, pool, allowed);
    if pairs.is_empty() {
        set_judge_journal(false, 0, 0, 0, 0);
        return Some("eg: judge: 0 judgeable candidates".to_string());
    }
    // One model round-trip per unique text pair: reuse a cached verdict when
    // the pair (and the checkpoint) is unchanged, judge only the rest.
    let keys: Vec<String> = pairs
        .iter()
        .map(|(left, right)| pair_key(&setup, left, right))
        .collect();
    let cache = crate::journal::load_judge_cache(ctx.root);
    let mut lines: Vec<Option<String>> = vec![None; pairs.len()];
    for (position, key) in keys.iter().enumerate() {
        if let Some(verdict) = cache.get(key) {
            lines[position] = Some(verdict.clone());
        }
    }
    let pending: Vec<usize> = (0..pairs.len()).filter(|&i| lines[i].is_none()).collect();
    let mut judged_now: Vec<(String, String)> = Vec::new();
    if !pending.is_empty() {
        let fresh: Vec<(String, String)> = pending.iter().map(|&i| pairs[i].clone()).collect();
        match build_payload(&fresh) {
            Some((payload, fitted)) => {
                let child = run_child_batch(&setup, &payload);
                for (slot, &pair_index) in pending.iter().take(fitted).enumerate() {
                    let Some(raw) = child.as_ref().and_then(|rows| rows.get(slot)) else {
                        break;
                    };
                    if parse_verdict(raw).is_some() {
                        lines[pair_index] = Some(raw.clone());
                        judged_now.push((keys[pair_index].clone(), raw.clone()));
                    }
                }
            }
            None if lines.iter().all(Option::is_none) => {
                set_judge_journal(false, 1, 0, 1, 0);
                return Some(
                    "eg: judge unavailable: judge payload exceeds the cap; static result kept"
                        .to_string(),
                );
            }
            None => {}
        }
    }
    crate::journal::store_judge_cache(ctx.root, &judged_now);
    let outcome = apply_verdicts(pool, &indices, &lines);
    let successes = outcome.reviewed.saturating_sub(outcome.failed);
    let loc = outcome
        .reject_indices
        .iter()
        .filter_map(|&i| pool.get(i))
        .map(|c| (c.line_end - c.line).max(0) as usize)
        .sum();
    set_judge_journal(
        successes > 0,
        outcome.reviewed,
        outcome.rejected,
        outcome.failed,
        loc,
    );
    if successes == 0 {
        return Some("eg: judge unavailable: arbitration failed; static result kept".to_string());
    }
    let mut index = 0usize;
    pool.retain(|_| {
        let keep = !outcome.reject_indices.contains(&index);
        index += 1;
        keep
    });
    let mut note = format!(
        "eg: judge: reviewed {}, rejected {}",
        outcome.reviewed, outcome.rejected
    );
    if outcome.promoted > 0 {
        note.push_str(&format!(", promoted {}", outcome.promoted));
    }
    if outcome.failed > 0 {
        note.push_str(&format!(", {} failed", outcome.failed));
    }
    Some(note)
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
) -> (Vec<usize>, Vec<(String, String)>) {
    let canon_root = std::fs::canonicalize(ctx.root).ok();
    let mut file_cache: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let mut indices = Vec::new();
    let mut pairs = Vec::new();
    for (index, candidate) in pool.iter().enumerate() {
        if pairs.len() >= MAX_JUDGED
            || !is_judgeable(candidate)
            || (!allowed.is_empty() && allowlist::is_allowed(allowed, candidate))
        {
            continue;
        }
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
            pairs.push((left, right));
        }
    }
    (indices, pairs)
}

pub(super) fn is_available() -> bool {
    find_bin().is_some() && resolve_model_dir().is_ok()
}

pub(super) fn is_judgeable(candidate: &ReuseCandidate) -> bool {
    if candidate.confidence == ReuseConfidence::High {
        return false;
    }
    matches!(
        candidate.confidence,
        ReuseConfidence::Low | ReuseConfidence::Provisional
    ) || candidate.detector == DetectorId::D3
}

fn find_bin() -> Option<PathBuf> {
    find_bin_with(
        std::env::var("EG_JUDGE_BIN").ok().as_deref(),
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

fn find_bin_with(
    bin_env: Option<&str>,
    path_env: Option<&std::ffi::OsStr>,
    home_env: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if let Some(value) = bin_env.filter(|v| !v.is_empty()) {
        let path = PathBuf::from(value);
        return path.is_file().then_some(path);
    }
    if let Some(paths) = path_env {
        if let Some(found) = std::env::split_paths(paths)
            .map(|dir| dir.join("eg-judge"))
            .find(|candidate| candidate.is_file())
        {
            return Some(found);
        }
    }
    let cargo_bin = PathBuf::from(home_env?)
        .join(".cargo")
        .join("bin")
        .join("eg-judge");
    cargo_bin.is_file().then_some(cargo_bin)
}

fn resolve_model_dir() -> std::result::Result<PathBuf, String> {
    let model = match std::env::var("EG_JUDGE_MODEL") {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            let home = std::env::var("HOME")
                .map_err(|_| "HOME is unset; set EG_JUDGE_MODEL".to_string())?;
            PathBuf::from(home)
                .join(".engram")
                .join("judge")
                .join("model")
        }
    };
    if !model.join("lazy.json").is_file() {
        return Err(format!(
            "no checkpoint at {}; set EG_JUDGE_MODEL",
            model.display()
        ));
    }
    Ok(model)
}

fn detect_setup() -> std::result::Result<Setup, String> {
    let binary =
        find_bin().ok_or_else(|| "eg-judge binary not found; set EG_JUDGE_BIN".to_string())?;
    let model = resolve_model_dir()?;
    let recipe = model
        .join("recipe.json")
        .is_file()
        .then(|| model.join("recipe.json"));
    Ok(Setup {
        binary,
        model,
        recipe,
        home: std::env::var("HOME").ok(),
    })
}

fn build_payload(pairs: &[(String, String)]) -> Option<(Vec<u8>, usize)> {
    let mut payload = Vec::new();
    let mut count = 0usize;
    for (left, right) in pairs {
        let mut line = Vec::new();
        serde_json::to_writer(
            &mut line,
            &serde_json::json!({"text_a": left, "text_b": right}),
        )
        .ok()?;
        line.push(b'\n');
        if payload.len() + line.len() > MAX_INPUT {
            break;
        }
        payload.extend_from_slice(&line);
        count += 1;
    }
    (count > 0).then_some((payload, count))
}

fn run_child_batch(setup: &Setup, payload: &[u8]) -> Option<Vec<String>> {
    let mut command = Command::new(&setup.binary);
    command.env_clear();
    if let Some(home) = &setup.home {
        command.env("HOME", home);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .args(["similarity", "--dtype", "f16", "--stdin", "--model"])
        .arg(&setup.model);
    if let Some(recipe) = &setup.recipe {
        command.arg("--recipe").arg(recipe);
    }
    let raw = run_bounded(command, payload)?;
    Some(
        raw.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

#[cfg(unix)]
fn kill_group(child: &Child) {
    let _ = Command::new("kill")
        .args(["-KILL", &format!("-{}", child.id())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(unix))]
fn kill_group(_child: &Child) {}

fn teardown(child: &mut Child, writer: Option<std::thread::JoinHandle<()>>) {
    kill_group(child);
    let _ = child.kill();
    let _ = child.wait();
    if let Some(w) = writer {
        let _ = w.join();
    }
}

fn run_bounded(mut command: Command, payload: &[u8]) -> Option<String> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let Some(mut stdin) = child.stdin.take() else {
        teardown(&mut child, None);
        return None;
    };
    let owned = payload.to_vec();
    let writer = Some(std::thread::spawn(move || {
        let _ = stdin.write_all(&owned);
    }));
    let Some(stdout) = child.stdout.take() else {
        teardown(&mut child, writer);
        return None;
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut raw = String::new();
        let result = stdout
            .take((MAX_OUTPUT + 1) as u64)
            .read_to_string(&mut raw)
            .ok()
            .map(|_| raw);
        let _ = tx.send(result);
    });

    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                teardown(&mut child, writer);
                return None;
            }
        }
    }
    if let Some(w) = writer {
        let _ = w.join();
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    let raw = match rx.recv_timeout(remaining.max(Duration::from_millis(50))) {
        Ok(Some(raw)) => raw,
        _ => {
            kill_group(&child);
            return None;
        }
    };
    (raw.len() <= MAX_OUTPUT).then_some(raw)
}

/// Cache key for one judged pair: the two texts plus the checkpoint identity,
/// so replacing the model at the same path re-judges instead of reusing stale
/// verdicts.
fn pair_key(setup: &Setup, left: &str, right: &str) -> String {
    let stamp = std::fs::metadata(setup.model.join("lazy.json"))
        .map(|meta| format!("{}-{:?}", meta.len(), meta.modified().ok()))
        .unwrap_or_default();
    let mut buf = Vec::with_capacity(left.len() + right.len() + 64);
    buf.extend_from_slice(setup.model.to_string_lossy().as_bytes());
    buf.push(0x1f);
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
    let lines = file_cache
        .entry(file.to_string())
        .or_insert_with(|| read_safe_lines(root, canon_root, file))
        .as_ref()?;
    let start = start.max(1) as usize - 1;
    let end = end.max(start as i64 + 1) as usize;
    (start < lines.len()).then(|| lines[start..end.min(lines.len())].join("\n"))
}

fn read_safe_lines(root: &Path, canon_root: &Path, file: &str) -> Option<Vec<String>> {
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
    Some(
        std::fs::read_to_string(&canon)
            .ok()?
            .lines()
            .map(str::to_string)
            .collect(),
    )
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

        let found = find_bin_with(None, Some(empty_path.as_os_str()), Some(root.as_os_str()));
        assert_eq!(found.as_deref(), Some(cargo_bin.as_path()));
        let found_empty_env = find_bin_with(Some(""), None, Some(root.as_os_str()));
        assert_eq!(found_empty_env.as_deref(), Some(cargo_bin.as_path()));

        remove_tree(&root);
    }

    #[cfg(unix)]
    #[test]
    fn child_stdout_over_16kib_does_not_deadlock() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("judge-child-16k");
        let script = root.join("eg-judge");
        let body = b"#!/bin/sh\nwhile IFS= read -r _; do :; done\ni=0\nwhile [ $i -lt 700 ]; do\n  printf '{\"decision\":\"duplicate\",\"probability\":0.9,\"pad\":\"abcdefghijklmnopqrstuvwxyz0123456789\"}\\n'\n  i=$((i + 1))\ndone\n";
        write_file(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let setup = Setup {
            binary: script,
            model: PathBuf::from("model"),
            recipe: None,
            home: std::env::var("HOME").ok(),
        };
        let lines = run_child_batch(&setup, b"{}\n").expect("must not deadlock on >16 KiB stdout");
        assert_eq!(lines.len(), 700);
        remove_tree(&root);
    }
}
