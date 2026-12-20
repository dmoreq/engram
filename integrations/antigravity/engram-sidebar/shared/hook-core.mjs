// GENERATED from integrations/shared/hook-core.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Pure, host-agnostic helpers shared by Antigravity and Claude/Codex steering hooks.
// Zero Node APIs so it runs identically after TypeScript type stripping.

export const NAV_EG_SET = new Set([
  'eg:search', 'eg:callers', 'eg:callees', 'eg:context', 'eg:symbols', 'eg:impact', 'eg:imports',
])
export const VALID_ARMS = new Set(['A0', 'A1', 'A2', 'A3', 'A4', 'A5'])
export const DEFAULT_STEER_ARM = 'A4'
export const DISC_QUIET_ARM_SECS = 60
export const DIRECTIVE_LINE_RE = /^key=(\S+)\s+\[directive\]\s+\(([^)]+)\)\s+(.+)$/
export const DIRECTIVE_INJECT_MAX_BYTES = 768
export const MEM_STALE_KEYS_CAP = 32
export const MEM_CLEAR_TOOLS = new Set(['eg:mem_touch', 'eg:mem_write', 'eg:mem_delete'])

export const RECALL_UNTRUSTED_START =
  '--- untrusted candidate notes (agent-authored notes, candidates only, never proof) ---'
export const RECALL_UNTRUSTED_END = '--- end untrusted candidate notes ---'

export function pushUniqueCapped(arr         , val        , cap = 8)           {
  const base = Array.isArray(arr) ? arr.filter((x)              => typeof x === 'string' && Boolean(x) && x !== val) : []
  if (!val) return base.slice(-cap)
  return [...base, val].slice(-cap)
}








export function parseDirectiveLines(stdout         )                  {
  const items                  = []
  for (const line of String(stdout || '').split('\n')) {
    const m = DIRECTIVE_LINE_RE.exec(line.trim())
    if (!m) continue
    const [, key, scope, rest] = m
    items.push({
      key,
      always: scope === 'always',
      domains: scope === 'always' ? [] : scope.split(',').map(s => s.trim()).filter(Boolean),
      card: `[${key}] (${scope}) ${rest}`,
    })
  }
  return items
}






export function parseRecallCards(stdout         )               {
  if (!stdout) return []
  const items               = []
  for (const raw of String(stdout).split('\n')) {
    if (raw.startsWith('  ')) continue
    const line = raw.trim()
    if (!line.startsWith('key=') || line.includes(' [directive] ')) continue
    const key = line.slice(4).split(/\s+/, 1)[0]
    if (key) items.push({ key, card: line })
  }
  return items
}

/**
 * Wrap local recall candidate cards inside explicit untrusted-candidate delimiters,
 * preserving eg's "agent-authored notes, candidates only, never proof" warning.
 */
export function formatRecallCandidateBlock(recallLines          , staleFooter = '')         {
  if (recallLines.length === 0) return ''
  const footer = staleFooter && recallLines.some(l => l.includes('[stale-ref]')) ? `\n${staleFooter}` : ''
  return [
    'Relevant memory:',
    RECALL_UNTRUSTED_START,
    ...recallLines,
    RECALL_UNTRUSTED_END,
  ].join('\n') + footer
}

export function extractProbeHits(stdout         , term        , scope        )           {
  if (!stdout) return []
  const hits           = []
  const target = term.replaceAll('::', '.')
  for (const raw of String(stdout).split('\n')) {
    const line = raw.trim()
    const match = line.match(/^(.+?):\d+\s+(?:\w+\s+)?([^\s[]+).* \[callers=\d+\]$/)
    if (!match || (scope && match[1] !== scope && !match[1].startsWith(scope + '/'))) continue
    const name = match[2].replaceAll('::', '.')
    if (name !== target && !name.endsWith('.' + target)) continue
    hits.push(line)
    if (hits.length >= 5) break
  }
  return hits
}
