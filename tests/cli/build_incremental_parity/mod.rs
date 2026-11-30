//! Incremental-vs-force logical parity: the invariant the whole fast path
//! rests on. Every test mutates sources, builds incrementally, copies that
//! database aside, rebuilds with `--force`, and compares the two databases
//! through one normalized projection.

use super::common::*;

mod delta;
mod fuzz;

/// One normalized projection of every content table. Surrogate ids are mapped
/// to `(file_path, qualname)` so a preserved id and a fresh id compare equal
/// when they name the same logical entity.
const PARITY_SQL: &str = r#"
SELECT '==files';
SELECT path, size, content_hash, parse_status, error_nodes, unresolved FROM files ORDER BY path;
SELECT '==symbols';
SELECT file_path, kind, name, qualname, line_start, line_end, signature, is_test, return_type
FROM symbols ORDER BY 1, 4, 2, 5, 3;
SELECT '==class_fields';
SELECT f.path, cf.class_qualname, cf.field, cf.target_qualname
FROM class_fields cf JOIN files f ON f.id = cf.file_id ORDER BY 1, 2, 3, 4;
SELECT '==edges';
SELECT sf.path, ss.qualname, COALESCE(df.path, ''), COALESCE(ds.qualname, e.dst_name),
       e.kind, e.confidence, e.site_line
FROM edges e
JOIN symbols ss ON ss.id = e.src_id
JOIN files sf ON sf.id = ss.file_id
LEFT JOIN symbols ds ON ds.id = e.dst_id
LEFT JOIN files df ON df.id = ds.file_id
ORDER BY 1, 2, 3, 4, 5, 6, 7;
SELECT '==unresolved';
SELECT f.path, u.dst_name, u.kind, u.site_line
FROM unresolved_calls u JOIN files f ON f.id = u.file_id ORDER BY 1, 2, 3, 4;
SELECT '==exports';
SELECT f.path, me.module_qualname, me.exported_name, df.path, ds.qualname
FROM module_exports me
JOIN files f ON f.id = me.file_id
JOIN symbols ds ON ds.id = me.target_sym_id
JOIN files df ON df.id = ds.file_id
ORDER BY 1, 2, 3, 4, 5;
SELECT '==stars';
SELECT f.path, ms.module_qualname, ms.star_module
FROM module_stars ms JOIN files f ON f.id = ms.file_id ORDER BY 1, 2, 3;
SELECT '==fts';
SELECT s.file_path, s.qualname, fts.text
FROM symbols_fts fts JOIN symbols s ON s.id = fts.rowid ORDER BY 1, 2, 3;
SELECT '==meta';
SELECT key, value FROM meta
WHERE key IN ('file_count', 'symbol_count', 'edge_count', 'parse_error_count', 'unresolved_callee_count')
ORDER BY key;
"#;

/// Full normalized dump of one index database using bundled SQLite (with FTS5).
fn dump_db(db: &Path) -> String {
    use rusqlite::{types::ValueRef, Connection, OpenFlags};
    use std::fmt::Write;

    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap_or_else(|e| panic!("open {} failed: {e}", db.display()));
    let mut out = String::new();
    for stmt_sql in PARITY_SQL.split(';') {
        let sql = stmt_sql.trim();
        if sql.is_empty() {
            continue;
        }
        let mut stmt = conn
            .prepare(sql)
            .unwrap_or_else(|e| panic!("prepare failed for `{sql}`: {e}"));
        let col_count = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for idx in 0..col_count {
                if idx > 0 {
                    out.push('\t');
                }
                match row.get_ref(idx).unwrap() {
                    ValueRef::Null => {}
                    ValueRef::Integer(i) => write!(&mut out, "{i}").unwrap(),
                    ValueRef::Real(f) => write!(&mut out, "{f}").unwrap(),
                    ValueRef::Text(b) => out.push_str(&String::from_utf8_lossy(b)),
                    ValueRef::Blob(b) => write!(&mut out, "<blob:{}>", b.len()).unwrap(),
                }
            }
            out.push('\n');
        }
    }
    out
}

