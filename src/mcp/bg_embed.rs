//! In-process MCP background lazy-embed worker for the main git repository.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::query::reuse::judge::lazy_embed::{
    populate_missing_embeddings_with_control, LazyEmbedStatus,
};
use crate::query::reuse::judge::{self, JudgeSession};
use crate::query::QueryCtx;

const PAUSE_POLL_INTERVAL: Duration = Duration::from_millis(50);

struct WorkerShared {
    stop: AtomicBool,
    pause: AtomicBool,
    pending_root: Mutex<Option<PathBuf>>,
    cvar: Condvar,
    judge: Arc<Mutex<Option<JudgeSession>>>,
}

/// Cooperative pause guard for foreground `reuse --deep` calls.
pub(super) struct PauseGuard<'a> {
    shared: &'a WorkerShared,
}

impl Drop for PauseGuard<'_> {
    fn drop(&mut self) {
        self.shared.pause.store(false, Ordering::Release);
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
        if let Ok(mut guard) = self.shared.judge.try_lock() {
            if let Some(j) = guard.as_mut() {
                j.reap_if_idle(Duration::from_secs(120));
            }
        }
    }

    pub(super) fn reset_judge(&self) {
        if let Ok(mut guard) = self.shared.judge.lock() {
            *guard = None;
        }
    }

    pub(super) fn execute_tool(
        &self,
        cmd: &crate::cli::Cmd,
        root: &Path,
        no_journal: bool,
        is_deep_reuse: bool,
    ) -> crate::service::ExecutionResult {
        if is_deep_reuse {
            let _pause = self.pause_guard();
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
        if let Ok(mut pending) = self.shared.pending_root.lock() {
            *pending = Some(root.to_path_buf());
            self.shared.cvar.notify_all();
        }
    }

    /// Cooperatively pause the background worker while foreground `--deep` runs.
    pub(super) fn pause_guard(&self) -> PauseGuard<'_> {
        self.shared.pause.store(true, Ordering::Release);
        self.shared.cvar.notify_all();
        PauseGuard {
            shared: &self.shared,
        }
    }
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

fn worker_loop(shared: &WorkerShared) {
    let mut main_repo_cache: std::collections::HashMap<PathBuf, bool> =
        std::collections::HashMap::new();
    loop {
        let root = {
            let Ok(mut pending) = shared.pending_root.lock() else {
                return;
            };
            loop {
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                if shared.pause.load(Ordering::Acquire) {
                    let (guard, _) = shared
                        .cvar
                        .wait_timeout(pending, PAUSE_POLL_INTERVAL)
                        .unwrap_or_else(|e| e.into_inner());
                    pending = guard;
                    continue;
                }
                if let Some(r) = pending.take() {
                    break r;
                }
                pending = shared.cvar.wait(pending).unwrap_or_else(|e| e.into_inner());
            }
        };

        let is_main = *main_repo_cache
            .entry(root.clone())
            .or_insert_with(|| crate::repo::is_main_git_repo(&root));
        if !is_main {
            continue;
        }
        let status = run_embed_pass(shared, &root);
        if status == LazyEmbedStatus::StoppedOrPaused && !shared.stop.load(Ordering::Acquire) {
            if let Ok(mut pending) = shared.pending_root.lock() {
                if pending.is_none() {
                    *pending = Some(root);
                }
            }
        }
    }
}

fn run_embed_pass(shared: &WorkerShared, root: &Path) -> LazyEmbedStatus {
    if !judge::is_available() {
        return LazyEmbedStatus::Completed;
    }
    let Ok(conn) = crate::db::open_for_query(root) else {
        return LazyEmbedStatus::Completed;
    };
    let Ok(mut guard) = shared.judge.lock() else {
        return LazyEmbedStatus::Completed;
    };
    let Ok(sess) = judge::ensure_session(&mut guard) else {
        return LazyEmbedStatus::Completed;
    };
    let ctx = QueryCtx { conn: &conn, root };
    populate_missing_embeddings_with_control(&ctx, sess, Some(&shared.stop), Some(&shared.pause))
}
