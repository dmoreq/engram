// Host-agnostic view model for the engram sidebar ("Story" / Soft One design).
// Input: the `engram.session/2` document from `eg session --json`.
// Pure functions only: no host API, no I/O. Thresholds, windows, and tabs
// live here; palette tokens live in `tokens.ts` and `styles.css`.

import type { Hue, Level } from './tokens.ts'
import { formatTokens } from './format.ts'
import { compressionRatio, FOLLOW_UP, MIN_SAMPLE, proofOf } from './evidence.ts'
import type { EgMeasured, Proof } from './evidence.ts'
import { ageShort, liveOf } from './feed.ts'
import type { Live, Recent } from './feed.ts'
import { discoveryCalls } from './ledger.ts'
import type { Entry } from './ledger.ts'

export type { Level }
export const SESSION_SCHEMA = 'engram.session/2'

export const THRESHOLDS = {
  reliabilityPct: 95, // below: warn
  stalePct: 10, // above: warn
  p95Ms: 500, // above: warn
  minDeltaBase: 5, // smaller previous bases show a raw count, not a percent
} as const

export type WindowId = 'session' | '1h' | '24h' | '7d' | '30d'
export const WINDOWS: { id: WindowId; label: string; secs: number | null }[] = [
  { id: 'session', label: 'Session', secs: null },
  { id: '1h', label: '1h', secs: 3600 },
  { id: '24h', label: '24h', secs: 86400 },
  { id: '7d', label: '7d', secs: 604800 },
  { id: '30d', label: '30d', secs: 30 * 86400 },
]

export type TabId = 'overview' | 'evidence' | 'engine' | 'tools'
export const TABS: { id: TabId; label: string }[] = [
  { id: 'overview', label: 'Overview' },
  { id: 'evidence', label: 'Evidence' },
  { id: 'engine', label: 'Engine' },
  { id: 'tools', label: 'Tools' },
]

export type EngineState = {
  index?: {
    exists?: boolean
    files?: number
    symbols?: number
    edges?: number
    resolved_edges?: number
    unresolved_internal?: number
    parse_errors?: number
    stale_files?: number
    db_bytes?: number
    built_at?: string | null
    schema_version?: number
    building?: boolean
    corrupt?: boolean
    working_tree_dirty?: boolean | null
    orphans?: number
  }
  judge?: {
    available?: boolean
    registry_ok?: boolean
    embedded?: number
    eligible?: number
    stale?: number
    cache_bytes?: number
    by_lang?: Record<string, { embedded: number; eligible: number }>
    embed_status?: {
      state?: string
      lang?: string | null
      done?: number
      total?: number
      sym_per_sec?: number
      last_error?: string | null
    } | null
  }
  memory?: {
    exists?: boolean
    notes?: number
    kind_mix?: Record<string, number>
    db_bytes?: number
    corrupt?: boolean
    valid?: number
    changed?: number
    lost?: number
    stale_keys?: string[]
  }
}

export type PendingItem = {
  id: string
  k: string
  startedMs: number
  sub?: boolean
}

/** Start timestamp (Unix seconds) for a window; `session` starts at the session. */
export function windowSince(id: WindowId, sessionStart: number, now: number): number {
  const secs = WINDOWS.find(w => w.id === id)?.secs ?? null
  return secs === null ? sessionStart : now - secs
}

export type ToolStat = {
  tool: string
  calls: number
  errors: number
  misses: number
  stale: number
  miss_rate_pct: number
  items?: number
  p50_ms: number | null
  p95_ms: number | null
  saved_tokens: number
}

export type TimelineBucket = {
  t: number
  calls: number
  errors: number
  saved_tokens: number
  graph?: number
  reuse?: number
  memory?: number
}