/// Assert two indexes describe the same logical repository.
fn assert_logical_parity(inc: &Path, forced: &Path) {
    let left = dump_db(inc);
    let right = dump_db(forced);
    // Two empty dumps would compare equal and prove nothing.
    assert!(
        left.lines().count() > 20,
        "parity projection is suspiciously small: {left}"
    );
    if left == right {
        return;
    }
    let diff: Vec<String> = left
        .lines()
        .zip(right.lines())
        .filter(|(a, b)| a != b)
        .take(12)
        .map(|(a, b)| format!("  inc: {a}\n  frc: {b}"))
        .collect();
    panic!(
        "incremental and force builds diverge ({} vs {} lines)\n{}",
        left.lines().count(),
        right.lines().count(),
        diff.join("\n")
    );
}

/// Snapshot the incremental index, rebuild with `--force`, compare, then put
/// the incremental database back so the next step starts from it.
fn check_parity_round(repo: &Path) {
    let incremental = repo.join("incremental.db");
    fs::copy(repo.join(".engram/index.db"), &incremental).unwrap();
    let force = eg(repo).args(["build", "--force"]).output().unwrap();
    assert_eq!(
        force.status.code(),
        Some(0),
        "force build failed: {}",
        String::from_utf8_lossy(&force.stderr)
    );
    assert_logical_parity(&incremental, &repo.join(".engram/index.db"));
    fs::copy(&incremental, repo.join(".engram/index.db")).unwrap();
    fs::remove_file(&incremental).unwrap();
}

