#!/usr/bin/env bash
# Transpile shared sidebar TypeScript modules into pure ES2022 `.mjs` files inside
# each host adapter folder (plugins cannot import outside their own folder).
# Runtime `.mjs` modules are copied with relative `.ts` specifiers rewritten to `.mjs`.
# `--check` fails on byte drift or stale generated `.ts` copies.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SHARED="$ROOT/integrations/shared"
CORE_MODULES=(session-view.ts tokens.ts ledger.ts steer.ts feed.ts format.ts evidence.ts controller.ts session-scope.ts hook-core.ts)
HOOK_MODULES=(ledger.ts steer.ts hook-core.ts)
RUNTIME_MODULES=(tail-cache.mjs eg-runner.mjs)
TARGETS=(
  "$ROOT/integrations/antigravity/engram-sidebar/shared:core+runtime"
  "$ROOT/integrations/hooks/shared:hooks"
)

MODE="${1:-sync}"

emit_transpiled() {
  local src_file="$1"
  local rel_label="$2"
  node --no-warnings=ExperimentalWarning --input-type=module - "$src_file" "$rel_label" <<'NODE'
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';

const [srcPath, relLabel] = process.argv.slice(2);
const raw = readFileSync(srcPath, 'utf8');
let out;
if (srcPath.endsWith('.ts')) {
  out = stripTypeScriptTypes(raw, { mode: 'strip' });
} else {
  out = raw;
}
out = out.replace(
  /((?:import|export)\s+(?:type\s+)?(?:\{[^}]*\}|\*\s+as\s+[A-Za-z0-9_$]+|[A-Za-z0-9_$]+)\s+from\s+['"]\.\/[^'"]+)\.ts(['"])/g,
  '$1.mjs$2',
).replace(/[ \t\u00A0]+$/gm, '');
const header = `// GENERATED from ${relLabel} by scripts/sync-sidebar-view.sh. Do not edit.\n`;
process.stdout.write(header + out);
if (!out.endsWith('\n')) process.stdout.write('\n');
NODE
}

status=0
for entry in "${TARGETS[@]}"; do
  dir="${entry%:*}"
  kind="${entry##*:}"
  if [ "$kind" = "hooks" ]; then
    modules=("${HOOK_MODULES[@]}")
  else
    modules=("${CORE_MODULES[@]}")
  fi

  if [ "$MODE" != "--check" ]; then
    mkdir -p "$dir"
    # Remove any stale generated `.ts` copies left over from pre-transpile syncs.
    rm -f "$dir"/*.ts
  else
    shopt -s nullglob
    stale_ts=("$dir"/*.ts)
    shopt -u nullglob
    for stale in ${stale_ts[@]+"${stale_ts[@]}"}; do
      echo "stale generated .ts: $stale (run scripts/sync-sidebar-view.sh)" >&2
      status=1
    done
  fi

  for module in "${modules[@]}"; do
    out_name="${module%.ts}.mjs"
    target="$dir/$out_name"
    expected="$(emit_transpiled "$SHARED/$module" "integrations/shared/$module")"
    if [ "$MODE" = "--check" ]; then
      if [ ! -f "$target" ] || [ "$(cat "$target" 2>/dev/null)" != "$expected" ]; then
        echo "drift: $target (run scripts/sync-sidebar-view.sh)" >&2
        status=1
      fi
    else
      printf '%s\n' "$expected" > "$target"
    fi
  done

  if [ "$kind" = "core+runtime" ]; then
    for module in "${RUNTIME_MODULES[@]}"; do
      target="$dir/$module"
      expected="$(emit_transpiled "$SHARED/runtime/$module" "integrations/shared/runtime/$module")"
      if [ "$MODE" = "--check" ]; then
        if [ ! -f "$target" ] || [ "$(cat "$target" 2>/dev/null)" != "$expected" ]; then
          echo "drift: $target (run scripts/sync-sidebar-view.sh)" >&2
          status=1
        fi
      else
        printf '%s\n' "$expected" > "$target"
      fi
    done
  fi
done
exit "$status"
