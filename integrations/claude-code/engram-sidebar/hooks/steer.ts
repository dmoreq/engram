// GENERATED from integrations/shared/steer.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Host-agnostic steering text and the rules for when to show it. Pure: the adapter decides
// where each string goes. The model is never blocked; it reads one short
// reminder after a discovery command, at most once per quiet window.

import { isCodeLookup } from './ledger.ts'
import type { Entry } from './ledger.ts'

/** System-prompt section: where engram fits, in a few lines. */
export const ROUTING = [
  'engram is available for code navigation in this session (tools named mcp__engram__*; when their schemas are deferred, load them with ToolSearch).',
  '- Before writing a helper: `search`. It returns path:line with caller counts, so reuse beats reinvention.',
  '- To find callers, callees, impact or a symbol body: `callers`, `callees`, `impact`, `context`, `symbols` instead of rg + sed chains.',
  '- After editing code: `reuse`. At the start of a task: `mem_query`; after a non-obvious fix: `mem_write`.',
  '- Use rg or sed when engram returns nothing, reports the index as stale, or the target is not source code.',
].join('\n')

export const ROUTING_ID = 'engram-sidebar:routing'

/** The section applies only when the model can reach engram: its tools are offered, or ToolSearch can load them. */
export function offersEngram(tools: readonly string[]): boolean {
  return tools.some(name => name.startsWith('mcp__engram__') || name === 'ToolSearch')
}

const RECENT_ENTRIES = 12
const QUIET_SECS = 120
const NAV_EG = new Set(['eg:search', 'eg:callers', 'eg:callees', 'eg:context', 'eg:symbols', 'eg:impact', 'eg:imports'])

export const HINT =
  'engram: `mcp__engram__search` (pass `terms`, not `query`), `callers` and `context` answer this lookup with path:line and caller counts in one call (load them with ToolSearch if deferred). Fall back to the shell only when engram has no answer.'

/** The reminder to attach to a discovery command's result, or null when it would only be noise. */
export function hintAfter(
  ledger: Entry[], lastHint: number, now: number, command: string | undefined,
): string | null {
  if (!isCodeLookup(command)) return null
  if (now - lastHint < QUIET_SECS) return null
  if (ledger.slice(-RECENT_ENTRIES).some(x => NAV_EG.has(x.k))) return null
  return HINT
}
