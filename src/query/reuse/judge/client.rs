//! Persistent `eg-judge serve` client shared by CLI and `eg mcp`.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::registry::Registry;

const MAX_LINE_BYTES: usize = 256 * 1024;
const COLD_TIMEOUT: Duration = Duration::from_millis(20_000);
const WARM_TIMEOUT: Duration = Duration::from_millis(5_000);
const DEFAULT_IDLE_TTL: Duration = Duration::from_secs(120);
const REAPER_POLL_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Serialize)]
struct SimilarityReq<'a> {
    language: &'a str,
    text_a: &'a str,
    text_b: &'a str,
}

#[derive(Serialize)]
struct EmbedReq<'a> {
    language: &'a str,
    text: &'a str,
}

#[derive(Serialize)]
struct EmbedBatchReq<'a> {
    language: &'a str,
    texts: &'a [&'a str],
}

#[derive(Deserialize)]
struct DecisionOnly {
    #[serde(default)]
    decision: String,
}

#[derive(Deserialize)]
struct EmbedResp {
    #[serde(default)]
    embedding: Vec<f32>,
}

#[derive(Deserialize)]
struct EmbedBatchResp {
    #[serde(default)]
    embeddings: Vec<Vec<f32>>,
}

pub(crate) enum SendOutcome {
    Ok(String),
    Oversized,
    Failed,
}

struct ServeProcess {
    child: Child,
    tx: Option<mpsc::SyncSender<Vec<u8>>>,
    rx: Option<mpsc::Receiver<Option<String>>>,
    writer: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
    force_kill: bool,
}

impl ServeProcess {
    fn spawn(binary: &Path, registry: &Registry, home: Option<&str>) -> Option<Self> {
        let mut command = Command::new(binary);
        command.env_clear();
        if let Some(home) = home {
            command.env("HOME", home);
        }
        command.env("EG_ENGRAM_MODELS", &registry.root);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command
            .args(["--model"])
            .arg(&registry.root)
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().ok()?;
        let mut stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let (in_tx, in_rx) = mpsc::sync_channel::<Vec<u8>>(1);
        let (out_tx, out_rx) = mpsc::sync_channel::<Option<String>>(1);
        let writer = std::thread::spawn(move || {
            while let Ok(bytes) = in_rx.recv() {
                if stdin.write_all(&bytes).is_err() || stdin.flush().is_err() {
                    break;
                }
            }
        });
        let reader = std::thread::spawn(move || read_stdout_loop(stdout, out_tx));
        Some(Self {
            child,
            tx: Some(in_tx),
            rx: Some(out_rx),
            writer: Some(writer),
            reader: Some(reader),
            force_kill: false,
        })
    }

    fn request(&mut self, line: &[u8], timeout: Duration) -> Option<String> {
        if self.rx.as_ref().is_some_and(|rx| rx.try_recv().is_ok()) {
            self.force_kill = true;
            return None;
        }
        let tx = self.tx.as_ref()?;
        if tx.send(line.to_vec()).is_err() {
            self.force_kill = true;
            return None;
        }
        match self.rx.as_ref()?.recv_timeout(timeout) {
            Ok(Some(resp)) => Some(resp),
            _ => {
                self.force_kill = true;
                None
            }
        }
    }

    fn shutdown(&mut self) {
        self.tx.take();
        // Drop the receiver before joining the reader. The reader can be blocked
        // sending a line into the bounded channel; closing the channel unblocks
        // it so `join` cannot deadlock.
        self.rx.take();
        if !self.force_kill {
            let deadline = Instant::now() + Duration::from_millis(400);
            loop {
                match self.child.try_wait() {
                    Ok(Some(_)) => {
                        self.join_threads();
                        return;
                    }
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    _ => break,
                }
            }
        }
        kill_group(&self.child);
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.join_threads();
    }

    fn join_threads(&mut self) {
        if let Some(handle) = self.writer.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}

fn read_stdout_loop(stdout: ChildStdout, tx: mpsc::SyncSender<Option<String>>) {
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = reader
            .by_ref()
            .take((MAX_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut buf);
        match read {
            Ok(0) | Err(_) => {
                let _ = tx.send(None);
                break;
            }
            Ok(n) if n > MAX_LINE_BYTES || buf.last() != Some(&b'\n') => {
                let _ = tx.send(None);
                break;
            }
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf).trim().to_string();
                if tx.send(Some(line)).is_err() {
                    break;
                }
            }
        }
    }
}