export type SessionDoc = {
  schema: string
  engram_version?: string
  generated_at?: number
  calls: number
  errors: number
  misses: number
  stale: number
  reliability_pct: number
  miss_rate_pct: number
  stale_rate_pct: number
  p50_ms: number | null
  p95_ms: number | null
  saved_tokens: number
  net_saved_tokens?: number
  src_bytes?: number
  out_bytes?: number
  saved_dollars: { low: number; high: number }
  previous?: {
    calls: number
    saved_tokens: number
    reliability_pct: number
    p95_ms: number | null
    stale?: number
    stale_rate_pct?: number
  } | null
  timeline?: TimelineBucket[]
  funnel?: { ok: number; empty_miss: number; ambiguous: number; errors: number; stale: number; truncated: number }
  elsewhere?: { calls: number; repos: { name: string; calls: number }[] }
  index?: { symbols?: number; stale_files?: number | null } | null
  engine?: EngineState | null
  measured?: EgMeasured | null
  scope?: { repo?: string; agent?: string | null; since?: number | null; window?: string }
  recent?: Recent[]
  tools: ToolStat[]
  pillars: { pillar: string; calls: number; saved_tokens: number; share_pct?: number }[]
}

/** ASCII cue next to a level so state is never colour-only. */
export const CUE: Record<Level, string> = { ok: '+', warn: '!', bad: 'x', idle: '' }
export type Delta = { text: string; level: Level }
export type Headline = { label: string; value: string; unit: string; caption: string }
export type Segment = { key: string; label: string; count: number; pct: number; level: Level }
export type Row = { name: string; calls: number; saved: string; savedTokens: number; abbr: string; sharePct: number; level: Level }
export type Chip = { label: string; value: string; level: Level }
export type ToolRow = Row & { chips: Chip[]; detail: { label: string; value: string }[]; detailLine: string }
export type Adoption = { pct: number | null; engram: number; discovery: number }
export type Pillar = {
  key: string
  label: string
  hue: Hue
  calls: number
  sharePct: number
  saved: string
  savedTokens: number
  items: number
  level: Level
}
export type Bar = {
  calls: number
  errors: number
  hCalls: number
  hErrors: number
  graph?: number
  reuse?: number
  memory?: number
}
export type Activity = {
  bars: Bar[]
  saved: number[]
  peak: number
  peakAt: string
  rate: string
  from: string
  to: string
  summary: string
}
export type AttentionAction = 'rebuild' | 'tab-evidence'
export type AttentionItem = {
  id: string
  badge: string
  level: Level
  title: string
  detail: string
  action: AttentionAction
  actionLabel: string
}
export type Swimlanes = {
  engram: { posPct: number; tool: string }[]
  grep: { posPct: number; secondLook: boolean }[]
  edits: { posPct: number }[]
  secondLookCount: number
  grepCount: number
  editCount: number
  chatAdoptionPct: number | null
  spanLabel: string
}
export type PeriodDelta = {
  name: string
  val: string
  note: string
  level: Level
  direction: 'up' | 'down' | 'flat'
}
export type ProjectShare = { name: string; calls: number; current?: boolean }
export type EvidenceSummary = {
  egAvgTok: number | null
  shAvgTok: number | null
  sizeFactor: string
  egP50Ms: number | null
  shP50Ms: number | null
  speedFactor: string
  srcBytes: number
  outBytes: number
  compressionBlocks: number | null
  compressionRatioVal: number | null
}
export type Kind = 'ready' | 'elsewhere' | 'waiting'

export type ViewModel = {
  kind: Kind
  status: { level: Level; count: number; label: string }
  updated: string
  saved: Headline & { delta: Delta | null }
  adoption: Headline & { pct: number }
  pillars: Pillar[]
  attention: AttentionItem[]
  swimlanes: Swimlanes
  deltas: PeriodDelta[]
  projects: ProjectShare[]
  evidence: EvidenceSummary
  index?: { symbols: number; staleFiles: number | null } | null
  engine?: EngineState | null
  netSavedTokens?: number
  srcBytes?: number
  outBytes?: number
  dupCount?: number
  truncCount?: number
  staleCalls?: number
  subagentCount?: number
  pending?: PendingItem[]
  directivesInjected?: number
  recallsInjected?: number
  baseline: string
  live: Live
  proof: Proof | null
  elsewhereRepos: { name: string; calls: number }[]
  activity: Activity
  outcomes: Segment[]
  tools: ToolRow[]
  footer: string
}

export type ViewOptions = {
  ledger?: Entry[]
  now?: number
  maxTools?: number
  pending?: PendingItem[]
  subagentCount?: number
  directivesInjected?: number
  recallsInjected?: number
}

