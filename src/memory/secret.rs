//! Suspected-secret detection for memory note fields.
//!
//! Best-effort, deterministic, dependency-free: provider prefixes with length
//! and token-boundary rules. It blocks ordinary words such as `task-1` that a
//! bare `sk-` substring check rejected, and it catches common token shapes.
//! It is not an entropy detector; unknown formats can pass.

/// One matched pattern label. The label is internal; callers emit the shared
/// `SUSPECTED_SECRET_MSG` and never echo the matched text.
pub(crate) fn suspected_secret(text: &str) -> Option<&'static str> {
    if has_openai_key(text) {
        return Some("openai-key");
    }
    if has_github_token(text) {
        return Some("github-token");
    }
    if has_aws_access_key(text) {
        return Some("aws-access-key");
    }
    if has_jwt(text) {
        return Some("jwt");
    }
    if has_private_key(text) {
        return Some("private-key");
    }
    if has_slack_token(text) {
        return Some("slack-token");
    }
    if has_bearer_token(text) {
        return Some("bearer-token");
    }
    if has_database_url(text) {
        return Some("database-url");
    }
    if let Some(label) = has_provider_token(text) {
        return Some(label);
    }
    None
}

/// Thin wrapper used by every validation call site.
pub(crate) fn contains_suspected_secret(text: &str) -> bool {
    suspected_secret(text).is_some()
}

fn boundary(text: &str, byte_idx: usize) -> bool {
    byte_idx == 0
        || !text[..byte_idx]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric())
}

fn run_len(text: &str, start: usize, allowed: impl Fn(char) -> bool, min: usize) -> bool {
    text[start..].chars().take_while(|c| allowed(*c)).count() >= min
}

