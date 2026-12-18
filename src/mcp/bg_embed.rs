//! In-process MCP background lazy-embed worker for the main git repository.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, TryLockError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::query::reuse::judge::lazy_embed::{
    populate_missing_embeddings_from_root, read_built_at, registry_stamp, EmbedPassResult,
    LazyEmbedStatus,
};
use crate::query::reuse::judge::{self, JudgeSession};

const PAUSE_POLL_INTERVAL: Duration = Duration::from_millis(50);
const RETRY_WAIT: Duration = Duration::from_millis(100);
const MAX_RETRIES: usize = 3;

struct WorkerShared {
    stop: AtomicBool,
    pause: AtomicBool,
    /// Set while `run_embed_pass` is executing so `pause_guard` waits for any
    /// in-flight `upsert_symbol_embeddings` (`BuildLock`) to finish before foreground `build`.
    pass_active: AtomicBool,
    /// Set when a tool panic could not take the judge lock without blocking; the
    /// worker drops the (possibly corrupt) session at the start of its next pass.
    reset_requested: AtomicBool,
    pending_root: Mutex<Option<PathBuf>>,
    cvar: Condvar,
    judge: Arc<Mutex<Option<JudgeSession>>>,
}

/// Cooperative pause guard for foreground `reuse --deep` and `build` calls.
pub(super) struct PauseGuard<'a> {
    shared: &'a WorkerShared,
}

impl Drop for PauseGuard<'_> {
    fn drop(&mut self) {
        // Clear `pause` while holding `pending_root` so a worker waking from
        // `cvar` cannot observe `pause == false` before the handshake finishes.
        let _pending = self
            .shared
            .pending_root
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.pause.store(false, Ordering::Release);
        self.shared.cvar.notify_all();
    }
}

/// Marks one background embed pass as in flight for as long as it lives.
///
/// `pause_guard` waits on `pass_active`, so the flag must be raised in the same
/// critical section that claims the root; otherwise a foreground `build` can
/// slip between the claim and the pass and collide on `BuildLock`.
struct PassClaim<'a> {
    shared: &'a WorkerShared,
}

impl Drop for PassClaim<'_> {
    fn drop(&mut self) {
        let _pending = self
            .shared
            .pending_root
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.pass_active.store(false, Ordering::Release);
        self.shared.cvar.notify_all();
    }
}

/// Owns the in-process background lazy-embed thread for `eg mcp`.
pub(super) struct BgEmbedWorker {
    shared: Arc<WorkerShared>,
    handle: Option<JoinHandle<()>>,
}

impl BgEmbedWorker {
    pub(super) fn new() -> Self {
        let shared = Arc::new(WorkerShared {
            stop: AtomicBool::new(false),
            pause: AtomicBool::new(false),
            pass_active: AtomicBool::new(false),
            reset_requested: AtomicBool::new(false),
            pending_root: Mutex::new(None),
            cvar: Condvar::new(),
            judge: Arc::new(Mutex::new(None)),
        });
        let worker_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("eg-bg-embed".to_string())
            .spawn(move || worker_loop(&worker_shared))
            .ok();
        Self { shared, handle }
    }

    pub(super) fn reap_idle_judge(&self) {
        let mut guard = match self.shared.judge.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        if let Some(j) = guard.as_mut() {
            j.reap_if_idle(Duration::from_secs(120));
        }
    }

    /// Drop the shared session after a tool panic. Never blocks the MCP thread:
    /// when the worker holds the lock mid-pass, it applies the reset itself.
    pub(super) fn reset_judge(&self) {
        match self.shared.judge.try_lock() {
            Ok(mut g) => *g = None,
            Err(TryLockError::Poisoned(e)) => *e.into_inner() = None,
            Err(TryLockError::WouldBlock) => {
                self.shared.reset_requested.store(true, Ordering::Release);
            }
        }
    }