export function parseSessionDoc(text: string): SessionDoc | null {
  try {
    const doc = JSON.parse(text) as SessionDoc
    return doc?.schema === SESSION_SCHEMA ? doc : null
  } catch {
    return null
  }
}

export { formatTokens }

const pct = (n: number | undefined) => `${(n ?? 0).toFixed(1)}%`
const ms = (n: number | null | undefined) => (n == null ? '-' : `${Math.round(n)} ms`)
const msShort = (n: number | null | undefined) => (n == null ? '-' : n < 10 ? `${n.toFixed(1)}` : `${Math.round(n)}`)
const clock = (t: number) => new Date(t * 1000).toTimeString().slice(0, 5)
const stamp = (t: number, long: boolean) => {
  const d = new Date(t * 1000)
  return long ? `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${clock(t)}` : clock(t)
}
const repoBase = (p: string | undefined): string => {
  if (!p) return 'this repo'
  const parts = p.replace(/\/+$/, '').split('/').filter(Boolean)
  return parts[parts.length - 1] || 'this repo'
}

export const BASELINE = 'vs prev'

const NAVIGATION_TOOLS = new Set(['arch', 'search', 'context', 'callers', 'callees', 'symbols', 'impact', 'imports'])
const DIAGNOSTIC_EG = new Set(['session', 'usage', 'stats', 'doctor', 'dashboard', 'other', 'build'])
const TOOL_ABBR: Record<string, string> = {
  context: 'CX',
  impact: 'IM',
  search: 'SE',
  reuse: 'RE',
  mem_query: 'MQ',
  mem_write: 'MW',
  mem_get: 'MG',
  mem_touch: 'MT',
  mem_export: 'MX',
  callers: 'CA',
  callees: 'CE',
  symbols: 'SY',
  imports: 'IP',
  arch: 'AR',
  build: 'BU',
}

function abbrOf(tool: string): string {
  return TOOL_ABBR[tool] ?? tool.replace(/[^a-zA-Z0-9]/g, '').slice(0, 2).toUpperCase().padEnd(2, '?')
}

function delta(cur: number, prev: number | undefined, prevCalls?: number): Delta | null {
  if (prev === undefined || prevCalls === 0) return null
  if (prev < THRESHOLDS.minDeltaBase) return { text: `was ${formatTokens(prev)}`, level: 'idle' }
  const change = (100 * (cur - prev)) / prev
  if (Math.abs(change) < 0.5) return { text: '0%', level: 'idle' }
  if (change >= 500) {
    const mult = cur / prev
    const label = mult >= 10 ? `${Math.round(mult)}\u00D7` : `${mult.toFixed(1).replace(/\.0$/, '')}\u00D7`
    return { text: label, level: 'ok' }
  }
  return { text: `${change > 0 ? '+' : ''}${change.toFixed(0)}%`, level: change > 0 ? 'ok' : 'warn' }
}

function funnelSegments(doc: SessionDoc): Segment[] {
  const f = doc.funnel
  if (!f) return []
  const total = f.ok + f.empty_miss + f.ambiguous + f.errors
  const seg = (key: string, label: string, count: number, level: Level): Segment => ({
    key, label, count, level, pct: total === 0 ? 0 : (100 * count) / total,
  })
  return [
    seg('ok', 'Found it', f.ok, 'ok'),
    seg('miss', 'Missed', f.empty_miss, 'warn'),
    seg('ambiguous', 'Not sure', f.ambiguous, 'idle'),
    seg('errors', 'Blocked', f.errors, 'bad'),
  ].filter(s => s.count > 0)
}

function toolChips(t: ToolStat): Chip[] {
  const chips: Chip[] = [{ label: 'calls', value: String(t.calls), level: 'idle' }]
  if ((t.misses ?? 0) > 0) chips.push({ label: 'miss', value: String(t.misses), level: 'warn' })
  if ((t.errors ?? 0) > 0) chips.push({ label: 'err', value: String(t.errors), level: 'bad' })
  if ((t.stale ?? 0) > 0) chips.push({ label: 'stale', value: String(t.stale), level: 'warn' })
  return chips
}

