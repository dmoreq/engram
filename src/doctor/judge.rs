use std::path::Path;

use rusqlite::Connection;

use crate::db;

pub(super) fn judge_report_line(root: &Path, index_conn: &Connection) -> String {
    let Some(bin) = crate::query::reuse::judge::find_bin() else {
        return "  judge: absent (eg-judge not found on PATH or ~/.cargo/bin)".to_string();
    };
    let version = probe_judge_version(&bin);
    let reg_part = match crate::query::reuse::judge::registry::Registry::discover() {
        Ok(reg) => {
            let langs: Vec<String> = reg
                .languages
                .values()
                .map(|l| format!("{} [max_len={}, t={:.2}]", l.name, l.max_len, l.threshold))
                .collect();
            format!("registry ok ({})", langs.join(", "))
        }
        Err(err) => format!("registry missing ({err})"),
    };
    let embedded: i64 = index_conn
        .query_row("SELECT COUNT(*) FROM symbol_embeddings", [], |r| r.get(0))
        .unwrap_or(0);
    let eligible = count_eligible_symbols(index_conn);
    let cache_path = crate::journal::judge_cache_path(root);
    let cache_part = if cache_path.is_file() {
        format!(", cache {} bytes", db::file_size(&cache_path))
    } else {
        String::new()
    };
    format!(
        "  judge: {} ({version}), {reg_part}, embedded={embedded}/{eligible}{cache_part}",
        bin.display()
    )
}

fn count_eligible_symbols(conn: &Connection) -> i64 {
    let Ok(mut stmt) = conn.prepare(
        "SELECT file_path, line_start, line_end FROM symbols
         WHERE is_test = 0 AND kind IN ('function', 'method')",
    ) else {
        return 0;
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    }) else {
        return 0;
    };
    rows.flatten()
        .filter(|(path, start, end)| {
            crate::query::reuse::judge::registry::language_name(
                crate::query::reuse::language_family(path),
            )
            .is_some()
                && crate::query::reuse::judge::is_embeddable_span(*start, *end)
        })
        .count() as i64
}

fn probe_judge_version(bin: &Path) -> String {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let Ok(mut child) = Command::new(bin)
        .env_clear()
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return "unknown".to_string();
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    let exited = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let Some(_status) = exited.filter(|s| s.success()) else {
        return "unknown".to_string();
    };
    let Some(mut stdout) = child.stdout.take() else {
        return "unknown".to_string();
    };
    let mut buf = Vec::new();
    if stdout.by_ref().take(256).read_to_end(&mut buf).is_err() {
        return "unknown".to_string();
    }
    let first_line = String::from_utf8_lossy(&buf)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let clean = crate::query::sanitize(&first_line);
    if clean.is_empty() {
        return "unknown".to_string();
    }
    match parse_semver_prefix(&clean) {
        Some(v) if v < (1, 1, 3) => format!("{clean} [outdated: requires >= 1.1.3]"),
        _ => clean,
    }
}

fn parse_semver_prefix(text: &str) -> Option<(u64, u64, u64)> {
    let token = text.split_whitespace().last()?;
    let mut parts = token.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch_raw = parts.next()?;
    let patch_digits: String = patch_raw
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let patch = patch_digits.parse().ok()?;
    Some((major, minor, patch))
}
