#!/usr/bin/env bash
# tests/scripts/hygiene_check.sh
# Repository Hygiene & Anti-Smell Verification Gate
# Enforces:
# 1. Zero personal paths (/Users/, /home/<user>/, /Workspace/) & secret patterns in tracked text files.
# 2. Zero Unicode emojis & sparkline/bar characters (no exceptions).
# 3. Rust Code-Smells Gate:
#    - Hard fail on ANY .rs file > 500 lines (Zero exception / Zero allowlist).
#    - Forbids 'unsafe { ... }', 'unsafe fn', 'unsafe trait', 'unsafe impl' blocks in src/.
#    - Forbids stray 'dbg!' macros in src/.
# 4. Stylesheet sanity: balanced comments and braces in every .css file. An
#    unterminated comment silently drops every rule after the break point.

set -euo pipefail
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$REPO_ROOT"

LOCAL_PATTERNS_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/engram/local-leak-patterns.txt"
EXTRA_LEAK_REGEX=""
if [ -f "$LOCAL_PATTERNS_FILE" ]; then
  EXTRA_LEAK_REGEX=$(grep -v -E '^[[:space:]]*(#|$)' "$LOCAL_PATTERNS_FILE" | paste -sd '|' - || true)
fi

if [ "${1:-}" = "--check-git-identity" ]; then
  if [ -z "$EXTRA_LEAK_REGEX" ]; then
    exit 0
  fi
  AUTHOR_IDENT=$(git var GIT_AUTHOR_IDENT 2>/dev/null || true)
  COMMITTER_IDENT=$(git var GIT_COMMITTER_IDENT 2>/dev/null || true)
  for ident in "$AUTHOR_IDENT" "$COMMITTER_IDENT"; do
    if printf '%s\n' "$ident" | grep -q -E "$EXTRA_LEAK_REGEX"; then
      echo "HYGIENE ERROR [git-identity]: Forbidden private identity in git commit metadata: $ident" >&2
      exit 1
    fi
  done
  exit 0
fi

# Target files: if arguments passed, use them; otherwise scan git tracked files.
if [ "$#" -gt 0 ]; then
  FILES=("$@")
else
  # Read tracked files into array safely
  FILES=()
  while IFS= read -r f; do
    [ -n "$f" ] && FILES+=("$f")
  done < <(git ls-files)
fi

ERRORS=0

# 1. Zero Private Leakage Check
LEAK_PATTERNS='(/Users/|/home/[A-Za-z0-9._-]+/|/Workspace/|(AKIA|ASIA)[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,}|-----BEGIN [A-Z ]*PRIVATE KEY-----)'
if [ -n "$EXTRA_LEAK_REGEX" ]; then
  LEAK_PATTERNS="(${LEAK_PATTERNS}|${EXTRA_LEAK_REGEX})"
fi

