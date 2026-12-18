// GENERATED from integrations/shared/session-view.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Host-agnostic view model for the engram session dashboard.
// Input: the `engram.session/1` document from `eg session --json`.
// Pure functions only: no host API, no I/O. Every host adapter renders this
// output; thresholds, windows and tabs live here, palette and chart markup in
// `tokens.ts` (terminal fallback) and the `panel-*.ts` Svg builders (desktop).

import type { Hue, Level } from './tokens.ts'
import { formatTokens } from './format.ts'
import { proofOf } from './evidence.ts'
import type { EgMeasured, Proof } from './evidence.ts'
import { ageShort, liveOf } from './feed.ts'
import type { Live, Recent } from './feed.ts'
import { discoveryCalls, impactCoverage, workflowCoverage } from './ledger.ts'
import type { Entry, Share } from './ledger.ts'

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
  }
}

export type InflightState = {
  active: number
  tool?: string
  started_ms?: number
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
  /** Items returned by successful calls; absent from an older `eg`. */
  items?: number
  p50_ms: number | null
  p95_ms: number | null
  saved_tokens: number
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
  saved_dollars: { low: number; high: number }
  previous?: { calls: number; saved_tokens: number; reliability_pct: number; p95_ms: number | null } | null
  timeline?: { t: number; calls: number; errors: number; saved_tokens: number }[]
  funnel?: { ok: number; empty_miss: number; ambiguous: number; errors: number; stale: number; truncated: number }
  anomalies?: { severity: string; signal: string; action: string }[]
  elsewhere?: { calls: number; repos: { name: string; calls: number }[] }
  outdated_servers?: number
  index?: { symbols?: number; stale_files?: number | null } | null
  engine?: EngineState | null
  measured?: EgMeasured | null
  scope?: { repo?: string; agent?: string | null; since?: number | null; window?: string }
  /** Newest calls first; absent from an older `eg`. */
  recent?: Recent[]
  tools: ToolStat[]
  pillars: { pillar: string; calls: number; saved_tokens: number; share_pct?: number }[]
}

/** ASCII cue next to a level so it is never colour-only. */
export const CUE: Record<Level, string> = { ok: '+', warn: '!', bad: 'x', idle: '' }
export type Delta = { text: string; level: Level }
/** Headline value with its unit and a caption. */
export type Headline = { label: string; value: string; unit: string; caption: string }
/** Bento tile: a value over its label with one quiet caption. */
export type Tile = { label: string; value: string; unit: string; caption: string; level: Level }
/** One slot of the capsule band above the prompt. */
export type Slot = { label: string; value: string; level: Level }
export type Segment = { key: string; label: string; count: number; pct: number; level: Level }
export type Row = { name: string; calls: number; saved: string; sharePct: number; level: Level }
export type Chip = { label: string; value: string; level: Level }
export type ToolRow = Row & { chips: Chip[]; detail: { label: string; value: string }[] }
export type Attention = { level: Level; signal: string; action: string }
export type Adoption = { pct: number | null; engram: number; discovery: number }
/** One product pillar: the tools that serve it, summed. */
export type Pillar = { key: string; label: string; hue: Hue; calls: number; sharePct: number; saved: string; savedTokens: number; items: number; level: Level }
/** One step of the engram loop and how often it happened around edits. */
export type Step = { label: string; value: string; pct: number | null; level: Level }
/** One bucket of the activity chart, heights as 0..1 of the busiest bucket. */
export type Bar = { calls: number; errors: number; hCalls: number; hErrors: number }
export type Activity = { bars: Bar[]; saved: number[]; peak: number; peakAt: string; rate: string; from: string; to: string; summary: string }
/** Share of covered edits the loop aims for; drawn as a tick on its bars. */
export const TARGET_PCT = 75
/** ready: calls exist; elsewhere: none here but some logged in other repos; waiting: none yet. */
export type Kind = 'ready' | 'elsewhere' | 'waiting'
export type ViewModel = {
  kind: Kind
  /** `label` is OK or Check N; `pill` prefixes whether engram answered in the last two minutes: `Live · OK`. */
  status: { level: Level; count: number; label: string; pill: string }
  /** `updated 5s ago · 10 calls`: the freshness line under the tabs. */
  updated: string
  saved: Headline & { delta: Delta | null }
  adoption: Headline & { pct: number }
  pillars: Pillar[]
  /** The loop around edits; null while no edit has happened in the window. */
  workflow: Step[] | null
  /** Impact-before-edit coverage when edits exist; null otherwise. */
  impactStep?: Step | null
  index?: { symbols: number; staleFiles: number | null } | null
  engine?: EngineState | null
  netSavedTokens?: number
  srcBytes?: number
  subagentCount?: number
  pending?: PendingItem[]
  directivesInjected?: number
  recallsInjected?: number
  baseline: string
  tiles: Tile[]
  live: Live
  /** Measured by the host; null until a call was timed and sized. */
  proof: Proof | null
  /** Capsule band slots, left to right. */
  capsule: Slot[]
  attention: Attention[]
  activity: Activity
  outcomes: Segment[]
  tools: ToolRow[]
  footer: string
}
export type ViewOptions = {
  /** What the host saw: discovery, edit and engram calls with timestamps; the adoption denominator and workflow input. */
  ledger?: Entry[]
  now?: number
  maxTools?: number
  /** Omit stale-index warnings/breaches when the host runs with EG_AUTO_BUILD=1. */
  suppressStaleAttention?: boolean
  pending?: PendingItem[]
  subagentCount?: number
  directivesInjected?: number
  recallsInjected?: number
}

