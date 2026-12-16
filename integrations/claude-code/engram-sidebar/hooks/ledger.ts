// GENERATED from integrations/shared/ledger.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Host-side activity ledger: the one signal only an agent host sees. Each entry is a
// kind and a timestamp; command text is never stored. The view model turns the
// ledger into an honest adoption figure and the "did the loop happen" coverage.

/**
 * One host-side call. `n` is the result length in characters and `ms` the time
 * the call took, both measured by the host; `sym` marks a discovery that looked
 * up code (engram could answer it); `h` marks a discovery that got the reminder.
 */
export type Entry = { t: number; k: string; n?: number; ms?: number; sym?: boolean; h?: boolean }

/** Native tools that replace an engram graph query. */
const NATIVE_DISCOVERY = new Set(['Grep', 'Glob'])
const NATIVE_READ = new Set(['Read'])
const NATIVE_EDIT = new Set(['Edit', 'Write', 'MultiEdit', 'NotebookEdit'])
const ENGRAM_PREFIX = 'mcp__engram__'
/** First word of a pipeline that searches the tree for code. */
const SHELL_DISCOVERY = new Set(['rg', 'grep', 'egrep', 'fgrep', 'fd', 'find', 'ag', 'ack'])
/** First word of a command that prints file content. */
const SHELL_READ = new Set(['cat', 'head', 'tail', 'bat', 'less', 'nl'])
const SHELL_PREFIX = new Set(['sudo', 'time', 'nice', 'command', 'builtin', 'exec'])
const SHELL_EDIT = /^(sed|perl)\b.*\s-(\w*i\w*)(\s|$)/
const ENV_ASSIGN = /^[A-Za-z_][A-Za-z0-9_]*=/

export const LEDGER_KEEP_SECS = 7 * 86400
export const LEDGER_MAX = 2000

/** First stage of every pipeline (`a && b | c; d` gives `a`, `b`, `d`): later stages filter output, they do not search. */
function pipelineHeads(command: string): string[][] {
  return command
    .split(/&&|\|\||;|\n/)
    .map(part => part.split('|')[0] ?? '')
    .map(part => part.trim().split(/\s+/).filter(Boolean))
    .filter(words => words.length > 0)
}

function stripPrefix(words: string[]): string[] {
  let i = 0
  while (i < words.length && (ENV_ASSIGN.test(words[i]!) || SHELL_PREFIX.has(words[i]!))) i++
  return words.slice(i)
}

const EG_SUBCOMMANDS = new Set([
  'build', 'callers', 'callees', 'context', 'impact', 'imports', 'symbols', 'search', 'reuse',
  'mem', 'session', 'stats', 'usage', 'doctor', 'unresolved', 'dashboard',
])

/** `eg --root /r mem query x` gives `eg:mem_query`: flag values are skipped by matching known subcommands. */
function egKind(words: string[]): string {
  const at = words.findIndex((w, i) => i > 0 && EG_SUBCOMMANDS.has(w))
  if (at < 0) return 'eg:other'
  const sub = words[at]!
  const next = words[at + 1]
  return sub === 'mem' && next !== undefined ? `eg:mem_${next}` : `eg:${sub}`
}

const NOT_CODE = /\.(md|json|log|txt|ya?ml|toml|lock)\b|node_modules|\/tmp\/|\.git\//

/** A lookup that targets source code, so engram could answer it; false for docs, logs, config, and vendored trees. */
export function isCodeLookup(command: string | undefined): boolean {
  return command === undefined || !NOT_CODE.test(command)
}

/** Kind of a Bash command: `eg:<tool>`, `discover`, `edit`, `read`, or null when it is none of them. */
export function classifyShell(command: string): string | null {
  const heads = pipelineHeads(command).map(stripPrefix).filter(words => words.length > 0)
  const eg = heads.find(words => words[0] === 'eg')
  if (eg !== undefined) return egKind(eg)
  if (heads.some(words => SHELL_DISCOVERY.has(words[0]!) || (words[0] === 'git' && words[1] === 'grep'))) return 'discover'
  if (heads.some(words => SHELL_EDIT.test(words.join(' ')))) return 'edit'
  if (heads.some(words => SHELL_READ.has(words[0]!) || (words[0] === 'sed' && words.includes('-n')))) return 'read'
  return null
}

