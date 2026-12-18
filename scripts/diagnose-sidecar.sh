#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PLUGIN_LINK="$HOME/.gemini/config/plugins/engram-sidebar"

echo "== 1. Plugin symlink =="
if [ -L "$PLUGIN_LINK" ]; then
  echo "OK: $PLUGIN_LINK -> $(readlink "$PLUGIN_LINK")"
else
  echo "WARN: $PLUGIN_LINK is not a symlink"
fi

echo "== 2. eg binary & engram.session/2 =="
EG_BIN="$(command -v eg || true)"
if [ -z "$EG_BIN" ]; then
  echo "ERR: eg not found on PATH"
  exit 1
fi
echo "eg: $EG_BIN"
SCHEMA="$(eg session --json --since 0 --window 24h --agent antigravity --root "$ROOT" | node -e "const d=JSON.parse(require('fs').readFileSync(0,'utf8')); console.log(d.schema || '')")"
if [ "$SCHEMA" != "engram.session/2" ]; then
  echo "ERR: unexpected schema '$SCHEMA' (expected engram.session/2)"
  exit 1
fi
echo "OK: schema=$SCHEMA"

echo "== 3. Running sidecar processes =="
ps -eo pid,lstart,command | grep -E "[m]ain\.mjs" || echo "none (Antigravity will spawn fresh on next open)"

echo "== 4. Sidecar E2E + unit tests =="
node --test \
  "$ROOT/integrations/antigravity/engram-sidebar/hooks/"*.test.mjs \
  "$ROOT/integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/sidecar"*.test.mjs