function toolDetail(t: ToolStat): { label: string; value: string }[] {
  return [
    { label: 'p50 / p95', value: `${ms(t.p50_ms)} / ${ms(t.p95_ms)}` },
    { label: 'Miss', value: `${t.misses ?? 0} (${pct(t.miss_rate_pct)})` },
    { label: 'Errors', value: String(t.errors ?? 0) },
    { label: 'Stale', value: String(t.stale ?? 0) },
  ]
}

function toolDetailLine(t: ToolStat): string {
  const parts = [`Time p50 / p95 ${msShort(t.p50_ms)} / ${msShort(t.p95_ms)} ms`, `missed ${Math.round(t.miss_rate_pct ?? 0)}%`]
  if ((t.errors ?? 0) > 0) parts.push(`${t.errors} failed`)
  if ((t.stale ?? 0) > 0) parts.push(`${t.stale} stale`)
  return parts.join(' \u00B7 ')
}

export function scopeLabel(doc: SessionDoc): string {
  const since = doc.scope?.since
  const at = typeof since === 'number' ? clock(since) : ''
  return [doc.scope?.agent ?? '', at === '' ? '' : `since ${at}`].filter(Boolean).join(' / ')
}

export function ageLabel(generatedAt: number | undefined, now: number): string {
  if (generatedAt === undefined) return ''
  const secs = Math.max(0, now - generatedAt)
  return secs < 90 ? `${secs}s ago` : `${Math.round(secs / 60)}m ago`
}

export function adoption(engramCalls: number, discovery: number): Adoption {
  const total = engramCalls + discovery
  return { pct: total === 0 ? null : (100 * engramCalls) / total, engram: engramCalls, discovery }
}

const PILLARS: { key: string; label: string; hue: Hue; match: (tool: string) => boolean }[] = [
  { key: 'graph', label: 'Graph', hue: 'accent', match: t => ['arch', 'callers', 'callees', 'context', 'impact', 'imports', 'symbols'].includes(t) },
  { key: 'reuse', label: 'Reuse', hue: 'accent60', match: t => t === 'search' || t === 'reuse' },
  { key: 'memory', label: 'Memory', hue: 'accent30', match: t => t.startsWith('mem_') },
]

function pillarsOf(doc: SessionDoc): Pillar[] {
  const sums = PILLARS.map(p => {
    const rows = doc.tools.filter(t => p.match(t.tool))
    return {
      p,
      calls: rows.reduce((n, t) => n + t.calls, 0),
      saved: rows.reduce((n, t) => n + t.saved_tokens, 0),
      items: rows.reduce((n, t) => n + (t.items ?? 0), 0),
    }
  })
  const total = Math.max(1, sums.reduce((n, x) => n + x.calls, 0))
  return sums.map(({ p, calls, saved, items }) => ({
    key: p.key,
    label: p.label,
    hue: p.hue,
    calls,
    sharePct: (100 * calls) / total,
    saved: `${formatTokens(saved)} tok`,
    savedTokens: saved,
    items,
    level: (calls > 0 ? 'ok' : 'idle') as Level,
  }))
}

function dollars(d: SessionDoc['saved_dollars'] | undefined): string {
  if (!d || d.high <= 0) return ''
  if (d.high < 0.01) return '<$0.01'
  const f = (v: number) => (v < 1 ? v.toFixed(2) : v.toFixed(1))
  return `about $${f(d.low)}\u2013${f(d.high)}`
}

function activity(doc: SessionDoc): Activity {
  const timeline = doc.timeline ?? []
  const peak = Math.max(1, ...timeline.map(b => b.calls))
  const bars: Bar[] = timeline.map(b => ({
    calls: b.calls,
    errors: b.errors,
    hCalls: b.calls / peak,
    hErrors: Math.min(b.errors, b.calls) / peak,
    ...(typeof b.graph === 'number' ? { graph: b.graph } : {}),
    ...(typeof b.reuse === 'number' ? { reuse: b.reuse } : {}),
    ...(typeof b.memory === 'number' ? { memory: b.memory } : {}),
  }))
  const first = timeline[0]?.t
  const to = doc.generated_at
  const peakBucket = timeline.find(b => b.calls === peak && peak > 0)
  const minutes = first === undefined || to === undefined ? 0 : (to - first) / 60
  const long = minutes > 24 * 60
  return {
    bars,
    peak,
    saved: timeline.map(b => b.saved_tokens ?? 0),
    peakAt: peakBucket === undefined ? '' : stamp(peakBucket.t, long),
    rate: minutes >= 1 ? `${(doc.calls / minutes).toFixed(1)}/min` : '',
    from: first === undefined ? '' : stamp(first, long),
    to: to === undefined ? '' : stamp(to, long),
    summary: `${doc.calls} calls, peak ${peak}`,
  }
}