/** Parse `eg session --json` stdout; null when it is not this schema. */
export function parseSessionDoc(text: string): SessionDoc | null {
  try {
    const doc = JSON.parse(text) as SessionDoc
    return doc?.schema === SESSION_SCHEMA ? doc : null
  } catch {
    return null
  }
}

export { formatTokens }

// Fields added after the first release may be absent from an older `eg`.
const pct = (n: number | undefined) => `${(n ?? 0).toFixed(1)}%`
const ms = (n: number | null | undefined) => (n == null ? '-' : `${Math.round(n)} ms`)
const clock = (t: number) => new Date(t * 1000).toTimeString().slice(0, 5)
/** Windows longer than a day repeat times of day, so those labels carry the date: `12-09 08:54`. */
const stamp = (t: number, long: boolean) => {
  const d = new Date(t * 1000)
  return long ? `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${clock(t)}` : clock(t)
}

/** Baseline word every delta refers to. */
export const BASELINE = 'vs prev'

/** Percent change against an equal-length previous window; null when none exists. */
function delta(cur: number, prev: number | undefined): Delta | null {
  if (prev === undefined) return null
  if (prev < THRESHOLDS.minDeltaBase) return { text: `was ${formatTokens(prev)}`, level: 'idle' }
  const change = (100 * (cur - prev)) / prev
  if (Math.abs(change) < 0.5) return { text: '0%', level: 'idle' }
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
    seg('ok', 'Hit', f.ok, 'ok'),
    seg('miss', 'Miss', f.empty_miss, 'warn'),
    seg('ambiguous', 'Ambiguous', f.ambiguous, 'idle'),
    seg('errors', 'Error', f.errors, 'bad'),
  ].filter(s => s.count > 0)
}

/** Non-zero counters worth a glance beside a tool row. */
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

/** Why the numbers may be empty or wrong: calls journaled elsewhere, stale servers. */
export function diagnostics(doc: SessionDoc): Attention[] {
  const out: Attention[] = []
  const el = doc.elsewhere
  if (doc.calls === 0 && el && el.calls > 0) {
    const names = el.repos.map(r => r.name).join(', ')
    out.push({ level: 'warn', signal: `${el.calls} calls in other repos: ${names}`, action: 'Any session of this agent counts. Pass root on engram calls.' })
  }
  if ((doc.outdated_servers ?? 0) > 0) {
    out.push({ level: 'warn', signal: `${doc.outdated_servers} calls from an older eg`, action: "Restart: pkill -f 'eg mcp'" })
  }
  return out
}