impl Drop for ServeProcess {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct SessionInner {
    process: Option<ServeProcess>,
    warm_langs: HashSet<String>,
    last_used: Instant,
    reaper_active: bool,
    shutdown: bool,
}

pub struct JudgeSession {
    binary: PathBuf,
    registry: Registry,
    home: Option<String>,
    idle_ttl: Duration,
    poll_interval: Duration,
    state: Arc<(Mutex<SessionInner>, Condvar)>,
}

impl JudgeSession {
    pub(crate) fn new(binary: PathBuf, registry: Registry) -> Self {
        Self {
            binary,
            registry,
            home: std::env::var("HOME").ok(),
            idle_ttl: DEFAULT_IDLE_TTL,
            poll_interval: REAPER_POLL_INTERVAL,
            state: Arc::new((
                Mutex::new(SessionInner {
                    process: None,
                    warm_langs: HashSet::new(),
                    last_used: Instant::now(),
                    reaper_active: false,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
        }
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    pub(crate) fn reap_if_idle(&mut self, ttl: Duration) {
        let (lock, cvar) = &*self.state;
        if let Ok(mut inner) = lock.lock() {
            if inner.process.is_some() && inner.last_used.elapsed() >= ttl {
                inner.process.take();
                inner.warm_langs.clear();
                cvar.notify_all();
            }
        }
    }

    pub(crate) fn similarity_outcome(
        &mut self,
        language: &str,
        text_a: &str,
        text_b: &str,
    ) -> SendOutcome {
        self.send_json(
            language,
            &SimilarityReq {
                language,
                text_a,
                text_b,
            },
        )
    }

    pub(crate) fn embed(&mut self, language: &str, text: &str) -> Option<Vec<f32>> {
        let SendOutcome::Ok(resp) = self.send_json(language, &EmbedReq { language, text }) else {
            return None;
        };
        let parsed: EmbedResp = serde_json::from_str(&resp).ok()?;
        let valid = !parsed.embedding.is_empty() && parsed.embedding.iter().all(|v| v.is_finite());
        valid.then_some(parsed.embedding)
    }

    pub(crate) fn embed_batch(&mut self, language: &str, texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Some(Vec::new());
        }
        if texts.len() == 1 {
            return self.embed(language, texts[0]).map(|v| vec![v]);
        }
        match self.send_json(language, &EmbedBatchReq { language, texts }) {
            SendOutcome::Ok(resp) => {
                let parsed: EmbedBatchResp = serde_json::from_str(&resp).ok()?;
                let valid = parsed.embeddings.len() == texts.len()
                    && parsed
                        .embeddings
                        .iter()
                        .all(|v| !v.is_empty() && v.iter().all(|x| x.is_finite()));
                valid.then_some(parsed.embeddings)
            }
            SendOutcome::Oversized => {
                let mut out = Vec::with_capacity(texts.len());
                for &text in texts {
                    out.push(self.embed(language, text)?);
                }
                Some(out)
            }
            SendOutcome::Failed => None,
        }
    }

    fn send_json<T: Serialize>(&mut self, language: &str, req: &T) -> SendOutcome {
        let mut line = Vec::new();
        if serde_json::to_writer(&mut line, req).is_err() {
            return SendOutcome::Failed;
        }
        line.push(b'\n');
        if line.len() > MAX_LINE_BYTES {
            return SendOutcome::Oversized;
        }
        match self.send_line(language, &line) {
            Some(resp) => SendOutcome::Ok(resp),
            None => SendOutcome::Failed,
        }
    }

    fn send_line(&mut self, language: &str, line: &[u8]) -> Option<String> {
        let (lock, cvar) = &*self.state;
        let mut inner = lock.lock().ok()?;
        inner.last_used = Instant::now();
        for attempt in 0..2 {
            if inner.process.is_none() {
                inner.warm_langs.clear();
                inner.process =
                    ServeProcess::spawn(&self.binary, &self.registry, self.home.as_deref());
                if inner.process.is_some() && !inner.reaper_active {
                    inner.reaper_active = true;
                    spawn_idle_reaper(
                        Arc::downgrade(&self.state),
                        self.idle_ttl,
                        self.poll_interval,
                    );
                }
            }
            let timeout = if inner.warm_langs.contains(language) {
                WARM_TIMEOUT
            } else {
                COLD_TIMEOUT
            };
            let proc = inner.process.as_mut()?;
            if let Some(resp) = proc.request(line, timeout) {
                inner.last_used = Instant::now();
                let is_error = serde_json::from_str::<DecisionOnly>(&resp)
                    .map(|d| d.decision == "error")
                    .unwrap_or(false);
                if !is_error {
                    inner.warm_langs.insert(language.to_string());
                }
                return Some(resp);
            }
            inner.process.take();
            cvar.notify_all();
            if attempt == 1 {
                return None;
            }
        }
        None
    }
}

impl Drop for JudgeSession {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        if let Ok(mut inner) = lock.lock() {
            inner.shutdown = true;
            inner.process.take();
            inner.warm_langs.clear();
            cvar.notify_all();
        }
    }
}

fn spawn_idle_reaper(
    weak: std::sync::Weak<(Mutex<SessionInner>, Condvar)>,
    idle_ttl: Duration,
    poll_interval: Duration,
) {
    std::thread::spawn(move || {
        while let Some(pair) = weak.upgrade() {
            let (lock, cvar) = &*pair;
            let Ok(mut guard) = lock.lock() else {
                break;
            };
            if guard.shutdown || guard.process.is_none() {
                guard.reaper_active = false;
                break;
            }
            let (mut inner, _) = match cvar.wait_timeout(guard, poll_interval) {
                Ok(res) => res,
                Err(poisoned) => poisoned.into_inner(),
            };
            if inner.shutdown || inner.process.is_none() {
                inner.reaper_active = false;
                break;
            }
            if inner.last_used.elapsed() >= idle_ttl {
                inner.process.take();
                inner.warm_langs.clear();
                inner.reaper_active = false;
                break;
            }
        }
    });
}

#[cfg(unix)]
fn kill_group(child: &Child) {
    let pgid = format!("-{}", child.id());
    for kill_bin in ["/bin/kill", "/usr/bin/kill"] {
        if Path::new(kill_bin).is_file() {
            let _ = Command::new(kill_bin)
                .env_clear()
                .args(["-KILL", &pgid])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            return;
        }
    }
}

#[cfg(not(unix))]
fn kill_group(_child: &Child) {}

#[cfg(all(unix, test))]
#[path = "client/tests.rs"]
mod tests;
