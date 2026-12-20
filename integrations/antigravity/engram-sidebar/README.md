# Engram Sidebar for Antigravity

Antigravity plugin bundling lifecycle steering hooks and the `sidecar_sdk` session telemetry pane (`integrations/antigravity/engram-sidebar/`).

## Installation

`./scripts/install.sh` symlinks this directory into `~/.gemini/config/plugins/engram-sidebar` and configures `eg mcp` plus `~/.gemini/antigravity/mcp/engram/` schemas.

## Capabilities

- **4-Tab Session Sidecar (`sidecars/engram_sidebar/`)**: Soft One (`One Light` / `One Dark Pro` toggle) `Overview`, `Evidence`, `Engine`, and `Tools` views over `eg session --json` (`engram.session/2`), with `Session|1h|24h|7d|30d` window pills, live in-flight status, passive memory anchor telemetry, and single-flight `POST /api/build`.
- **Lifecycle Hooks (`hooks.json`, `hooks/hook.mjs`)**:
  - `SessionStart` / `PreInvocation`: injects Turn-0 MCP routing card (when `.engram/index.db` exists), mtime-cached directives, prompt-matched memory recall (preserving `[stale-ref]` tags), and at most `1` orphaned `[broken-ref]` note check per session.
  - `PreToolUse`: soft-redirects pure symbol `rg`/`grep_search` lookups with inline `eg search` results (immediate retry allowed; configurable via `ENGRAM_STEER_ARM=A0..A4`, default `A4`).
  - `PostToolUse` / `Stop`: tracks repo-relative edited files, defers `reuse`/`impact` and stale-memory checks until verification commands, and enforces a one-shot `Stop` backstop (`continuationActive`-safe).

## Diagnostics & Tests

```sh
bash scripts/diagnose-sidecar.sh
bash scripts/sync-sidebar-view.sh --check
node --test integrations/shared/*.test.ts \
  integrations/antigravity/engram-sidebar/hooks/*.test.mjs \
  integrations/antigravity/engram-sidebar/sidecars/engram_sidebar/sidecar*.test.mjs
```
