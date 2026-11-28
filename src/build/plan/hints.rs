//! Repo-local memory hints rendered on the build's stderr channel.

use super::*;

/// Repo-local guarding notes for the files this build re-read from disk.
/// Propagated callers and gap-healed files were not edited, so their notes are
/// not this change's concern; the global store is deliberately excluded.
pub(in crate::build) fn incremental_memory_hints(prep: &BuildPrep, is_incremental: bool) -> String {
    if !is_incremental || prep.cls.changed_paths.is_empty() {
        return String::new();
    }
    let mut paths: Vec<&str> = prep.cls.changed_paths.iter().map(String::as_str).collect();
    paths.sort_unstable();
    let guards = crate::memory::find_local_guarding_notes(&prep.root, &paths, &[]);
    render_memory_hints(&guards)
}

/// Cap on rendered repo-local hints; the remainder travels as one count line so
/// a heavily guarded file cannot bury the build output.
const MAX_MEMORY_HINTS: usize = 5;

/// Render sanitized hint lines for `guards`, capped at [`MAX_MEMORY_HINTS`].
/// Every field passes through `crate::query::sanitize`: note keys, kinds, and
/// refs are repository-controlled text and must not inject terminal escapes.
fn render_memory_hints(guards: &[crate::memory::GuardedNote]) -> String {
    let mut out = String::new();
    for g in guards.iter().take(MAX_MEMORY_HINTS) {
        out.push_str(&format!(
            "eg: note: modified file '{}' is guarded by {} '{}'\n",
            crate::query::sanitize(&g.target),
            crate::query::sanitize(&g.kind),
            crate::query::sanitize(&g.key)
        ));
    }
    if guards.len() > MAX_MEMORY_HINTS {
        out.push_str(&format!(
            "  (+{} more repo-local hints omitted)\n",
            guards.len() - MAX_MEMORY_HINTS
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(key: &str, target: &str) -> crate::memory::GuardedNote {
        crate::memory::GuardedNote {
            key: key.into(),
            kind: "gotcha".into(),
            summary: String::new(),
            target: target.into(),
        }
    }

    #[test]
    fn scoped_local_hints_cap_5_sanitized() {
        // Seven guards for one edited file: five lines plus one omission count.
        let guards: Vec<_> = (0..7).map(|i| note(&format!("k{i}"), "src/a.py")).collect();
        let out = render_memory_hints(&guards);
        assert_eq!(out.matches("eg: note: modified file").count(), 5, "{out}");
        assert!(out.contains("(+2 more repo-local hints omitted)"), "{out}");
        assert!(!out.contains("k5") && !out.contains("k6"), "{out}");

        // At or below the cap: no omission line at all.
        let out = render_memory_hints(&guards[..5]);
        assert_eq!(out.matches("eg: note: modified file").count(), 5, "{out}");
        assert!(!out.contains("omitted"), "{out}");

        // Repository-controlled note text cannot inject terminal escapes or
        // extra output lines.
        let out = render_memory_hints(&[note("bad\nkey\u{1b}[31m", "src/\u{7}b.py")]);
        assert!(out.contains("bad\\nkey\\x1b[31m"), "{out}");
        assert!(out.contains("src/\\x07b.py"), "{out}");
        assert!(!out.contains('\u{1b}'), "{out}");
        assert_eq!(out.lines().count(), 1, "{out}");
    }
}