/// Incremental build with the parse gate relaxed (the fuzzer plants syntax
/// errors on purpose).
fn build_relaxed(repo: &Path) -> String {
    let out = eg(repo)
        .args(["build", "--max-parse-error-rate", "1.0"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "incremental build failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Extract `carried=N` from a build stats line.
fn carried_of(line: &str) -> usize {
    line.split("carried=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no carried= in {line}"))
}

/// A small hub-and-spoke Python corpus: `hub.py` is called by every leaf.
fn hub_fixture(name: &str, leaves: usize) -> TempRepo {
    let repo = temp_repo(name);
    write(
        &repo,
        "hub.py",
        "def hub(value: int) -> int:\n    return value + 1\n",
    );
    for i in 0..leaves {
        write(
            &repo,
            &format!("leaf_{i}.py"),
            &format!(
                "from hub import hub\n\n\ndef leaf_{i}(value: int) -> int:\n    return hub(value) + {i}\n"
            ),
        );
    }
    repo
}

#[test]
fn b1_body_signature_line_edit_zero_propagation() {
    // A body edit and a line-shifting edit inside a hub change bytes but not
    // the resolved interface: nothing else may be re-extracted.
    let repo = hub_fixture("b1-zero-propagation", 6);
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    // Body edit: a comment inside the hub function body.
    write(
        &repo,
        "hub.py",
        "def hub(value: int) -> int:\n    # body-only edit\n    return value + 1\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(
        carried_of(&stdout),
        6,
        "a body-only hub edit must propagate to zero callers: {stdout}"
    );
    check_parity_round(&repo);

    // Line-shifting edit: blank lines push every line number down; the
    // interface (qualname, kind, return type) is unchanged.
    write(
        &repo,
        "hub.py",
        "\n\n\n# shifted\ndef hub(value: int) -> int:\n    return value + 1\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(
        carried_of(&stdout),
        6,
        "a line-shifting hub edit must propagate to zero callers: {stdout}"
    );
    check_parity_round(&repo);
}

#[test]
fn b1_multihop_mro_class_fields_module_stars_moduleroot_parity() {
    // Every structural relation the fixed point must follow, in one corpus.
    let repo = temp_repo("b1-structural");
    write(
        &repo,
        "base.py",
        "class Base:\n    def run(self):\n        return 1\n",
    );
    write(
        &repo,
        "mid.py",
        "from base import Base\n\nclass Mid(Base):\n    pass\n",
    );
    write(
        &repo,
        "holder.py",
        "from mid import Mid\n\nclass Holder:\n    def __init__(self):\n        self.item = Mid()\n\n    def go(self):\n        return self.item.run()\n",
    );
    write(
        &repo,
        "stars.py",
        "VALUE = 1\n\n\ndef star_fn():\n    return VALUE\n",
    );
    write(&repo, "barrel.py", "from stars import *\n");
    write(
        &repo,
        "caller.py",
        "from __future__ import annotations\n\nfrom holder import Holder\n\n\ndef use(h: Holder):\n    return h.go()\n",
    );
    write(&repo, "pkg/__init__.py", "");
    write(&repo, "pkg/mod.py", "def deep():\n    return 1\n");
    write(
        &repo,
        "rootcaller.py",
        "import pkg.mod\n\n\ndef go():\n    return pkg.mod.deep()\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    // 1. Multi-hop MRO: add a method to the base class; the subclass chain and
    //    the typed-receiver caller must agree with a fresh build.
    write(
        &repo,
        "base.py",
        "class Base:\n    def run(self):\n        return 1\n\n    def extra(self):\n        return 2\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);

    // 2. class_fields: retarget the field the holder stores, so the receiver
    //    type of `self.item` moves to another class.
    write(
        &repo,
        "handler.py",
        "class Handler:\n    def run(self):\n        return 3\n",
    );
    write(
        &repo,
        "holder.py",
        "from handler import Handler\n\nclass Holder:\n    def __init__(self):\n        self.item = Handler()\n\n    def go(self):\n        return self.item.run()\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);

    // 3. Star re-export: the barrel's imported surface changes.
    write(
        &repo,
        "stars.py",
        "VALUE = 1\n\n\ndef star_fn():\n    return VALUE\n\n\ndef second():\n    return VALUE\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);

    // 4. Whole-module binding: an edited module that the caller reaches through
    //    `import pkg.mod` must still resolve identically.
    write(
        &repo,
        "pkg/mod.py",
        "def deep():\n    return 1\n\n\ndef deeper():\n    return 2\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);

    // 5. Additive change inside the module-root target while the caller stays
    //    carried; then delete a symbol to exercise the removal direction.
    write(&repo, "pkg/mod.py", "def deep():\n    return 1\n");
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);
}

#[test]
fn b1_match_stable_ids_duplicate_nn_and_mismatch() {
    // Duplicate `(file_path, qualname, kind)` groups: two redefinitions match
    // positionally; a third one changes the group cardinality and must not
    // borrow the old ids.
    let repo = temp_repo("b1-stable-ids");
    write(
        &repo,
        "dup.py",
        "def f(value):\n    return 1\n\n\ndef f(value):\n    return 2\n",
    );
    write(
        &repo,
        "use.py",
        "from dup import f\n\n\ndef call():\n    return f(1)\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);

    // Body edit in one of the duplicates: the N:N group keeps both ids.
    write(
        &repo,
        "dup.py",
        "def f(value):\n    # edited body\n    return 1\n\n\ndef f(value):\n    return 2\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);

    // Cardinality mismatch: a third definition makes the group 3-vs-2. New
    // ids are allocated and the callers re-extract consistently.
    write(
        &repo,
        "dup.py",
        "def f(value):\n    return 1\n\n\ndef f(value):\n    return 2\n\n\ndef f(value):\n    return 3\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);
    let callers = eg(&repo).args(["callers", "use.call"]).output().unwrap();
    assert_eq!(callers.status.code(), Some(1), "{callers:?}");
}

#[test]
fn b1_fts5_updates_preserved_symbol_id_le_max_carried() {
    // A signature-only edit changes the FTS text but not the interface, so the
    // symbol keeps an id below the carried maximum. The FTS pass must refresh
    // exactly that row.
    let repo = temp_repo("b1-fts-preserved-id");
    write(&repo, "a.py", "def alpha(one):\n    return one\n");
    write(&repo, "b.py", "def beta(two):\n    return two\n");
    write(&repo, "c.py", "def gamma(three):\n    return three\n");
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    // Edit the FIRST file: its symbol id is below the carried maximum.
    write(
        &repo,
        "a.py",
        "def alpha(one, zzz_param):\n    return one\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);

    let search = eg(&repo).args(["search", "zzz_param"]).output().unwrap();
    assert_eq!(search.status.code(), Some(0), "{search:?}");
    let text = String::from_utf8_lossy(&search.stdout);
    assert!(
        text.contains("a.py") && text.contains("alpha"),
        "FTS must index the updated signature of a preserved-id symbol: {text}"
    );
}
