//! `eg-judge` binary/model discovery and bounded one-shot subprocess execution.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) fn find_bin() -> Option<PathBuf> {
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

pub(super) fn resolve_model_dir() -> std::result::Result<PathBuf, String> {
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

pub(super) fn base_command(binary: &Path, home: Option<&str>) -> Command {
    let mut command = Command::new(binary);
    command.env_clear();
    if let Some(home) = home {
        command.env("HOME", home);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

#[cfg(unix)]
fn kill_group(child: &Child) {
    let group = format!("-{}", child.id());
    for signal in ["-TERM", "-KILL"] {
        let _ = Command::new("kill")
            .arg(signal)
            .arg(&group)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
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

/// Execute a pre-configured `eg-judge` command with optional stdin payload,
/// bounded stdout capture, and a hard wall-clock timeout.
pub(super) fn run_bounded(
    mut command: Command,
    stdin_payload: Option<&[u8]>,
    timeout: Duration,
    max_output: usize,
) -> Option<String> {
    command
        .stdin(if stdin_payload.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = command.spawn().ok()?;
    let writer = if let Some(payload) = stdin_payload {
        let Some(mut stdin) = child.stdin.take() else {
            teardown(&mut child, None);
            return None;
        };
        let owned = payload.to_vec();
        Some(std::thread::spawn(move || {
            let _ = stdin.write_all(&owned);
        }))
    } else {
        None
    };

    let Some(stdout) = child.stdout.take() else {
        teardown(&mut child, writer);
        return None;
    };

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut raw = String::new();
        let result = stdout
            .take((max_output + 1) as u64)
            .read_to_string(&mut raw)
            .ok()
            .map(|_| raw);
        let _ = tx.send(result);
    });

    let deadline = Instant::now() + timeout;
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
    (raw.len() <= max_output).then_some(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_bin_falls_back_to_cargo_bin_when_not_on_path() {
        let root = crate::db::test_support::temp_root("judge-find-bin");
        let empty_path = root.join("empty-path");
        crate::db::test_support::make_dir_all(&empty_path).unwrap();
        let cargo_bin = root.join(".cargo/bin/eg-judge");
        crate::db::test_support::make_dir_all(cargo_bin.parent().unwrap()).unwrap();
        crate::db::test_support::write_file(&cargo_bin, b"#!/bin/sh\n").unwrap();

        let found = find_bin_with(None, Some(empty_path.as_os_str()), Some(root.as_os_str()));
        assert_eq!(found.as_deref(), Some(cargo_bin.as_path()));
        let found_empty_env = find_bin_with(Some(""), None, Some(root.as_os_str()));
        assert_eq!(found_empty_env.as_deref(), Some(cargo_bin.as_path()));

        crate::db::test_support::remove_tree(&root);
    }
}