for f in "${FILES[@]}"; do
  [ -f "$f" ] || continue
  case "$f" in
    bench/baselines/*|docs/archive/*|tests/scripts/hygiene_check.sh)
      continue
      ;;
  esac

  # In src/memory.rs, skip the explicit secret-rejection test lines (which test that secrets are blocked)
  if [ "$f" = "src/memory.rs" ]; then
    matches=$(grep -n -E "$LEAK_PATTERNS" "$f" | grep -v -E "(AKIAIOSFODNN7EXAMPLE|BEGIN RSA PRIVATE KEY)" || true)
  else
    matches=$(grep -n -E "$LEAK_PATTERNS" "$f" || true)
  fi

  if [ -n "$matches" ]; then
    echo "HYGIENE ERROR [private-leakage]: Forbidden private path or secret pattern in $f:" >&2
    echo "$matches" >&2
    ERRORS=$((ERRORS + 1))
  fi
done

# 2. Zero-Emoji & Sparkline Discipline (Story sparkline/bar glyphs confined to glyphs.rs)
python3 - "${FILES[@]}" <<'PY' || ERRORS=$((ERRORS + 1))
import re, sys
emoji_re = re.compile(r'[\U0001F300-\U0001FAFF\u2600-\u26FF\u2700-\u27BF\U0001F1E6-\U0001F1FF]')
spark_re = re.compile(r'[\u2581-\u258F]')
SPARK_ALLOW = {"src/dashboard/tui/glyphs.rs"}
failed = False
for arg in sys.argv[1:]:
    p = arg
    if not (p.startswith("src/") or p.startswith("skills/") or p.endswith(".md") or p.endswith(".mjs") or p.endswith(".ts")):
        continue
    # Frozen historical review records keep their original wording, like the
    # leakage scan above.
    if p.startswith("bench/baselines/") or p.startswith("docs/archive/"):
        continue
    try:
        with open(p, "r", encoding="utf-8", errors="replace") as fh:
            for i, line in enumerate(fh, 1):
                if emoji_re.search(line):
                    print(f"HYGIENE ERROR [zero-emoji]: Forbidden emoji in {p}:{i}:\n  {line.strip()}", file=sys.stderr)
                    failed = True
                elif p not in SPARK_ALLOW and spark_re.search(line):
                    print(f"HYGIENE ERROR [zero-emoji]: Forbidden sparkline/bar glyph in {p}:{i}:\n  {line.strip()}", file=sys.stderr)
                    failed = True
    except FileNotFoundError:
        pass
if failed:
    sys.exit(1)
PY

# 3. Rust Code-Smells Gate: Hard Cap 500 LOC (Zero Allowlist), Unsafe & Debug Macros
MAX_LOC=500

for f in "${FILES[@]}"; do
  [ -f "$f" ] || continue
  case "$f" in
    *.rs)
      ;;
    *)
      continue
      ;;
  esac

  # Check LOC - Strict enforcement on ALL rust files
  lines=$(wc -l < "$f" | tr -d ' ')
  if [ "$lines" -gt "$MAX_LOC" ]; then
    echo "CODE-SMELL ERROR [oversized-file]: $f has $lines lines (exceeds 500 LOC threshold by $((lines - MAX_LOC)) lines)." >&2
    ERRORS=$((ERRORS + 1))
  fi

  # Check for forbidden unsafe code blocks / declarations: 'unsafe fn', 'unsafe {', 'unsafe trait', 'unsafe impl'
  if grep -n -E '\bunsafe\s*(\{|\b(fn|trait|impl)\b)' "$f" >/dev/null 2>&1; then
    echo "CODE-SMELL ERROR [unsafe-code]: 'unsafe' block or declaration is strictly forbidden in $f:" >&2
    grep -n -E '\bunsafe\s*(\{|\b(fn|trait|impl)\b)' "$f" >&2
    ERRORS=$((ERRORS + 1))
  fi

  # Check for stray dbg! macros
  if grep -n -E '\bdbg!\(' "$f" >/dev/null 2>&1; then
    echo "CODE-SMELL ERROR [dbg-macro]: Stray dbg!(...) macro found in $f:" >&2
    grep -n -E '\bdbg!\(' "$f" >&2
    ERRORS=$((ERRORS + 1))
  fi
done

# 4. Stylesheet Sanity: unterminated comment or unbalanced brace
python3 - "${FILES[@]}" <<'PY' || ERRORS=$((ERRORS + 1))
import re, sys, pathlib
failed = False
for arg in sys.argv[1:]:
    if not arg.endswith(".css"):
        continue
    text = pathlib.Path(arg).read_text(encoding="utf-8", errors="replace")
    opens, closes = text.count("/*"), text.count("*/")
    body = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    if opens != closes:
        print(f"HYGIENE ERROR [stylesheet]: {arg}: unterminated comment ({opens} openings, {closes} closings)", file=sys.stderr)
        failed = True
    elif body.count("{") != body.count("}"):
        print(f"HYGIENE ERROR [stylesheet]: {arg}: unbalanced braces ({body.count('{')} open, {body.count('}')} close)", file=sys.stderr)
        failed = True
if failed:
    sys.exit(1)
PY

if [ "$ERRORS" -gt 0 ]; then
  echo "hygiene_check: $ERRORS code-smell check(s) failed." >&2
  exit 1
fi

echo "hygiene_check: all files clean (leakage, emoji, LOC <= 500, unsafe, dbg, css) — PASS"