function toolRows(doc: SessionDoc, max: number): ToolRow[] {
  const savedTotal = Math.max(1, doc.saved_tokens)
  return [...(doc.tools ?? [])]
    .sort((a, b) => b.saved_tokens - a.saved_tokens || b.calls - a.calls || a.tool.localeCompare(b.tool))
    .slice(0, max)
    .map(t => ({
      name: t.tool,
      abbr: abbrOf(t.tool),
      calls: t.calls,
      saved: formatTokens(t.saved_tokens),
      savedTokens: t.saved_tokens,
      sharePct: (100 * t.saved_tokens) / savedTotal,
      level: ((t.errors ?? 0) > 0 ? 'bad' : (t.miss_rate_pct ?? 0) >= 40 ? 'warn' : 'ok') as Level,
      chips: toolChips(t),
      detail: toolDetail(t),
      detailLine: toolDetailLine(t),
    }))
}

function attentionOf(doc: SessionDoc): AttentionItem[] {
  const items: AttentionItem[] = []
  const idx = doc.engine?.index
  const staleFiles = idx?.stale_files ?? doc.index?.stale_files ?? 0
  if (idx?.exists === false) {
    items.push({
      id: 'index-missing',
      badge: 'ix',
      level: 'warn',
      title: 'The index is not built yet',
      detail: 'Build once so graph queries can answer',
      action: 'rebuild',
      actionLabel: 'Rebuild index',
    })
  } else if (idx?.corrupt) {
    items.push({
      id: 'index-corrupt',
      badge: 'ix',
      level: 'bad',
      title: 'The index needs a rebuild',
      detail: 'The stored index file could not be read',
      action: 'rebuild',
      actionLabel: 'Rebuild index',
    })
  } else if (staleFiles > 0) {
    items.push({
      id: 'index-stale',
      badge: 'ix',
      level: 'warn',
      title: 'The index is a little stale',
      detail: `${staleFiles} ${staleFiles === 1 ? 'file' : 'files'} changed since the last build`,
      action: 'rebuild',
      actionLabel: 'Rebuild index',
    })
  }

  return items.slice(0, 3)
}

function clampPos(t: number, start: number, span: number): number {
  const raw = 3 + ((t - start) / span) * 94
  return Math.max(3, Math.min(97, Math.round(raw * 10) / 10))
}

function spanText(spanSecs: number): string {
  if (spanSecs < 90) return 'last minute'
  if (spanSecs < 5400) return `last ${Math.round(spanSecs / 60)} minutes`
  if (spanSecs < 36 * 3600) return `last ${Math.round(spanSecs / 3600)} hours`
  return `last ${Math.round(spanSecs / 86400)} days`
}