/** One-line scope: agent and window start. The project name stays out of the pane. */
export function scopeLabel(doc: SessionDoc): string {
  const since = doc.scope?.since
  const at = typeof since === 'number' ? clock(since) : ''
  return [doc.scope?.agent ?? '', at === '' ? '' : `since ${at}`].filter(Boolean).join(' / ')
}

/** "5s ago" style age of the document; empty when it carries no timestamp. */
export function ageLabel(generatedAt: number | undefined, now: number): string {
  if (generatedAt === undefined) return ''
  const secs = Math.max(0, now - generatedAt)
  return secs < 90 ? `${secs}s ago` : `${Math.round(secs / 60)}m ago`
}

/**
 * Adoption of engram versus the host's shell and native discovery (`rg`, `grep`,
 * `fd`, `find`, Grep, Glob) inside the same window. The discovery count is the
 * one input only a host can supply. Plain file reads stay out of the
 * denominator: engram does not replace reading a file you already located.
 */
export function adoption(engramCalls: number, discovery: number): Adoption {
  const total = engramCalls + discovery
  return { pct: total === 0 ? null : (100 * engramCalls) / total, engram: engramCalls, discovery }
}

const PILLARS: { key: string; label: string; hue: Hue; match: (tool: string) => boolean }[] = [
  { key: 'graph', label: 'Graph', hue: 'accent', match: t => ['callers', 'callees', 'context', 'impact', 'imports', 'symbols'].includes(t) },
  { key: 'reuse', label: 'Reuse', hue: 'accent60', match: t => t === 'search' || t === 'reuse' },
  { key: 'memory', label: 'Memory', hue: 'accent30', match: t => t.startsWith('mem_') },
]

function pillarsOf(doc: SessionDoc): Pillar[] {
  const sums = PILLARS.map(p => {
    const rows = doc.tools.filter(t => p.match(t.tool))
    return {
      p, calls: rows.reduce((n, t) => n + t.calls, 0),
      saved: rows.reduce((n, t) => n + t.saved_tokens, 0),
      items: rows.reduce((n, t) => n + (t.items ?? 0), 0),
    }
  })
  const total = Math.max(1, sums.reduce((n, x) => n + x.calls, 0))
  return sums.map(({ p, calls, saved, items }) => ({
    key: p.key, label: p.label, hue: p.hue, calls, sharePct: (100 * calls) / total,
    saved: `${formatTokens(saved)} tok`, savedTokens: saved, items, level: (calls > 0 ? 'ok' : 'idle') as Level,
  }))
}

const stepLevel = (pct: number | null): Level => (pct === null ? 'idle' : pct >= 75 ? 'ok' : pct > 0 ? 'warn' : 'bad')
const share = (label: string, s: Share): Step => {
  const pct = s.total === 0 ? null : (100 * s.covered) / s.total
  return { label, value: s.total === 0 ? '-' : `${s.covered}/${s.total}`, pct, level: stepLevel(pct) }
}

/** The loop engram asks of an agent, measured around the edits the host saw. */
function workflowOf(ledger: Entry[], since: number): Step[] | null {
  const cov = workflowCoverage(ledger, since)
  if (cov.memory === null) return null
  const mem = cov.memory
  return [
    { label: 'Memory first', value: mem ? 'yes' : 'no', pct: mem ? 100 : 0, level: mem ? 'ok' : 'bad' },
    share('Search before edit', cov.search),
    share('Reuse after edit', cov.reuse),
  ]
}

function dollars(d: SessionDoc['saved_dollars'] | undefined): string {
  if (!d || d.high <= 0) return ''
  if (d.high < 0.01) return '<$0.01'
  const f = (v: number) => (v < 1 ? v.toFixed(2) : v.toFixed(1))
  return `~$${f(d.low)}-${f(d.high)}`
}

