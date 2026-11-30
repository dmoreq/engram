//! Bounded per-generation journal reads. `audit` treats an `Error` as fatal;
//! the human summaries ignore it, preserving their historical behavior.

use std::io::Read;
use std::path::{Path, PathBuf};

/// Bounded reader for one journal generation: reject non-regular files and
/// cap allocation at 16 MiB even when the file is oversized or growing.
const MAX_LOG_READ: u64 = 16 * 1024 * 1024;

/// Per-generation read outcome. `Absent` is normal (the file was never
/// written); `Error` is an I/O, symlink, or non-regular-file failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GenerationStatus {
    Absent,
    Read,
    Error,
}

pub(crate) struct GenerationRead {
    pub(crate) name: &'static str,
    pub(crate) status: GenerationStatus,
    pub(crate) text: String,
    pub(crate) bytes: u64,
    pub(crate) truncated: bool,
}

pub(crate) struct UsageLog {
    pub(crate) generations: Vec<GenerationRead>,
}

fn read_one_generation(name: &'static str, path: &Path) -> GenerationRead {
    let mut gen = GenerationRead {
        name,
        status: GenerationStatus::Absent,
        text: String::new(),
        bytes: 0,
        truncated: false,
    };
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return gen,
        Err(_) => {
            gen.status = GenerationStatus::Error;
            return gen;
        }
    };
    if !meta.is_file() {
        gen.status = GenerationStatus::Error;
        return gen;
    }
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return gen,
        Err(_) => {
            gen.status = GenerationStatus::Error;
            return gen;
        }
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut bytes = Vec::new();
    if file.take(MAX_LOG_READ).read_to_end(&mut bytes).is_err() {
        gen.status = GenerationStatus::Error;
        return gen;
    }
    gen.status = GenerationStatus::Read;
    gen.bytes = bytes.len() as u64;
    gen.truncated = len > MAX_LOG_READ;
    gen.text = String::from_utf8_lossy(&bytes).into_owned();
    gen
}

/// Read `.1` then the current generation separately.
pub(crate) fn read_usage_log(base: &Path) -> UsageLog {
    let generations = [("usage.log.1", ".1"), ("usage.log", "")]
        .into_iter()
        .map(|(name, suffix)| {
            let mut path = base.to_path_buf().into_os_string();
            path.push(suffix);
            read_one_generation(name, &PathBuf::from(path))
        })
        .collect();
    UsageLog { generations }
}
