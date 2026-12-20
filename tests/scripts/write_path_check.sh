#!/usr/bin/env bash
# G5 invariant 4: no agent-config references; write/delete primitives only in
# eg_dir-scoped helpers. walk.rs is allowed ONLY inside #[cfg(test)].
set -euo pipefail
SRC="$(cd "$(dirname "$0")/../.." && pwd)/src"
FORBIDDEN='(\.claude|\.codex|AGENTS\.md|CLAUDE\.md|settings\.json|keychain|credentials|hook_file|pre-commit)'
if grep -rnE "$FORBIDDEN" "$SRC" >/dev/null 2>&1; then
  echo "G5 write-path: FORBIDDEN agent-config reference found:" >&2
  grep -rnE "$FORBIDDEN" "$SRC" >&2
  exit 1
fi
check() { # dir -> prints violations
  python3 - "$1" <<'PY'
import pathlib, re, sys
src = pathlib.Path(sys.argv[1])
prim = re.compile(
    r"fs::write|fs::rename|fs::hard_link|hard_link|OpenOptions|File::create|File::create_new|"
    r"File::options|fs::copy|remove_file|remove_dir|create_dir|create_dir_all|"
    r"use\s+std::fs::\{[^}]*\b(?:write|rename|copy|hard_link|remove_file|remove_dir|remove_dir_all|create_dir|create_dir_all)\b"
)
symlink_prim = re.compile(r"os::unix::fs::symlink")
sql_open = re.compile(r"SQLITE_OPEN_READ_WRITE|SQLITE_OPEN_CREATE|OpenFlags::default|Connection::open\(")
allowed = {"db.rs", "doctor.rs", "journal.rs"}
sql_allowed = {"db.rs", "db/memory_store.rs"}
bad = []
def strip_test_modules(text):
    """Remove #[cfg(test)] mod blocks (brace-matched) before scanning."""
    out, i = [], 0
    while True:
        j = text.find("#[cfg(test)]", i)
        if j < 0:
            out.append(text[i:]); break
        out.append(text[i:j])
        k = text.find("{", j)
        if k < 0:
            out.append(text[j:]); break
        depth, m = 1, k + 1
        while m < len(text) and depth:
            if text[m] == "{": depth += 1
            elif text[m] == "}": depth -= 1
            m += 1
        i = m
    return "".join(out)

for p in sorted(src.rglob("*.rs")):
    # Only the top-level modules named in the invariant are exempt; a nested
    # db.rs/doctor.rs/journal.rs must not inherit their write permission.
    rel = p.relative_to(src).as_posix()
    text = p.read_text()
    if rel not in allowed:
        scanned = strip_test_modules(text) if p.name == "walk.rs" else text
        for n, line in enumerate(scanned.splitlines(), 1):
            if not prim.search(line):
                continue
            if p.name == "build.rs" and "db_new_path" in line:
                continue
            bad.append(f"{p}:{n}:{line.strip()}")
        no_test = strip_test_modules(text)
        for n, line in enumerate(no_test.splitlines(), 1):
            if symlink_prim.search(line):
                bad.append(f"{p}:{n}:{line.strip()}")
    if rel not in sql_allowed and not (rel.endswith("/tests.rs") or rel == "tests.rs"):
        sql_scanned = strip_test_modules(text)
        for n, line in enumerate(sql_scanned.splitlines(), 1):
            stripped_line = re.sub(r'"(?:\\.|[^"\\])*"', '""', line)
            if sql_open.search(stripped_line):
                bad.append(f"{p}:{n}:{line.strip()}")
print("\n".join(bad))
PY
}
VIOLATIONS="$(check "$SRC")"
if [ -n "$VIOLATIONS" ]; then
  echo "G5 write-path: writes outside the allowlist:" >&2
  echo "$VIOLATIONS" >&2
  exit 1
fi
probe="$(mktemp -d)"; trap 'rm -rf "$probe"' EXIT
cp -R "$SRC" "$probe/src"
printf 'fn evil() { let _ = std::fs::File::create("/tmp/eg-write-probe"); }\n' > "$probe/src/evil.rs"
mkdir -p "$probe/src/nested"
printf 'fn nested_evil() { let _ = std::fs::write("/tmp/eg-write-probe", b"x"); }\n' > "$probe/src/nested/evil.rs"
printf 'fn nested_db() { let _ = std::fs::write("/tmp/eg-write-probe", b"x"); }\n' > "$probe/src/nested/db.rs"
printf '#[cfg(test)]\nmod tests { fn t() { std::fs::write("/tmp/x", b"y").unwrap(); } }\n\npub fn leaky() { std::fs::write("/tmp/z", b"w").unwrap(); }\n' > "$probe/src/walk.rs"
printf 'fn t() { std::fs::File::options().write(true).create(true).open("/tmp/y").unwrap(); }\n' >> "$probe/src/query.rs"
printf 'fn evil_sql() { let _ = rusqlite::Connection::open("/tmp/eg-sql-probe"); }\n' > "$probe/src/evil_sql.rs"
printf 'fn nested_sql() { let _ = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE; }\n' > "$probe/src/nested/sql.rs"
printf 'fn nested_ms() { let _ = rusqlite::OpenFlags::SQLITE_OPEN_CREATE; }\n' > "$probe/src/nested/memory_store.rs"
probe_bad="$(check "$probe/src")"
if ! echo "$probe_bad" | grep -q "src/walk.rs:.*write"; then
  echo "G5 write-path: negative control missed a post-test write in walk.rs" >&2; exit 1
fi
if ! echo "$probe_bad" | grep -q "src/query.rs:.*File::options"; then
  echo "G5 write-path: negative control missed File::options" >&2; exit 1
fi
if ! echo "$probe_bad" | grep -q "src/evil.rs"; then
  echo "G5 write-path: negative control missed evil.rs" >&2; exit 1
fi
if ! echo "$probe_bad" | grep -q "src/nested/evil.rs"; then
  echo "G5 write-path: negative control missed a nested subdirectory write" >&2; exit 1
fi
if ! echo "$probe_bad" | grep -q "src/nested/db.rs"; then
  echo "G5 write-path: negative control let a nested db.rs inherit the write exemption" >&2; exit 1
fi
if ! echo "$probe_bad" | grep -q "src/evil_sql.rs"; then
  echo "G5 write-path: negative control missed Connection::open(" >&2; exit 1
fi
if ! echo "$probe_bad" | grep -q "src/nested/sql.rs"; then
  echo "G5 write-path: negative control missed SQLITE_OPEN_READ_WRITE" >&2; exit 1
fi
if ! echo "$probe_bad" | grep -q "src/nested/memory_store.rs"; then
  echo "G5 write-path: negative control let a nested memory_store.rs inherit the SQLite exemption" >&2; exit 1
fi
echo "G5 write-path: writes confined to eg_dir-scoped helpers (walk.rs test-only; controls caught) — PASS"