    pub(super) fn should_notify_cmd(cmd: &crate::cli::Cmd) -> bool {
        !matches!(
            cmd,
            crate::cli::Cmd::Mem { .. }
                | crate::cli::Cmd::Session { .. }
                | crate::cli::Cmd::Doctor { .. }
                | crate::cli::Cmd::Usage { .. }
                | crate::cli::Cmd::Mcp { .. }
                | crate::cli::Cmd::Dashboard { .. }
        )
    }

    pub(super) fn execute_tool(
        &self,
        cmd: &crate::cli::Cmd,
        root: &Path,
        no_journal: bool,
        is_deep_reuse: bool,
    ) -> crate::service::ExecutionResult {
        let is_build = matches!(cmd, crate::cli::Cmd::Build { .. });
        let _pause = (is_deep_reuse || is_build).then(|| self.pause_guard());
        if is_deep_reuse {
            let mut guard = self.shared.judge.lock().unwrap_or_else(|e| e.into_inner());
            crate::service::execute_with_judge(
                cmd,
                Some(root),
                crate::service::Surface::Mcp,
                !no_journal,
                &mut guard,
            )
        } else {
            let mut unused = None;
            crate::service::execute_with_judge(
                cmd,
                Some(root),
                crate::service::Surface::Mcp,
                !no_journal,
                &mut unused,
            )
        }
    }

    /// Queue `root` for background embedding if `index.db` exists.
    /// `is_main_git_repo` and `judge::is_available` run on the worker thread.
    pub(super) fn notify(&self, root: &Path) {
        if self.shared.stop.load(Ordering::Acquire) || !crate::db::db_path(root).is_file() {
            return;
        }
        let mut pending = self
            .shared
            .pending_root
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *pending = Some(root.to_path_buf());
        self.shared.cvar.notify_all();
    }

    /// Cooperatively pause the background worker while foreground `--deep`/`build` runs.
    pub(super) fn pause_guard(&self) -> PauseGuard<'_> {
        begin_pause(&self.shared)
    }
}

/// Pause the worker and block until no embed pass is in flight.
fn begin_pause(shared: &WorkerShared) -> PauseGuard<'_> {
    let mut pending = shared
        .pending_root
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    shared.pause.store(true, Ordering::Release);
    shared.cvar.notify_all();
    while shared.pass_active.load(Ordering::Acquire) {
        let (guard, _) = shared
            .cvar
            .wait_timeout(pending, PAUSE_POLL_INTERVAL)
            .unwrap_or_else(|e| e.into_inner());
        pending = guard;
    }
    drop(pending);
    PauseGuard { shared }
}

impl Drop for BgEmbedWorker {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.cvar.notify_all();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Claim the next pending root and mark a pass active in one critical section.
///
/// Both `pause`/`pass_active` transitions run under `pending_root`, so a
/// foreground `pause_guard` either blocks this worker or waits for the pass it
/// just claimed. Splitting the claim from the flag was the source of a
/// foreground `build` that failed with `Locked` while an embed pass held
/// `BuildLock`.
fn claim_pending_pass(shared: &WorkerShared) -> Option<(PathBuf, PassClaim<'_>)> {
    let mut pending = shared
        .pending_root
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return None;
        }
        if shared.pause.load(Ordering::Acquire) {
            let (guard, _) = shared
                .cvar
                .wait_timeout(pending, PAUSE_POLL_INTERVAL)
                .unwrap_or_else(|e| e.into_inner());
            pending = guard;
            continue;
        }
        if let Some(root) = pending.take() {
            shared.pass_active.store(true, Ordering::Release);
            return Some((root, PassClaim { shared }));
        }
        pending = shared.cvar.wait(pending).unwrap_or_else(|e| e.into_inner());
    }
}

