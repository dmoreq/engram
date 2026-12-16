//! Directive domain facets, bilingual (VN+EN) domain detection, clause
//! parsing (`DO:` / `AVOID:`), and compact card rendering (`<= 220` chars).

use crate::db::MemRow;

pub const DOMAIN_FACETS: &[(&str, &[&str])] = &[
    (
        "report",
        &[
            "report",
            "summary",
            "memo",
            "dossier",
            "analysis",
            "metric",
            "metrics",
            "kpi",
            "báo cáo",
            "tóm tắt",
            "phân tích",
        ],
    ),
    (
        "design",
        &[
            "design",
            "architecture",
            "spec",
            "layout",
            "palette",
            "token",
            "tokens",
            "theme",
            "thiết kế",
            "kiến trúc",
            "đặc tả",
            "bố cục",
            "bảng màu",
        ],
    ),
    (
        "ui",
        &[
            "ui",
            "ux",
            "frontend",
            "component",
            "button",
            "modal",
            "sidebar",
            "dashboard",
            "chart",
            "css",
            "html",
            "svg",
            "wcag",
            "accessibility",
            "giao diện",
            "biểu đồ",
        ],
    ),
    (
        "code",
        &[
            "code",
            "implement",
            "refactor",
            "function",
            "module",
            "class",
            "bug",
            "fix",
            "rust",
            "typescript",
            "python",
            "script",
            "hàm",
            "sửa lỗi",
            "lập trình",
        ],
    ),
    (
        "test",
        &[
            "test",
            "tests",
            "testing",
            "pytest",
            "jest",
            "vitest",
            "unit test",
            "assertion",
            "fixture",
            "mock",
            "coverage",
            "cargo test",
            "bun test",
            "kiểm thử",
        ],
    ),
    (
        "benchmark",
        &[
            "benchmark",
            "perf",
            "performance",
            "latency",
            "throughput",
            "profile",
            "profiling",
            "recall",
            "precision",
            "eval",
            "hiệu năng",
            "đo đạc",
        ],
    ),
    (
        "schema",
        &[
            "schema",
            "sql",
            "sqlite",
            "database",
            "db",
            "table",
            "column",
            "migration",
            "index",
            "fts5",
            "cơ sở dữ liệu",
            "bảng",
            "cột",
        ],
    ),
    (
        "docs",
        &[
            "doc",
            "docs",
            "documentation",
            "readme",
            "changelog",
            "guide",
            "markdown",
            "comment",
            "tài liệu",
            "hướng dẫn",
        ],
    ),
    (
        "git",
        &[
            "git",
            "commit",
            "branch",
            "merge",
            "rebase",
            "pr",
            "pull request",
            "mr",
            "diff",
            "worktree",
            "release",
            "nhánh",
        ],
    ),
];

pub fn directive_is_always(tags: &str) -> bool {
    tags.split_whitespace().any(|t| t == "always") || directive_domains(tags).is_empty()
}

pub fn directive_domains(tags: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for tok in tags.split_whitespace() {
        if tok == "always" {
            continue;
        }
        if DOMAIN_FACETS.iter().any(|(facet, _)| *facet == tok) {
            out.push(tok);
        }
    }
    out
}

