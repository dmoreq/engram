#!/usr/bin/env bash
# Antigravity PostToolUse hook: refresh .engram/index.db after source edits.
# Always emits valid JSON `{}` on stdout and exits 0.
set -uo pipefail

emit_ok() {
  printf '{}\n'
  exit 0
}

payload="$(cat 2>/dev/null || true)"
[ -z "$payload" ] && emit_ok

cwd=""
err=""
file_path=""

if command -v jq >/dev/null 2>&1; then
  parsed="$(printf '%s' "$payload" | jq -r '
    ((.cwd // "") | gsub("[\r\n]+"; " ")),
    ((.error // "") | gsub("[\r\n]+"; " ")),
    ((.toolCall.args.Path // .toolCall.args.TargetFile // .toolCall.args.path // "") | gsub("[\r\n]+"; " "))
  ' 2>/dev/null || true)"
  {
    IFS= read -r cwd || true
    IFS= read -r err || true
    IFS= read -r file_path || true
  } <<< "$parsed"
elif command -v python3 >/dev/null 2>&1; then
  parsed="$(printf '%s' "$payload" | python3 -c '
import json, sys
try:
    d = json.load(sys.stdin)
except Exception:
    sys.exit(0)
args = (d.get("toolCall") or {}).get("args") or {}
fp = args.get("Path") or args.get("TargetFile") or args.get("path") or ""
def clean(v):
    return str(v or "").replace("\r", " ").replace("\n", " ")
print(clean(d.get("cwd")))
print(clean(d.get("error")))
print(clean(fp))
' 2>/dev/null || true)"
  {
    IFS= read -r cwd || true
    IFS= read -r err || true
    IFS= read -r file_path || true
  } <<< "$parsed"
fi

[ -n "$err" ] && emit_ok
[ -z "$cwd" ] || [ ! -d "$cwd" ] && emit_ok

if [ -n "$file_path" ]; then
  case "$file_path" in
    *.py|*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs|*.rs|*.html|*.htm|*.css|*.svg) ;;
    *) emit_ok ;;
  esac
fi

repo_root="$(git -C "$cwd" rev-parse --show-toplevel 2>/dev/null || printf '%s' "$cwd")"
[ ! -f "$repo_root/.engram/index.db" ] && emit_ok

eg_bin="${EG_BIN:-$HOME/.cargo/bin/eg}"
if [ ! -x "$eg_bin" ]; then
  eg_bin="$(command -v eg 2>/dev/null || true)"
fi
[ -z "$eg_bin" ] || [ ! -x "$eg_bin" ] && emit_ok

"$eg_bin" --root "$repo_root" --no-journal build >/dev/null 2>&1 || true
emit_ok