fn is_already_completed(
    root: &Path,
    completed_cache: &HashMap<PathBuf, (Option<String>, String)>,
) -> Option<bool> {
    if !cfg!(feature = "judge") {
        return None;
    }
    let reg = judge::registry::Registry::discover().ok()?;
    let reg_stamp = registry_stamp(&reg);
    let built_at = read_built_at(root)?;
    Some(completed_cache.get(root) == Some(&(built_at, reg_stamp)))
}

fn requeue_with_retry(
    shared: &WorkerShared,
    root: PathBuf,
    retry_counts: &mut HashMap<PathBuf, usize>,
) {
    if shared.stop.load(Ordering::Acquire) {
        return;
    }
    let retries = retry_counts.entry(root.clone()).or_insert(0);
    if *retries >= MAX_RETRIES {
        retry_counts.remove(&root);
        return;
    }
    *retries += 1;
    let mut pending = shared
        .pending_root
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if pending.is_none() {
        *pending = Some(root);
    }
    let (guard, _) = shared
        .cvar
        .wait_timeout(pending, RETRY_WAIT)
        .unwrap_or_else(|e| e.into_inner());
    drop(guard);
}

fn worker_loop(shared: &WorkerShared) {
    let mut main_repo_cache: HashMap<PathBuf, bool> = HashMap::new();
    let mut completed_cache: HashMap<PathBuf, (Option<String>, String)> = HashMap::new();
    let mut retry_counts: HashMap<PathBuf, usize> = HashMap::new();
    while let Some((root, claim)) = claim_pending_pass(shared) {
        let is_main = *main_repo_cache
            .entry(root.clone())
            .or_insert_with(|| crate::repo::is_main_git_repo(&root));
        if !is_main {
            continue;
        }
        if is_already_completed(&root, &completed_cache) != Some(false) {
            retry_counts.remove(&root);
            continue;
        }
        let started = std::time::Instant::now();
        write_status_file(&root, "running", None, 0, 0, 0.0, None, None);
        let res = run_embed_pass(shared, &root);
        drop(claim);
        let secs = started.elapsed().as_secs_f64().max(0.001);
        let rate = ((res.done as f64 / secs) * 10.0).round() / 10.0;
        let state = match res.status {
            LazyEmbedStatus::Completed => "completed",
            LazyEmbedStatus::StoppedOrPaused => "paused",
            LazyEmbedStatus::LockBusy => "lock_busy",
            LazyEmbedStatus::StaleSnapshot => "stale",
            LazyEmbedStatus::JudgeFailed => "failed",
        };
        write_status_file(
            &root,
            state,
            res.lang.as_deref(),
            res.done,
            res.total,
            rate,
            None,
            res.last_error.as_deref(),
        );
        if res.status == LazyEmbedStatus::Completed {
            // Cache a finished pass even when some symbols could not be embedded:
            // a symbol that fails once fails again, and an uncached pass would
            // re-read and re-hash every source file on each tool call. A rebuild
            // or a registry change invalidates the key.
            if let Some(built_at) = res.built_at {
                completed_cache.insert(root.clone(), (built_at, res.reg_stamp));
            }
            retry_counts.remove(&root);
        } else {
            requeue_with_retry(shared, root, &mut retry_counts);
        }
    }
}

fn run_embed_pass(shared: &WorkerShared, root: &Path) -> EmbedPassResult {
    if !judge::is_available() {
        return EmbedPassResult {
            status: LazyEmbedStatus::Completed,
            built_at: None,
            reg_stamp: String::new(),
            done: 0,
            total: 0,
            lang: None,
            last_error: None,
        };
    }
    let mut guard = shared.judge.lock().unwrap_or_else(|e| e.into_inner());
    if shared.reset_requested.swap(false, Ordering::AcqRel) {
        *guard = None;
    }
    let Ok(sess) = judge::ensure_session(&mut guard) else {
        return EmbedPassResult {
            status: LazyEmbedStatus::JudgeFailed,
            built_at: None,
            reg_stamp: String::new(),
            done: 0,
            total: 0,
            lang: None,
            last_error: Some("eg-judge unavailable".to_string()),
        };
    };
    populate_missing_embeddings_from_root(root, sess, Some(&shared.stop), Some(&shared.pause))
}