function swimlanesOf(doc: SessionDoc, ledger: Entry[], since: number, now: number): Swimlanes {
  const recent = (doc.recent ?? []).filter(r => r.t >= since)
  const inWin = ledger.filter(e => e.t >= since)
  const ledgerEngram = inWin
    .filter(e => e.k.startsWith('eg:') && !DIAGNOSTIC_EG.has(e.k.slice(3)))
    .map(e => ({ t: e.t, tool: e.k.slice(3) }))
  const engramRaw = ledgerEngram.length >= recent.length && ledgerEngram.length > 0
    ? ledgerEngram
    : recent.map(r => ({ t: r.t, tool: r.tool }))
  const grepRaw: { t: number; secondLook: boolean }[] = []
  const editsRaw: { t: number }[] = []
  inWin.forEach((e, i) => {
    if (e.k === 'discover' && e.code !== false) {
      // Exact `evidence.ts` second-look rule: discovery within FOLLOW_UP calls after engram nav.
      const prev = inWin.slice(Math.max(0, i - FOLLOW_UP), i)
      const secondLook = prev.some(x => x.k.startsWith('eg:') && NAVIGATION_TOOLS.has(x.k.slice(3)))
      grepRaw.push({ t: e.t, secondLook })
    } else if (e.k === 'edit' && e.code !== false) {
      editsRaw.push({ t: e.t })
    }
  })

  const eSlice = engramRaw.slice(-30)
  const gSlice = grepRaw.slice(-30)
  const xSlice = editsRaw.slice(-30)
  const allTs = [
    ...eSlice.map(r => r.t),
    ...gSlice.map(r => r.t),
    ...xSlice.map(r => r.t),
  ]
  const start = allTs.length > 0 ? Math.min(...allTs) : since > 0 ? since : now - 60
  const end = allTs.length > 1 ? Math.max(...allTs) : Math.max(now, start + 60)
  const span = Math.max(1, end - start)
  const chatTotal = ledgerEngram.length + grepRaw.length

  return {
    engram: eSlice.map(r => ({ posPct: clampPos(r.t, start, span), tool: r.tool })),
    grep: gSlice.map(r => ({ posPct: clampPos(r.t, start, span), secondLook: r.secondLook })),
    edits: xSlice.map(r => ({ posPct: clampPos(r.t, start, span) })),
    secondLookCount: grepRaw.filter(g => g.secondLook).length,
    grepCount: grepRaw.length,
    editCount: editsRaw.length,
    chatAdoptionPct: chatTotal > 0 ? Math.round((100 * ledgerEngram.length) / chatTotal) : null,
    spanLabel: allTs.length > 1 ? spanText(span) : 'this chat',
  }
}

function deltasOf(doc: SessionDoc): PeriodDelta[] {
  const prev = doc.previous
  if (!prev || prev.calls === 0) return []
  const out: PeriodDelta[] = []

  const callDiff = doc.calls - prev.calls
  out.push({
    name: 'Calls',
    val: callDiff === 0 ? '0' : `${callDiff > 0 ? '\u25B2' : '\u25BC'} ${Math.abs(callDiff)}`,
    note: `vs ${prev.calls} before`,
    level: callDiff > 0 ? 'ok' : 'idle',
    direction: callDiff > 0 ? 'up' : callDiff < 0 ? 'down' : 'flat',
  })

  const savedDiff = doc.saved_tokens - prev.saved_tokens
  if (prev.saved_tokens >= THRESHOLDS.minDeltaBase) {
    const pctDiff = Math.round((100 * savedDiff) / prev.saved_tokens)
    out.push({
      name: 'Saved',
      val: pctDiff === 0 ? '0%' : `${pctDiff > 0 ? '\u25B2' : '\u25BC'} ${Math.abs(pctDiff)}%`,
      note: savedDiff === 0 ? 'same as before' : `${formatTokens(Math.abs(savedDiff))} ${savedDiff > 0 ? 'more' : 'less'}`,
      level: pctDiff > 0 ? 'ok' : pctDiff < 0 ? 'warn' : 'idle',
      direction: pctDiff > 0 ? 'up' : pctDiff < 0 ? 'down' : 'flat',
    })
  } else {
    out.push({
      name: 'Saved',
      val: savedDiff === 0 ? '0' : `${savedDiff > 0 ? '\u25B2' : '\u25BC'} ${formatTokens(Math.abs(savedDiff))}`,
      note: `was ${formatTokens(prev.saved_tokens)}`,
      level: savedDiff > 0 ? 'ok' : savedDiff < 0 ? 'warn' : 'idle',
      direction: savedDiff > 0 ? 'up' : savedDiff < 0 ? 'down' : 'flat',
    })
  }

  const relDiff = Math.round((doc.reliability_pct - prev.reliability_pct) * 10) / 10
  out.push({
    name: 'Reliable',
    val: relDiff === 0 ? '0 pts' : `${relDiff > 0 ? '\u25B2' : '\u25BC'} ${Math.abs(relDiff)} pts`,
    note: `from ${prev.reliability_pct.toFixed(1)}%`,
    level: relDiff > 0 ? 'ok' : relDiff < 0 ? 'warn' : 'idle',
    direction: relDiff > 0 ? 'up' : relDiff < 0 ? 'down' : 'flat',
  })

  if (typeof prev.stale_rate_pct === 'number') {
    const staleDiff = Math.round(((doc.stale_rate_pct ?? 0) - prev.stale_rate_pct) * 10) / 10
    out.push({
      name: 'Out of date',
      val: staleDiff === 0 ? '0 pts' : `${staleDiff > 0 ? '\u25B2' : '\u25BC'} ${Math.abs(staleDiff)} pts`,
      note: staleDiff < 0 ? 'fewer stale answers' : staleDiff > 0 ? 'more stale answers' : 'same as before',
      level: staleDiff < 0 ? 'ok' : staleDiff > 0 ? 'warn' : 'idle',
      direction: staleDiff > 0 ? 'up' : staleDiff < 0 ? 'down' : 'flat',
    })
  }

  return out
}