fn strip_bullet(s: &str) -> &str {
    let trimmed = s.trim();
    trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .map(str::trim)
        .unwrap_or(trimmed)
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn split_pipe_clauses(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut last = 0usize;
    for (idx, _) in line.match_indices(" | ") {
        let right = strip_bullet(&line[idx + 3..]);
        if starts_with_ci(right, "do:") || starts_with_ci(right, "avoid:") {
            out.push(&line[last..idx]);
            last = idx + 3;
        }
    }
    out.push(&line[last..]);
    out
}

pub fn parse_directive_clauses(body: &str) -> (String, Option<String>) {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Active {
        None,
        Do,
        Avoid,
    }
    let mut active = Active::None;
    let mut do_parts: Vec<String> = Vec::new();
    let mut avoid_parts: Vec<String> = Vec::new();

    for line in body.lines() {
        for raw_seg in split_pipe_clauses(line) {
            let seg = strip_bullet(raw_seg);
            if seg.is_empty() {
                continue;
            }
            if starts_with_ci(seg, "do:") {
                active = Active::Do;
                let rest: String = seg[3..].split_whitespace().collect::<Vec<_>>().join(" ");
                if !rest.is_empty() {
                    do_parts.push(rest);
                }
            } else if starts_with_ci(seg, "avoid:") {
                active = Active::Avoid;
                let rest: String = seg[6..].split_whitespace().collect::<Vec<_>>().join(" ");
                if !rest.is_empty() {
                    avoid_parts.push(rest);
                }
            } else {
                let text: String = seg.split_whitespace().collect::<Vec<_>>().join(" ");
                if !text.is_empty() {
                    match active {
                        Active::Avoid => avoid_parts.push(text),
                        Active::None | Active::Do => do_parts.push(text),
                    }
                }
            }
        }
    }

    let do_clean = do_parts.join(" ");
    let avoid_clean = (!avoid_parts.is_empty()).then(|| avoid_parts.join(" "));
    (do_clean, avoid_clean)
}

pub fn directive_has_avoid(body: &str) -> bool {
    parse_directive_clauses(body).1.is_some()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = s.chars().take(keep).collect();
    out.push_str("...");
    out
}

/// Render a directive card (`<= 220` chars):
/// `key=<key> [directive] (<scope_or_domains>) DO: <do>[ | AVOID: <avoid>]`
pub fn render_directive_card(row: &MemRow) -> String {
    let scope_lbl = if directive_is_always(&row.tags) {
        "always".to_string()
    } else {
        let domains = directive_domains(&row.tags);
        if domains.is_empty() {
            "general".to_string()
        } else {
            domains.join(",")
        }
    };
    let (do_clause, avoid_clause) = parse_directive_clauses(&row.body);
    let card = match avoid_clause {
        Some(avoid) if do_clause.is_empty() => {
            format!("key={} [directive] ({scope_lbl}) AVOID: {avoid}", row.key)
        }
        Some(avoid) => format!(
            "key={} [directive] ({scope_lbl}) DO: {do_clause} | AVOID: {avoid}",
            row.key
        ),
        None => format!("key={} [directive] ({scope_lbl}) DO: {do_clause}", row.key),
    };
    truncate_chars(&card, 220)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c as u32,
            0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0xFE20..=0xFE2F
        )
}

fn contains_keyword_bounded(lower: &str, facet: &str, kw: &str) -> bool {
    for (start, _) in lower.match_indices(kw) {
        let before_ok = lower[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c));
        let end = start + kw.len();
        let after_ok = lower[end..].chars().next().is_none_or(|c| !is_word_char(c));
        if !before_ok || !after_ok {
            continue;
        }
        if facet == "schema" && kw == "bảng" {
            let rest = lower[end..].trim_start();
            if rest.starts_with("màu")
                && rest["màu".len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !is_word_char(c))
            {
                continue;
            }
        }
        return true;
    }
    false
}

/// Detect domain facets from bilingual (VN+EN) prompt/note text and optional `tool_name`.
pub fn detect_domains(text: &str, tool_name: Option<&str>) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    let mut found = Vec::new();
    for (facet, keywords) in DOMAIN_FACETS {
        if keywords
            .iter()
            .any(|kw| contains_keyword_bounded(&lower, facet, kw))
        {
            found.push(*facet);
        }
    }
    if let Some(tool) = tool_name {
        let t = tool.to_ascii_lowercase();
        let bare = t.rsplit("__").next().unwrap_or(&t);
        if (matches!(
            bare,
            "search"
                | "context"
                | "symbols"
                | "impact"
                | "callers"
                | "callees"
                | "reuse"
                | "imports"
                | "unresolved"
        ) || t.contains("edit")
            || t.contains("write"))
            && !found.contains(&"code")
        {
            found.push("code");
        }
        if matches!(bare, "usage" | "stats") && !found.contains(&"report") {
            found.push("report");
        }
        if t.contains("git") && !found.contains(&"git") {
            found.push("git");
        }
        if (t.contains("sql") || t.contains("db")) && !found.contains(&"schema") {
            found.push("schema");
        }
        if t.contains("test") && !found.contains(&"test") {
            found.push("test");
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directive_card_respects_format_and_cap() {
        let row = MemRow {
            id: 1,
            key: "no-unwrap".into(),
            rev: 1,
            kind: "directive".into(),
            session: String::new(),
            body: "DO: propagate errors with ? | AVOID: calling .unwrap() in src/".into(),
            tags: "code always".into(),
            refs: String::new(),
            source: "cli".into(),
            created_at: 100,
            updated_at: 100,
            anchored_at: 100,
        };
        let card = render_directive_card(&row);
        assert!(card.starts_with("key=no-unwrap [directive] (always) DO: "));
        assert!(card.contains(" | AVOID: "));
        assert!(card.chars().count() <= 220);
        assert!(directive_has_avoid(&row.body));
    }

    #[test]
    fn detect_domains_handles_vn_en_and_tool_name() {
        let domains = detect_domains("viết kiểm thử sqlite", Some("edit_file"));
        assert!(domains.contains(&"test"));
        assert!(domains.contains(&"schema"));
        assert!(domains.contains(&"code"));
    }
}
