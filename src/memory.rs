//! Project memory: pure presentation and scoring over rows `db.rs` returns.

use crate::error::{EgError, Result};

/// Honesty caveat, stdout first line of every mem command except `mem export`.
pub const MEMORY_CAVEAT: &str =
    "eg: memory — agent-authored notes, candidates only, never proof of current behavior";

const SUSPECTED_SECRET_MSG: &str = "mem write: content contains suspected secret token";

/// Hard cap on resolver candidate rows pulled from the FTS match list.
pub const CANDIDATE_CAP: usize = 256;
/// `mem query` result cap: default 5, clamp 1..=100.
pub const DEFAULT_MEM_LIMIT: usize = 5;
pub const MAX_MEM_LIMIT: usize = 100;
/// `mem query --max-bytes` bounds (clamped at service boundary).
pub const MIN_MEM_MAX_BYTES: usize = 128;
pub const MAX_MEM_MAX_BYTES: usize = 32768;

fn ends_with_delim(haystack: &str, needle: &str) -> bool {
    haystack.strip_suffix(needle).is_some_and(|prefix| {
        if haystack.contains('/') {
            prefix.ends_with('/')
        } else {
            prefix.ends_with("::") || prefix.ends_with('.')
        }
    })
}

/// Check if a note's `refs` matches a target path or symbol (supports
/// Citation-Lock `file#Symbol` and `file:start-end` anchors).
pub fn ref_matches_target(refs: &str, target: &str) -> bool {
    let target = target.trim();
    if target.is_empty() {
        return false;
    }
    let target_norm = target.trim_start_matches("./");
    refs.split_whitespace().any(|r| {
        let r_norm = r.trim_start_matches("./");
        if r_norm == target_norm
            || ends_with_delim(r_norm, target_norm)
            || ends_with_delim(target_norm, r_norm)
        {
            return true;
        }
        let parsed = crate::db::parse_ref_spec(r_norm);
        let file_norm = parsed.file_path.trim_start_matches("./");
        if file_norm == target_norm
            || ends_with_delim(file_norm, target_norm)
            || ends_with_delim(target_norm, file_norm)
        {
            return true;
        }
        if !parsed.symbol_name.is_empty() {
            let sym_norm = parsed.symbol_name.replace("::", ".");
            let t_sym = target_norm.replace("::", ".");
            if sym_norm == t_sym
                || ends_with_delim(&sym_norm, &t_sym)
                || ends_with_delim(&t_sym, &sym_norm)
            {
                return true;
            }
        }
        false
    })
}

pub const MAX_KEY_BYTES: usize = 200;
pub const MAX_BODY_BYTES: usize = 8192;
pub const MAX_TAGS: usize = 16;
pub const MAX_TAG_BYTES: usize = 32;
pub const MAX_REFS: usize = 16;
pub const MAX_REF_BYTES: usize = 256;
pub const MAX_IMPORT_FILE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_IMPORT_NOTES: usize = 5000;

/// Closed `kind` taxonomy; anything else is a usage error (exit 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemKind {
    Decision,
    Gotcha,
    Fact,
    Procedure,
    Directive,
}

pub const MEM_KINDS: [MemKind; 5] = [
    MemKind::Decision,
    MemKind::Gotcha,
    MemKind::Fact,
    MemKind::Procedure,
    MemKind::Directive,
];

impl MemKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            MemKind::Decision => "decision",
            MemKind::Gotcha => "gotcha",
            MemKind::Fact => "fact",
            MemKind::Procedure => "procedure",
            MemKind::Directive => "directive",
        }
    }

    pub fn parse(raw: &str) -> Option<MemKind> {
        MEM_KINDS.iter().copied().find(|k| k.as_str() == raw)
    }
}

/// Parse an optional `--kind` filter at the trust boundary.
pub fn parse_kind_filter(command: &str, raw: Option<&str>) -> Result<Option<MemKind>> {
    raw.map(|k| {
        MemKind::parse(k).ok_or_else(|| {
            EgError::Usage(format!(
                "{command}: kind must be one of {} (got '{k}')",
                MEM_KINDS.map(MemKind::as_str).join("|")
            ))
        })
    })
    .transpose()
}

pub mod directive;
pub mod hygiene;
mod note;
mod rank;
pub mod secret;
mod tokens;