function projectsOf(doc: SessionDoc): ProjectShare[] {
  const list: ProjectShare[] = []
  if (doc.calls > 0) {
    list.push({ name: repoBase(doc.scope?.repo), calls: doc.calls, current: true })
  }
  const others = (doc.elsewhere?.repos ?? [])
    .filter(r => r.calls > 0)
    .map(r => ({ name: r.name, calls: r.calls }))
    .sort((a, b) => b.calls - a.calls || a.name.localeCompare(b.name))
  return [...list, ...others]
}

function formatFactor(ratio: number): string {
  return ratio >= 10 ? `${Math.round(ratio)}\u00D7` : `${ratio.toFixed(1).replace(/\.0$/, '')}\u00D7`
}

function evidenceOf(doc: SessionDoc, ledger: Entry[], since: number, proof: Proof | null, srcBytes: number, outBytes: number): EvidenceSummary {
  const egRow = proof?.sizes.find(s => s.key === 'engram')
  const shRow = proof?.sizes.find(s => s.key === 'discover')
  const egAvgTok = egRow && egRow.calls > 0 ? egRow.avg : null
  const shAvgTok = shRow && shRow.calls > 0 ? shRow.avg : null
  const sizeFactor =
    egRow && shRow && egRow.calls >= MIN_SAMPLE && shRow.calls >= MIN_SAMPLE && egRow.avg > 0 && shRow.avg > egRow.avg
      ? formatFactor(shRow.avg / egRow.avg)
      : ''

  const inWin = ledger.filter(e => e.t >= since)
  const p50 = (xs: number[]) => (xs.length === 0 ? null : [...xs].sort((a, b) => a - b)[Math.floor((xs.length - 1) / 2)]!)
  const egHostLats = inWin.filter(e => e.k.startsWith('eg:') && !DIAGNOSTIC_EG.has(e.k.slice(3)) && e.ms !== undefined).map(e => e.ms!)
  const shHostLats = inWin.filter(e => e.k === 'discover' && e.ms !== undefined).map(e => e.ms!)
  const egMeasuredMs = doc.measured?.p50_ms ?? null
  const egP50Ms = egMeasuredMs ?? p50(egHostLats) ?? doc.p50_ms ?? null
  const egLatCount = egMeasuredMs != null ? (doc.measured?.calls ?? doc.calls) : egHostLats.length > 0 ? egHostLats.length : doc.calls
  const shP50Ms = shHostLats.length >= MIN_SAMPLE ? p50(shHostLats) : null
  const speedFactor =
    egLatCount >= MIN_SAMPLE && egP50Ms != null && shP50Ms != null && egP50Ms > 0 && shP50Ms > egP50Ms
      ? formatFactor(shP50Ms / egP50Ms)
      : ''

  const ratio = compressionRatio(srcBytes, outBytes)
  const compressionRatioVal = ratio != null && ratio >= 2 ? Math.round(ratio) : null
  const compressionBlocks = compressionRatioVal != null ? Math.min(14, Math.max(2, compressionRatioVal)) : null

  return {
    egAvgTok,
    shAvgTok,
    sizeFactor,
    egP50Ms,
    shP50Ms,
    speedFactor,
    srcBytes,
    outBytes,
    compressionBlocks,
    compressionRatioVal,
  }
}

