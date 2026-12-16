#!/usr/bin/env bash
# Copy the shared sidebar modules (view model, design tokens) into each host
# adapter folder. A host plugin cannot import outside its own folder, so the
# copies are generated, never edited. `--check` fails when a copy has drifted.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SHARED="$ROOT/integrations/shared"
MODULES=(session-view.ts tokens.ts ledger.ts steer.ts feed.ts format.ts evidence.ts panel-kit.ts panel-overview.ts panel-evidence.ts panel-tools.ts panel-chrome.ts panel-band.ts)
TARGET_DIRS=("$ROOT/integrations/claude-code/engram-sidebar/hooks")

status=0
for dir in "${TARGET_DIRS[@]}"; do
  for module in "${MODULES[@]}"; do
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
done
exit "$status"