function activity(doc: SessionDoc): Activity {
  const timeline = doc.timeline ?? []
  const peak = Math.max(1, ...timeline.map(b => b.calls))
  const bars = timeline.map(b => ({
    calls: b.calls, errors: b.errors,
    hCalls: b.calls / peak, hErrors: Math.min(b.errors, b.calls) / peak,
  }))
  const first = timeline[0]?.t
  const to = doc.generated_at
  const peakBucket = timeline.find(b => b.calls === peak && peak > 0)
  const minutes = first === undefined || to === undefined ? 0 : (to - first) / 60
  const long = minutes > 24 * 60
  return {
    bars, peak, saved: timeline.map(b => b.saved_tokens ?? 0),
    peakAt: peakBucket === undefined ? '' : stamp(peakBucket.t, long),
    rate: minutes >= 1 ? `${(doc.calls / minutes).toFixed(1)}/min` : '',
    from: first === undefined ? '' : stamp(first, long),
    to: to === undefined ? '' : stamp(to, long),
    summary: `${doc.calls} calls, peak ${peak}`,
  }
}

function tilesOf(doc: SessionDoc, ok: { reliable: boolean; fresh: boolean; fast: boolean }): Tile[] {
  const f = doc.funnel
  const total = f ? f.ok + f.empty_miss + f.ambiguous + f.errors : 0
  const hit = f && total > 0 ? `${((100 * f.ok) / total).toFixed(0)}%` : pct(100 - (doc.miss_rate_pct ?? 0))
  const tiles: Tile[] = [
    { label: 'Hit rate', value: hit, unit: '', caption: f ? `${f.ok} of ${total}` : `${doc.calls} calls`, level: 'idle' },
    { label: 'p95', value: doc.p95_ms == null ? '-' : String(Math.round(doc.p95_ms)), unit: doc.p95_ms == null ? '' : 'ms', caption: `p50 ${ms(doc.p50_ms)}`, level: ok.fast ? 'idle' : 'warn' },
    { label: 'Errors', value: String(doc.errors ?? 0), unit: '', caption: `${pct(doc.reliability_pct)} reliable`, level: (doc.errors ?? 0) > 0 ? 'bad' : 'idle' },
  ]
  // Healthy reliability and freshness stay out of sight until breached.
  if (!ok.reliable) tiles.push({ label: 'Reliability', value: pct(doc.reliability_pct), unit: '', caption: 'below target', level: 'warn' })
  if (!ok.fresh) tiles.push({ label: 'Stale', value: pct(doc.stale_rate_pct), unit: '', caption: `${doc.stale ?? 0} calls`, level: 'warn' })
  return tiles
}

function toolRows(doc: SessionDoc, max: number): ToolRow[] {
  const savedTotal = Math.max(1, doc.saved_tokens)
  return [...(doc.tools ?? [])]
    .sort((a, b) => b.saved_tokens - a.saved_tokens || b.calls - a.calls || a.tool.localeCompare(b.tool))
    .slice(0, max)
    .map(t => ({
      name: t.tool, calls: t.calls, saved: `~${formatTokens(t.saved_tokens)}`,
      sharePct: (100 * t.saved_tokens) / savedTotal,
      level: ((t.errors ?? 0) > 0 ? 'bad' : (t.miss_rate_pct ?? 0) >= 40 ? 'warn' : 'ok') as Level,
      chips: toolChips(t),
      detail: toolDetail(t),
    }))
}

function capsuleOf(doc: SessionDoc, ad: Adoption, live: Live, fresh: boolean): Slot[] {
  const staleFiles = doc.index?.stale_files ?? null
  const idxOk = fresh && (staleFiles === null || staleFiles === 0)
  const idxLabel = idxOk ? 'ok' : `stale ${staleFiles && staleFiles > 0 ? staleFiles : (doc.stale ?? 0)}`
  const slots: Slot[] = [
    { label: 'engram', value: ad.pct === null ? '-' : `${ad.pct.toFixed(0)}%`, level: ad.pct === null ? 'idle' : ad.pct >= TARGET_PCT ? 'ok' : 'warn' },
    { label: 'saved', value: formatTokens(doc.saved_tokens), level: 'ok' },
  ]
  if (live.lastEngramAgo !== null) slots.push({ label: 'last', value: ageShort(live.lastEngramAgo), level: live.status.level })
  slots.push({ label: 'idx', value: idxLabel, level: idxOk ? 'ok' : 'warn' })
  return slots
}