fn has_openai_key(text: &str) -> bool {
    text.match_indices("sk-").any(|(idx, _)| {
        if !boundary(text, idx) {
            return false;
        }
        let run: String = text[idx + 3..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if run.len() < 16 {
            return false;
        }
        // Snake/kebab prose (`sk-learn-pipeline-config`) carries `-` or `_`;
        // require digit/uppercase entropy for those shapes while preserving
        // detection of pure-alphanumeric keys.
        if run.contains('-') || run.contains('_') {
            run.chars()
                .any(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        } else {
            true
        }
    })
}

fn has_prefixed_run(
    text: &str,
    prefixes: &[&str],
    allowed: impl Fn(char) -> bool,
    min: usize,
) -> bool {
    prefixes.iter().any(|prefix| {
        text.match_indices(prefix)
            .any(|(idx, _)| boundary(text, idx) && run_len(text, idx + prefix.len(), &allowed, min))
    })
}

fn has_github_token(text: &str) -> bool {
    has_prefixed_run(
        text,
        &["ghp_", "gho_", "ghu_", "ghs_", "ghr_"],
        |c| c.is_ascii_alphanumeric(),
        20,
    ) || has_prefixed_run(
        text,
        &["github_pat_"],
        |c| c.is_ascii_alphanumeric() || c == '_',
        22,
    )
}

fn has_aws_access_key(text: &str) -> bool {
    for prefix in ["AKIA", "ASIA"] {
        for (idx, _) in text.match_indices(prefix) {
            if !boundary(text, idx) {
                continue;
            }
            let rest = &text[idx + prefix.len()..];
            let mut chars = rest.chars();
            let key: String = chars.by_ref().take(16).collect();
            if key.len() != 16
                || !key
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            {
                continue;
            }
            let next_is_key = chars
                .next()
                .is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
            if !next_is_key {
                return true;
            }
        }
    }
    false
}

fn has_jwt(text: &str) -> bool {
    // Scan every `eyJ` hit instead of whitespace-split words: JWTs embedded in
    // JSON strings (`"token": "eyJ..."`) or assignments (`JWT=eyJ...`) never
    // start a whitespace-delimited word. The boundary gate rejects mid-word
    // false hits, and the maximal base64url-and-dot run carries the three
    // base64url segments (each >= 10 chars) the detector requires.
    for (idx, _) in text.match_indices("eyJ") {
        if !boundary(text, idx) {
            continue;
        }
        let run_end = text[idx..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
            .unwrap_or(text.len() - idx);
        // A trailing sentence period must not shrink the final segment to an
        // empty part and bypass the three-segment shape check.
        let run = text[idx..idx + run_end].trim_end_matches('.');
        let parts: Vec<&str> = run.split('.').collect();
        if parts.len() >= 3
            && parts.iter().enumerate().all(|(i, p)| {
                let is_valid_chars = p
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                // JWE (5 segments) allows an empty encrypted-key slot (index 1).
                let min_len = if parts.len() == 5 && i == 1 { 0 } else { 10 };
                p.len() >= min_len && is_valid_chars
            })
        {
            return true;
        }
    }
    false
}

fn has_private_key(text: &str) -> bool {
    let Some(begin) = text.find("-----BEGIN ") else {
        return false;
    };
    text[begin..].contains("PRIVATE KEY-----") || text[begin..].contains("PRIVATE KEY BLOCK-----")
}

fn has_slack_token(text: &str) -> bool {
    has_prefixed_run(
        text,
        &[
            "xoxb-",
            "xoxp-",
            "xoxa-",
            "xoxr-",
            "xoxs-",
            "AIzaSy",
            "AGE-SECRET-KEY-1",
        ],
        |c| c.is_ascii_alphanumeric() || c == '-',
        10,
    )
}

fn has_bearer_token(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    for (idx, _) in lower.match_indices("bearer") {
        if !boundary(&lower, idx) {
            continue;
        }
        // Tolerate any run of spaces/tabs between the scheme and the token;
        // no separator at all ("bearerxyz") is not a scheme occurrence.
        let rest = &lower[idx + "bearer".len()..];
        let Some(offset) = rest.find(|c: char| c != ' ' && c != '\t') else {
            continue;
        };
        if offset == 0 {
            continue;
        }
        let start = idx + "bearer".len() + offset;
        let run: String = text[start..]
            .chars()
            .take_while(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '-')
            })
            .collect();
        if run.len() >= 20
            && run
                .chars()
                .any(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        {
            return true;
        }
    }
    false
}

fn has_database_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    for scheme in [
        "postgres://",
        "postgresql://",
        "mysql://",
        "mongodb://",
        "mongodb+srv://",
        "redis://",
        "rediss://",
        "mariadb://",
        "amqp://",
        "amqps://",
    ] {
        for (idx, _) in lower.match_indices(scheme) {
            if !boundary(&lower, idx) {
                continue;
            }
            let rest = &lower[idx + scheme.len()..];
            let authority = rest
                .split(|c: char| matches!(c, '/' | '?' | '#') || c.is_whitespace())
                .next()
                .unwrap_or("");
            let Some((userinfo, _host)) = authority.rsplit_once('@') else {
                continue;
            };
            if let Some((user, pass)) = userinfo.split_once(':') {
                // Username is optional (`redis://:pass@host`); an empty
                // password (`user:@host`) is not a credential.
                let _ = user;
                if !pass.is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

type TokenSpec = (
    &'static [&'static str],
    fn(char) -> bool,
    usize,
    &'static str,
);

fn is_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn is_alnum_us(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_alnum_dash_us(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn has_provider_token(text: &str) -> Option<&'static str> {
    let specs: &[TokenSpec] = &[
        (&["KGAT_"], is_alnum_us, 20, "kaggle-token"),
        (&["hf_"], is_alnum, 20, "huggingface-token"),
        (&["glpat-"], is_alnum_dash_us, 18, "gitlab-token"),
        (&["AIza"], is_alnum_dash_us, 30, "google-api-key"),
        (
            &["sk_live_", "sk_test_", "rk_live_"],
            is_alnum,
            16,
            "stripe-key",
        ),
        (&["npm_"], is_alnum, 24, "npm-token"),
        (&["pypi-"], is_alnum_dash_us, 24, "pypi-token"),
    ];
    specs.iter().find_map(|(prefixes, allowed, min, label)| {
        has_prefixed_run(text, prefixes, allowed, *min).then_some(*label)
    })
}

#[cfg(test)]
mod tests;