#[allow(clippy::too_many_arguments)]
fn write_status_file(
    root: &Path,
    state: &str,
    lang: Option<&str>,
    done: usize,
    total: usize,
    sym_per_sec: f64,
    device: Option<&str>,
    last_error: Option<&str>,
) {
    let updated_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let payload = serde_json::json!({
        "v": 1,
        "state": state,
        "pid": std::process::id(),
        "updated_ms": updated_ms,
        "lang": lang,
        "done": done,
        "total": total,
        "sym_per_sec": sym_per_sec,
        "device": device,
        "last_error": last_error,
    });
    crate::journal::write_embed_status(root, &payload);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

    fn poison_judge(shared: &Arc<WorkerShared>) {
        let judge = Arc::clone(&shared.judge);
        let _ = std::thread::spawn(move || {
            let _guard = judge.lock().unwrap();
            panic!("simulated judge panic");
        })
        .join();
        assert!(shared.judge.is_poisoned());
    }

    fn shared_with(pending: Option<PathBuf>) -> Arc<WorkerShared> {
        Arc::new(WorkerShared {
            stop: AtomicBool::new(false),
            pause: AtomicBool::new(false),
            pass_active: AtomicBool::new(false),
            reset_requested: AtomicBool::new(false),
            pending_root: Mutex::new(pending),
            cvar: Condvar::new(),
            judge: Arc::new(Mutex::new(None)),
        })
    }

    #[test]
    fn pause_guard_waits_for_an_in_flight_pass_claim() {
        let shared = shared_with(Some(PathBuf::from("repo")));
        let (root, claim) = claim_pending_pass(&shared).expect("claim");
        assert_eq!(root, PathBuf::from("repo"));
        assert!(
            shared.pass_active.load(Ordering::Acquire),
            "claiming a root must raise pass_active in the same critical section"
        );

        let released = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let pause = scope.spawn(|| {
                let _guard = begin_pause(&shared);
                released.store(true, Ordering::Release);
            });
            std::thread::sleep(Duration::from_millis(150));
            assert!(
                !released.load(Ordering::Acquire),
                "pause_guard returned while an embed pass was still in flight"
            );
            drop(claim);
            pause.join().unwrap();
        });
        assert!(released.load(Ordering::Acquire));
    }

    #[test]
    fn worker_recovers_cleanly_from_poisoned_judge_mutex() {
        let root = temp_root("bg-embed-poison");
        write_file(root.join("a.py"), b"def alpha(x):\n    return x + 1\n").unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let models = root.join("models");
        make_dir_all(models.join("py-6l")).unwrap();
        write_file(models.join("py-6l/model.safetensors"), b"{}").unwrap();
        write_file(
            models.join("index.json"),
            br#"{"schema":1,"languages":{"python":{"dir":"py-6l","threshold":0.52}}}"#,
        )
        .unwrap();
        let reg = judge::registry::Registry::load(&models).unwrap();

        let worker = BgEmbedWorker::new();
        poison_judge(&worker.shared);
        worker.reap_idle_judge();

        let exec = worker.execute_tool(&crate::cli::Cmd::Stats { path: None }, &root, true, true);
        assert_eq!(exec.exit_code, 0);

        poison_judge(&worker.shared);
        let mut guard = worker
            .shared
            .judge
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(JudgeSession::new(reg));
        let sess = guard.as_mut().unwrap();
        let res = populate_missing_embeddings_from_root(&root, sess, None, None);
        assert_eq!(res.status, LazyEmbedStatus::Completed);
        assert!(res.built_at.is_some());
        assert!(!res.reg_stamp.is_empty());
        drop(guard);
        poison_judge(&worker.shared);
        worker.reset_judge();
        assert!(worker
            .shared
            .judge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none());
        remove_tree(&root);
    }
}