/** Kind of any tool call the host sees, or null when it does not matter to the ledger. */
export function classifyTool(e: { tool: string; command?: unknown }): string | null {
  if (NATIVE_DISCOVERY.has(e.tool)) return 'discover'
  if (NATIVE_EDIT.has(e.tool)) return 'edit'
  if (NATIVE_READ.has(e.tool)) return 'read'
  if (e.tool.startsWith(ENGRAM_PREFIX)) return `eg:${e.tool.slice(ENGRAM_PREFIX.length)}`
  if (e.tool === 'Bash' && typeof e.command === 'string') return classifyShell(e.command)
  return null
}

/** Append one entry, drop what is older than a week, and keep the newest `LEDGER_MAX`. */
export function record(list: Entry[], kind: string, now: number, extra: Partial<Entry> = {}): Entry[] {
  return [...list.filter(x => x.t > now - LEDGER_KEEP_SECS), { ...extra, t: now, k: kind }].slice(-LEDGER_MAX)
}

/** Add what the host measured after the call returned to the newest entry of that kind. */
export function annotate(list: Entry[], kind: string, patch: Partial<Entry>): Entry[] {
  let at = -1
  for (let i = list.length - 1; i >= 0; i--) if (list[i]!.k === kind && list[i]!.n === undefined) { at = i; break }
  return at < 0 ? list : list.map((x, i) => (i === at ? { ...x, ...patch } : x))
}

export function discoveryCalls(list: Entry[], since: number): number {
  return list.filter(x => x.k === 'discover' && x.t >= since).length
}

export type Share = { covered: number; total: number }
export type Coverage = { memory: boolean | null; search: Share; reuse: Share }

const BEFORE_EDIT = new Set(['search', 'context', 'callers', 'callees', 'symbols', 'impact', 'imports'])
const SEARCH_LOOKBACK = 10
const REUSE_LOOKAHEAD = 15

/** An edit burst is a run of consecutive edit entries; it is one unit of work. */
function bursts(list: Entry[]): { start: number; end: number }[] {
  const out: { start: number; end: number }[] = []
  list.forEach((x, i) => {
    if (x.k !== 'edit') return
    const last = out[out.length - 1]
    if (last !== undefined && last.end === i - 1) last.end = i
    else out.push({ start: i, end: i })
  })
  return out
}

/**
 * Whether the engram loop happened around the edits in this window: memory read
 * before the first edit, a graph or search call before each burst, and a `reuse`
 * after it. A burst with fewer than REUSE_LOOKAHEAD entries after it and no
 * `reuse` yet is pending, so it stays out of the reuse total instead of failing it.
 */
export function workflowCoverage(all: Entry[], since: number): Coverage {
  const list = all.filter(x => x.t >= since)
  const found = bursts(list)
  const kinds = list.map(x => x.k)
  const search: Share = { covered: 0, total: 0 }
  const reuse: Share = { covered: 0, total: 0 }
  for (const b of found) {
    search.total++
    const before = kinds.slice(Math.max(0, b.start - SEARCH_LOOKBACK), b.start)
    if (before.some(k => k.startsWith('eg:') && BEFORE_EDIT.has(k.slice(3)))) search.covered++
    const after = kinds.slice(b.end + 1, b.end + 1 + REUSE_LOOKAHEAD)
    if (after.includes('eg:reuse')) {
      reuse.total++
      reuse.covered++
    } else if (after.length >= REUSE_LOOKAHEAD) reuse.total++
  }
  const first = found[0]
  const memory = first === undefined ? null : kinds.slice(0, first.start).includes('eg:mem_query')
  return { memory, search, reuse }
}
