#!/usr/bin/env bash
# Copy the shared sidebar modules (view model, design tokens) into each host
# adapter folder. A host plugin cannot import outside its own folder, so the
# copies are generated, never edited. `--check` fails when a copy has drifted.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SHARED="$ROOT/integrations/shared"
ALL_MODULES=(session-view.ts tokens.ts ledger.ts steer.ts feed.ts format.ts evidence.ts controller.ts session-scope.ts panel-kit.ts panel-overview.ts panel-evidence.ts panel-engine.ts panel-tools.ts panel-chrome.ts)
CORE_MODULES=(session-view.ts tokens.ts ledger.ts steer.ts feed.ts format.ts evidence.ts controller.ts session-scope.ts)
RUNTIME_MODULES=(tail-cache.mjs eg-runner.mjs)
TARGETS=(
  "$ROOT/integrations/claude-code/engram-sidebar/hooks:all"
  "$ROOT/integrations/antigravity/engram-sidebar/shared:core+runtime"
  "$ROOT/integrations/opencode/engram-sidebar/shared:core+runtime"
)

status=0
for entry in "${TARGETS[@]}"; do
  dir="${entry%:*}"
  kind="${entry#*:}"
  if [ "$kind" = "all" ]; then
    modules=("${ALL_MODULES[@]}")
  else
    modules=("${CORE_MODULES[@]}")
  fi
  if [ "${1:-}" != "--check" ]; then
    mkdir -p "$dir"
  fi
  for module in "${modules[@]}"; do
    target="$dir/$module"
    header="// GENERATED from integrations/shared/$module by scripts/sync-sidebar-view.sh. Do not edit."
    expected="$(printf '%s\n' "$header"; cat "$SHARED/$module")"
    if [ "${1:-}" = "--check" ]; then
      if [ "$(cat "$target" 2>/dev/null)" != "$expected" ]; then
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
      header="// GENERATED from integrations/shared/runtime/$module by scripts/sync-sidebar-view.sh. Do not edit."
      expected="$(printf '%s\n' "$header"; cat "$SHARED/runtime/$module")"
      if [ "${1:-}" = "--check" ]; then
        if [ "$(cat "$target" 2>/dev/null)" != "$expected" ]; then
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
