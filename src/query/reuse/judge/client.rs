//! Persistent `eg-judge serve` client shared by CLI and `eg mcp`.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::registry::Registry;

const MAX_LINE_BYTES: usize = 256 * 1024;
const COLD_TIMEOUT: Duration = Duration::from_millis(20_000);
const WARM_TIMEOUT: Duration = Duration::from_millis(5_000);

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

pub struct JudgeSession {
    binary: PathBuf,
    registry: Registry,
    home: Option<String>,
    process: Option<ServeProcess>,
    warm_langs: HashSet<String>,
    last_used: Instant,
}

impl JudgeSession {
    pub(crate) fn new(binary: PathBuf, registry: Registry) -> Self {
        Self {
            binary,
            registry,
            home: std::env::var("HOME").ok(),
            process: None,
            warm_langs: HashSet::new(),
            last_used: Instant::now(),
        }
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    pub(crate) fn reap_if_idle(&mut self, ttl: Duration) {
        if self.process.is_some() && self.last_used.elapsed() >= ttl {
            self.process.take();
            self.warm_langs.clear();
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
        self.last_used = Instant::now();
        for attempt in 0..2 {
            if self.process.is_none() {
                self.warm_langs.clear();
                self.process =
                    ServeProcess::spawn(&self.binary, &self.registry, self.home.as_deref());
            }
            let timeout = if self.warm_langs.contains(language) {
                WARM_TIMEOUT
            } else {
                COLD_TIMEOUT
            };
            let proc = self.process.as_mut()?;
            if let Some(resp) = proc.request(line, timeout) {
                let is_error = serde_json::from_str::<DecisionOnly>(&resp)
                    .map(|d| d.decision == "error")
                    .unwrap_or(false);
                if !is_error {
                    self.warm_langs.insert(language.to_string());
                }
                return Some(resp);
            }
            self.process.take();
            if attempt == 1 {
                return None;
            }
        }
        None
    }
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
