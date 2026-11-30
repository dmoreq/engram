use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(super) enum GitRunOutcome {
    Ok(Vec<u8>),
    TimedOut,
    Failed,
}

#[cfg(unix)]
fn set_process_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(not(unix))]
fn set_process_group(_cmd: &mut Command) {}

#[cfg(unix)]
fn kill_group(child: &mut std::process::Child) {
    let pid = child.id().to_string();
    let _ = Command::new("kill")
        .args(["-9", &format!("-{pid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
}

#[cfg(not(unix))]
fn kill_group(child: &mut std::process::Child) {
    let _ = child.kill();
}

pub(super) fn run_git_bounded(
    root: &Path,
    args: &[&str],
    timeout_ms: u64,
    max_bytes: usize,
) -> GitRunOutcome {
    let mut cmd = Command::new("git");
    cmd.current_dir(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(&k);
        }
    }
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0");
    set_process_group(&mut cmd);

    let Ok(mut child) = cmd.spawn() else {
        return GitRunOutcome::Failed;
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.wait();
        return GitRunOutcome::Failed;
    };

    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.take(max_bytes as u64 + 1).read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let buf = reader.join().unwrap_or_default();
                if !status.success() || buf.len() > max_bytes {
                    return GitRunOutcome::Failed;
                }
                return GitRunOutcome::Ok(buf);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_group(&mut child);
                    let _ = child.wait();
                    let _ = reader.join();
                    return GitRunOutcome::TimedOut;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                kill_group(&mut child);
                let _ = child.wait();
                let _ = reader.join();
                return GitRunOutcome::Failed;
            }
        }
    }
}