pub(crate) use note::*;
pub(crate) use rank::*;
pub(crate) use tokens::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn note<'a>(key: &'a str, kind: &'a str, body: &'a str) -> NoteInput<'a> {
        NoteInput {
            key,
            kind,
            tags: None,
            refs: None,
            body,
        }
    }

    #[test]
    fn tokenizer_splits_camel_snake_and_nonalnum() {
        assert_eq!(
            mem_tokens("calleeEmptyReason"),
            vec!["callee", "empty", "reason"]
        );
        assert_eq!(
            mem_tokens("callee_empty_reason"),
            vec!["callee", "empty", "reason"]
        );
        assert_eq!(mem_tokens("HTTPServer"), vec!["http", "server"]);
        assert_eq!(mem_tokens("v2Fix"), vec!["v", "2", "fix"]);
        assert_eq!(mem_tokens("src/foo.rs"), vec!["src", "foo", "rs"]);
        assert_eq!(mem_tokens(""), Vec::<String>::new());
    }

    #[test]
    fn ref_extension_stripped_only_in_last_segment() {
        assert_eq!(mem_ref_tokens("src/foo.rs"), vec!["src", "foo"]);
        assert_eq!(mem_ref_tokens("src.foo/bar.rs"), vec!["src", "foo", "bar"]);
        assert_eq!(mem_ref_tokens("a::b::c"), vec!["a", "b", "c"]);
        assert_eq!(
            mem_ref_tokens("src/foo.rs#myFunc"),
            vec!["src", "foo", "my", "func"]
        );
        assert_eq!(mem_ref_tokens("src/foo.rs:10-20"), vec!["src", "foo"]);
        assert_eq!(
            mem_ref_tokens("module.nameverylongtoken"),
            vec!["module", "nameverylongtoken"]
        );
    }

    #[test]
    fn fusion_is_deterministic_and_sorts_by_score_then_updated_then_key() {
        let mk = |id: i64, lex: f64, ref_cov: f64, age: f64, updated: i64| Candidate {
            row: crate::db::MemRow {
                id,
                key: format!("k{id}"),
                rev: 1,
                kind: "fact".into(),
                session: String::new(),
                body: "b".into(),
                tags: String::new(),
                refs: String::new(),
                source: "cli".into(),
                created_at: updated,
                updated_at: updated,
                anchored_at: updated,
            },
            lex_raw: Some(lex),
            ref_cov,
            graph_boost: 0.0,
            sem_cos: None,
            age_days: age,
            score: 0.0,
            is_global: false,
            is_broken: false,
        };
        let fused = fuse(vec![mk(1, 2.0, 0.5, 0.0, 100), mk(2, 2.0, 0.5, 10.0, 100)]);
        assert!(fused[0].score > fused[1].score);
        let fused = fuse(vec![mk(1, 5.0, 0.0, 0.0, 100), mk(2, 1.0, 0.0, 0.0, 100)]);
        assert_eq!(fused[0].row.id, 1);
        let fused = fuse(vec![mk(2, 1.0, 0.0, 0.0, 100), mk(1, 1.0, 0.0, 0.0, 100)]);
        assert_eq!(fused[0].row.key, "k1");
    }

    #[test]
    fn content_hash_ignores_tag_order_and_whitespace() {
        let a = normalize_note(NoteInput {
            tags: Some("a b"),
            refs: Some("src/main.rs"),
            ..note("k", "fact", "body")
        })
        .unwrap();
        let b = normalize_note(NoteInput {
            tags: Some("b   a"),
            refs: Some("src/main.rs"),
            ..note("k", "fact", "body")
        })
        .unwrap();
        assert_eq!(
            mem_content_hash(a.kind.as_str(), &a.body, &a.tags, &a.refs),
            mem_content_hash(b.kind.as_str(), &b.body, &b.tags, &b.refs)
        );
        let c = normalize_note(NoteInput {
            tags: Some("a b"),
            refs: Some("src/main.rs"),
            ..note("k", "fact", "body ")
        })
        .unwrap();
        assert_ne!(
            mem_content_hash(a.kind.as_str(), &a.body, &a.tags, &a.refs),
            mem_content_hash(c.kind.as_str(), &c.body, &c.tags, &c.refs),
            "body bytes are part of the identity"
        );
    }

    #[test]
    fn ref_matches_target_boundary_checks() {
        for (want, r, t) in [
            (true, "src/query/impact.rs", "impact.rs"),
            (true, "./a/b.rs", "a/b.rs"),
            (true, "crate::memory::guard", "guard"),
            (true, "Context.render", "render"),
            (false, "src/query/my_impact.rs", "impact.rs"),
            (false, "src/query/impact.rs", ""),
            (false, "src/a.rs", "rs"),
            (false, "crate::memory::guard", "memory"),
            (false, "a.b.c", "b"),
        ] {
            assert_eq!(ref_matches_target(r, t), want, "{r} vs {t}");
        }
    }
}