function updatedOf(doc: SessionDoc, now: number): string {
  const age = ageLabel(doc.generated_at, now)
  return [age === '' ? '' : `updated ${age}`, `${doc.calls} calls`].filter(Boolean).join(' \u00B7 ')
}

function footerOf(doc: SessionDoc, now: number): string {
  const age = ageLabel(doc.generated_at, now)
  return [scopeLabel(doc), doc.engram_version ? `eg ${doc.engram_version}` : '', age].filter(Boolean).join('  |  ')
}

export function toViewModel(doc: SessionDoc, opts: ViewOptions = {}): ViewModel {
  const now = opts.now ?? Math.floor(Date.now() / 1000)
  const since = doc.scope?.since ?? 0
  const ledger = opts.ledger ?? []
  const discovery = discoveryCalls(ledger, since)
  const prev = doc.previous ?? undefined
  const ad = adoption(doc.calls, discovery)
  const live = liveOf(doc.recent, ledger, now)
  const attention = attentionOf(doc)
  const level: Level = attention.some(a => a.level === 'bad')
    ? 'bad'
    : attention.length > 0
      ? 'warn'
      : doc.calls === 0
        ? 'idle'
        : 'ok'
  const label = attention.length > 0 ? `${attention.length} to check` : doc.calls === 0 ? '' : 'OK'
  const status = { level, count: attention.length, label }
  const kind: Kind = doc.calls > 0 ? 'ready' : (doc.elsewhere?.calls ?? 0) > 0 ? 'elsewhere' : 'waiting'
  const elsewhereRepos = kind === 'elsewhere' ? (doc.elsewhere?.repos ?? []).map(r => ({ name: r.name, calls: r.calls })) : []
  const index = doc.index && typeof doc.index.symbols === 'number'
    ? { symbols: doc.index.symbols, staleFiles: doc.index.stale_files ?? null }
    : null
  const recentRows = doc.recent ?? []
  const outBytes = typeof doc.out_bytes === 'number'
    ? doc.out_bytes
    : recentRows.reduce((s, r) => s + (typeof r.output_bytes === 'number' ? r.output_bytes : 0), 0)
  const srcBytes = doc.src_bytes ?? 0
  const dupCount = recentRows.filter(r => Boolean(r.dup)).length
  const truncCount = doc.funnel?.truncated ?? 0
  const staleCalls = doc.funnel?.stale ?? doc.stale ?? 0
  const proof = proofOf(ledger, since, doc.measured)

  return {
    kind,
    status,
    elsewhereRepos,
    baseline: BASELINE,
    updated: updatedOf(doc, now),
    saved: {
      label: 'Saved',
      value: formatTokens(doc.saved_tokens),
      unit: 'tok',
      caption: dollars(doc.saved_dollars),
      delta: delta(doc.saved_tokens, prev?.saved_tokens, prev?.calls),
    },
    adoption: {
      label: 'Adoption',
      value: ad.pct === null ? '-' : `${ad.pct.toFixed(0)}%`,
      unit: '',
      caption: ad.pct === null ? 'no discovery yet' : `${ad.engram} of ${ad.engram + ad.discovery} lookups`,
      pct: ad.pct ?? 0,
    },
    pillars: pillarsOf(doc),
    attention,
    swimlanes: swimlanesOf(doc, ledger, since, now),
    deltas: deltasOf(doc),
    projects: projectsOf(doc),
    evidence: evidenceOf(doc, ledger, since, proof, srcBytes, outBytes),
    index,
    engine: doc.engine ?? null,
    netSavedTokens: doc.net_saved_tokens,
    srcBytes: doc.src_bytes,
    outBytes,
    dupCount,
    truncCount,
    staleCalls,
    subagentCount: opts.subagentCount ?? ledger.filter(e => e.sub).length,
    pending: opts.pending ?? [],
    directivesInjected: opts.directivesInjected ?? 0,
    recallsInjected: opts.recallsInjected ?? 0,
    live,
    proof,
    activity: activity(doc),
    outcomes: funnelSegments(doc),
    tools: toolRows(doc, opts.maxTools ?? 6),
    footer: footerOf(doc, now),
  }
}