/** Freshness line: the document's age and the call count of the window. */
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
  const reliable = doc.calls === 0 || doc.reliability_pct >= THRESHOLDS.reliabilityPct
  const fresh = opts.suppressStaleAttention ? true : (doc.stale_rate_pct ?? 0) <= THRESHOLDS.stalePct
  const fast = doc.p95_ms == null || doc.p95_ms <= THRESHOLDS.p95Ms
  const anomalies = opts.suppressStaleAttention
    ? (doc.anomalies ?? []).filter(a => !/stale/i.test(a.signal))
    : (doc.anomalies ?? [])
  const attention: Attention[] = [
    ...anomalies.map(a => ({
      level: (a.severity === 'ERR' ? 'bad' : 'warn') as Level, signal: a.signal, action: a.action,
    })),
    ...diagnostics(doc),
  ]
  const staleCovered = attention.some(a => /stale/i.test(a.signal))
  const relCovered = attention.some(a => /error|reliab/i.test(a.signal))
  const latCovered = attention.some(a => /p95|latency|slow/i.test(a.signal))
  const unrepresentedBreaches = doc.calls === 0 ? 0 : [
    !reliable && !relCovered,
    !fresh && !staleCovered,
    !fast && !latCovered,
  ].filter(Boolean).length
  const count = attention.length + unrepresentedBreaches
  const level: Level = attention.some(a => a.level === 'bad') ? 'bad' : count > 0 ? 'warn' : doc.calls === 0 ? 'idle' : 'ok'
  const label = level === 'idle' ? '' : count === 0 ? 'OK' : `Check ${count}`
  const prev = doc.previous ?? undefined
  const ad = adoption(doc.calls, discovery)
  const live = liveOf(doc.recent, ledger, now)
  const status = { level, count, label, pill: [live.status.level === 'ok' ? 'Live' : 'Idle', label].filter(Boolean).join(' \u00B7 ') }
  const kind: Kind = doc.calls > 0 ? 'ready' : (doc.elsewhere?.calls ?? 0) > 0 ? 'elsewhere' : 'waiting'
  const workflow = workflowOf(ledger, since)
  const impact = workflow === null ? null : share('Impact before edit', impactCoverage(ledger, since))
  const index = doc.index && typeof doc.index.symbols === 'number'
    ? { symbols: doc.index.symbols, staleFiles: doc.index.stale_files ?? null }
    : null
  return {
    kind, status, attention, baseline: BASELINE, updated: updatedOf(doc, now),
    saved: {
      label: 'Saved', value: formatTokens(doc.saved_tokens), unit: 'tok', caption: dollars(doc.saved_dollars),
      delta: delta(doc.saved_tokens, prev?.saved_tokens),
    },
    adoption: {
      label: 'Adoption', value: ad.pct === null ? '-' : `${ad.pct.toFixed(0)}%`, unit: '',
      caption: ad.pct === null ? 'no discovery yet' : `${ad.engram} of ${ad.engram + ad.discovery} lookups`,
      pct: ad.pct ?? 0,
    },
    pillars: pillarsOf(doc),
    workflow,
    impactStep: impact,
    index,
    engine: doc.engine ?? null,
    netSavedTokens: doc.net_saved_tokens,
    srcBytes: doc.src_bytes,
    subagentCount: opts.subagentCount ?? ledger.filter(e => e.sub).length,
    pending: opts.pending ?? [],
    directivesInjected: opts.directivesInjected ?? 0,
    recallsInjected: opts.recallsInjected ?? 0,
    tiles: tilesOf(doc, { reliable, fresh, fast }),
    live,
    proof: proofOf(ledger, since, doc.measured),
    capsule: capsuleOf(doc, ad, live, fresh),
    activity: activity(doc),
    outcomes: funnelSegments(doc),
    tools: toolRows(doc, opts.maxTools ?? 6),
    footer: footerOf(doc, now),
  }
}
