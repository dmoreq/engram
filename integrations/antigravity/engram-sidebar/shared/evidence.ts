// GENERATED from integrations/shared/evidence.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Measured evidence of what engram does in a session, from the host ledger
// alone: result sizes and call durations the host timed, and the order of calls.
// No estimates. Every figure needs a minimum sample before it is compared.

import { formatTokens } from './format.ts'
import type { Hue, Level } from './tokens.ts'
import type { Entry } from './ledger.ts'

export type Side = 'engram' | 'discover' | 'read'
export const MIN_SAMPLE = 3
/** A navigation call counts as "needed a second look" when discovery follows within this many calls. */
export const FOLLOW_UP = 3
/** Characters per token, the usual rough ratio; applied to every side alike. */
const CHARS_PER_TOKEN = 4
const NAVIGATION = new Set(['search', 'context', 'callers', 'callees', 'symbols', 'impact', 'imports'])

const GRAPH_TOOLS = new Set(['callers', 'callees', 'context', 'impact', 'imports', 'symbols'])
const SEARCH_TOOLS = new Set(['search', 'reuse'])

export type SizeRow = { key: Side; label: string; hue: Hue; calls: number; avg: number; total: number; value: string }
export type ProofRow = { label: string; value: string; caption: string; level: Level }
/** Headline number with its unit: `100` `tok`, caption names the shell-search side. */
export type ProofTile = { label: string; value: string; unit: string; caption: string }
export type EgMeasuredGroup = { calls: number; sized_calls?: number; avg_bytes: number | null }
export type EgMeasured = {
  calls: number
  sized_calls?: number
  avg_bytes: number | null
  p50_ms: number | null
  graph?: EgMeasuredGroup
  search?: EgMeasuredGroup
  memory?: EgMeasuredGroup
}

export type Proof = {
  /** Two big tiles: tokens per engram call and engram latency p50; empty value `-` until measured. */
  tiles: ProofTile[]
  sizes: SizeRow[]
  /** Four-row design breakdown: engram graph, engram search, Read, Grep / shell. */
  breakdown: SizeRow[]
  /** Plain-words comparison of engram answers against shell search; empty without enough calls on both sides. */
  gap: string
  /** Multiplier callout (e.g. `engram answers are 7.5× smaller than shell search`). */
  sizeRatio: string
  /** Median latency speedup (e.g. `31× faster`) when both sides meet MIN_SAMPLE. */
  speedup: string
  /** Whether engram metrics came purely from host timing or combined with eg usage.log measurements. */
  source?: 'host' | 'mixed'
  /** Per-tool breakdown of navigation lookups followed by discovery within FOLLOW_UP steps. */
  secondLookByTool?: { tool: string; total: number; followed: number; pct: number }[]
  rows: ProofRow[]
}

const DIAGNOSTIC_EG = new Set(['session', 'usage', 'stats', 'doctor', 'dashboard', 'other', 'build'])

const sideOf = (k: string): Side | null => {
  if (k.startsWith('eg:')) return DIAGNOSTIC_EG.has(k.slice(3)) ? null : 'engram'
  return k === 'discover' ? 'discover' : k === 'read' ? 'read' : null
}
const tokensOf = (chars: number) => Math.round(chars / CHARS_PER_TOKEN)
const p50 = (xs: number[]) => (xs.length === 0 ? null : [...xs].sort((a, b) => a - b)[Math.floor((xs.length - 1) / 2)]!)
const ms = (n: number | null) => (n === null ? '-' : n < 10 ? `${n.toFixed(1)} ms` : `${Math.round(n)} ms`)

const SIDES: { key: Side; label: string; hue: Hue }[] = [
  { key: 'engram', label: 'engram', hue: 'accent' },
  { key: 'discover', label: 'shell search', hue: 'neutral' },
  { key: 'read', label: 'file reads', hue: 'warn' },
]

function sizes(list: Entry[]): SizeRow[] {
  return SIDES.map(s => {
    const rows = list.filter(x => sideOf(x.k) === s.key && x.n !== undefined)
    const total = rows.reduce((n, x) => n + tokensOf(x.n!), 0)
    const avg = rows.length === 0 ? 0 : Math.round(total / rows.length)
    return { ...s, calls: rows.length, avg, total, value: rows.length === 0 ? '-' : `${avg}/call  ${formatTokens(total)}` }
  })
}

function gapOf(rows: SizeRow[]): string {
  const [eg, sh] = rows
  if (eg === undefined || sh === undefined || eg.calls < MIN_SAMPLE || sh.calls < MIN_SAMPLE) return ''
  const diff = Math.round(((sh.avg - eg.avg) / Math.max(1, sh.avg)) * 100)
  const fewer = (sh.avg - eg.avg) * eg.calls
  if (diff <= 0) return `engram answers are ${Math.abs(diff)}% larger than shell search`
  return `engram answers are ${diff}% smaller than shell search (~${formatTokens(fewer)} tok fewer over ${eg.calls} calls)`
}

/** Navigation calls followed by a discovery within FOLLOW_UP calls. The newest calls may still be pending: they count only once followed. */
function secondLook(list: Entry[]): ProofRow | null {
  let total = 0
  let followed = 0
  list.forEach((x, i) => {
    if (!x.k.startsWith('eg:') || !NAVIGATION.has(x.k.slice(3))) return
    const after = list.slice(i + 1, i + 1 + FOLLOW_UP)
    const hit = after.some(y => y.k === 'discover')
    if (!hit && after.length < FOLLOW_UP) return
    total++
    if (hit) followed++
  })
  if (total < MIN_SAMPLE) return null
  const pct = Math.round((100 * followed) / total)
  return { label: 'Needed a second look', value: `${pct}%`, caption: `${followed} of ${total} engram lookups were followed by rg`, level: pct <= 20 ? 'ok' : pct <= 50 ? 'warn' : 'bad' }
}

function latency(list: Entry[]): ProofRow | null {
  const eg = list.filter(x => sideOf(x.k) === 'engram' && x.ms !== undefined).map(x => x.ms!)
  const sh = list.filter(x => x.k === 'discover' && x.ms !== undefined).map(x => x.ms!)
  if (eg.length < MIN_SAMPLE || sh.length < MIN_SAMPLE) return null
  const [a, b] = [p50(eg)!, p50(sh)!]
  return { label: 'Latency p50', value: `${ms(a)} vs ${ms(b)}`, caption: 'engram vs shell search, timed by the host', level: a <= b ? 'ok' : 'warn' }
}

function steering(list: Entry[]): ProofRow[] {
  const missed = list.filter(x => x.k === 'discover' && x.sym).length
  const hinted = list.filter(x => x.h)
  let converted = 0
  let settled = 0
  list.forEach((x, i) => {
    if (!x.h) return
    const after = list.slice(i + 1, i + 1 + FOLLOW_UP)
    const hit = after.some(y => y.k.startsWith('eg:'))
    if (!hit && after.length < FOLLOW_UP) return
    settled++
    if (hit) converted++
  })
  const rows: ProofRow[] = []
  if (hinted.length > 0) {
    rows.push({ label: 'Reminders used', value: `${converted} of ${settled}`, caption: 'reminder shown, then an engram call within 3 calls', level: converted > 0 ? 'ok' : 'warn' })
  }
  if (missed > 0) rows.push({ label: 'Lookups engram could answer', value: String(missed), caption: 'rg or Grep on source code', level: 'idle' })
  return rows
}

function tilesOf(list: Entry[], rows: SizeRow[]): ProofTile[] {
  const [eg, sh] = rows
  const egMs = p50(list.filter(x => sideOf(x.k) === 'engram' && x.ms !== undefined).map(x => x.ms!))
  const shMs = p50(list.filter(x => x.k === 'discover' && x.ms !== undefined).map(x => x.ms!))
  const against = (text: string) => (text === '' ? 'measured by the host' : text)
  return [
    { label: 'tokens per call', value: eg!.calls === 0 ? '-' : String(eg!.avg), unit: eg!.calls === 0 ? '' : 'tok', caption: against(sh!.calls === 0 ? '' : `shell search ${sh!.avg} tok`) },
    { label: 'latency p50', value: egMs === null ? '-' : egMs < 10 ? egMs.toFixed(1) : String(Math.round(egMs)), unit: egMs === null ? '' : 'ms', caption: against(shMs === null ? '' : `shell search ${ms(shMs)}`) },
  ]
}

function sizeRatioOf(rows: SizeRow[]): string {
  const [eg, sh] = rows
  if (eg === undefined || sh === undefined || eg.calls < MIN_SAMPLE || sh.calls < MIN_SAMPLE) return ''
  if (eg.avg <= 0 || sh.avg <= eg.avg) return ''
  const factor = sh.avg / eg.avg
  const label = factor >= 10 ? String(Math.round(factor)) : factor.toFixed(1).replace(/\.0$/, '')
  return `engram answers are ${label}× smaller than shell search`
}

function breakdownOf(list: Entry[]): SizeRow[] {
  const specs: { key: Side; label: string; hue: Hue; optional?: boolean; match: (e: Entry) => boolean }[] = [
    { key: 'engram', label: 'engram graph', hue: 'accent', match: e => e.k.startsWith('eg:') && GRAPH_TOOLS.has(e.k.slice(3)) },
    { key: 'engram', label: 'engram search', hue: 'accent', match: e => e.k.startsWith('eg:') && SEARCH_TOOLS.has(e.k.slice(3)) },
    { key: 'engram', label: 'engram memory', hue: 'accent', optional: true, match: e => e.k.startsWith('eg:mem_') },
    { key: 'read', label: 'Read', hue: 'neutral', match: e => e.k === 'read' },
    { key: 'discover', label: 'Grep / shell', hue: 'neutral', match: e => e.k === 'discover' },
  ]
  const out: SizeRow[] = []
  for (const s of specs) {
    const rows = list.filter(x => s.match(x) && x.n !== undefined)
    if (s.optional && rows.length === 0) continue
    const total = rows.reduce((n, x) => n + tokensOf(x.n!), 0)
    const avg = rows.length === 0 ? 0 : Math.round(total / rows.length)
    out.push({ key: s.key, label: s.label, hue: s.hue, calls: rows.length, avg, total, value: rows.length === 0 ? '-' : formatTokens(avg) })
  }
  return out
}

function speedupOf(list: Entry[]): string {
  const eg = list.filter(x => sideOf(x.k) === 'engram' && x.ms !== undefined).map(x => x.ms!)
  const sh = list.filter(x => x.k === 'discover' && x.ms !== undefined).map(x => x.ms!)
  if (eg.length < MIN_SAMPLE || sh.length < MIN_SAMPLE) return ''
  const [a, b] = [p50(eg)!, p50(sh)!]
  if (a <= 0 || b <= a) return ''
  const factor = b / a
  const label = factor >= 10 ? String(Math.round(factor)) : factor.toFixed(1).replace(/\.0$/, '')
  return `${label}× faster`
}

function applyEgSizeFallback(rows: SizeRow[], breakdown: SizeRow[], fb: EgMeasured): boolean {
  const sized = fb.sized_calls ?? fb.calls
  if (rows[0]!.calls > 0 || sized <= 0 || fb.avg_bytes == null) return false
  const avg = tokensOf(fb.avg_bytes)
  rows[0] = { ...rows[0]!, calls: sized, avg, total: avg * sized, value: `${avg}/call  ${formatTokens(avg * sized)}` }
  const map: [string, EgMeasuredGroup | undefined][] = [
    ['engram graph', fb.graph],
    ['engram search', fb.search],
    ['engram memory', fb.memory],
  ]
  for (const [label, grp] of map) {
    const gSized = grp?.sized_calls ?? grp?.calls ?? 0
    if (!grp || gSized <= 0 || grp.avg_bytes == null) continue
    const gAvg = tokensOf(grp.avg_bytes)
    const idx = breakdown.findIndex(b => b.label === label)
    const item: SizeRow = { key: 'engram', label, hue: 'accent', calls: gSized, avg: gAvg, total: gAvg * gSized, value: formatTokens(gAvg) }
    if (idx >= 0) breakdown[idx] = item
    else breakdown.splice(2, 0, item)
  }
  return true
}

export function secondLookByTool(list: Entry[]): Record<string, { total: number; followed: number; pct: number }> {
  const out: Record<string, { total: number; followed: number; pct: number }> = {}
  list.forEach((x, i) => {
    if (!x.k.startsWith('eg:')) return
    const tool = x.k.slice(3)
    if (!NAVIGATION.has(tool)) return
    const after = list.slice(i + 1, i + 1 + FOLLOW_UP)
    const hit = after.some(y => y.k === 'discover')
    if (!hit && after.length < FOLLOW_UP) return
    const slot = out[tool] ?? { total: 0, followed: 0, pct: 0 }
    slot.total++
    if (hit) slot.followed++
    slot.pct = Math.round((100 * slot.followed) / slot.total)
    out[tool] = slot
  })
  return out
}

export function compressionRatio(srcBytes: number, outBytes: number): number | null {
  if (srcBytes <= 0 || outBytes <= 0) return null
  return Math.round((srcBytes / outBytes) * 10) / 10
}

/** Null until the host measured at least one call, so the pane shows nothing it cannot back. */
export function proofOf(all: Entry[], since: number, fallback?: EgMeasured | null): Proof | null {
  const list = all.filter(x => x.t >= since)
  const rows = sizes(list)
  const breakdown = breakdownOf(list)
  let usedFallback = false
  if (fallback) {
    usedFallback = applyEgSizeFallback(rows, breakdown, fallback) || usedFallback
  }
  const hasEgLatFallback = Boolean(fallback && fallback.calls > 0 && fallback.p50_ms != null)
  if (rows.every(r => r.calls === 0) && !hasEgLatFallback) return null

  const tiles = tilesOf(list, rows)
  const shMs = p50(list.filter(x => x.k === 'discover' && x.ms !== undefined).map(x => x.ms!))
  const hostEgMs = p50(list.filter(x => sideOf(x.k) === 'engram' && x.ms !== undefined).map(x => x.ms!))
  let spd = speedupOf(list)
  if (hostEgMs === null && hasEgLatFallback) {
    usedFallback = true
    const egMs = fallback!.p50_ms!
    tiles[1] = { ...tiles[1]!, value: egMs < 10 ? egMs.toFixed(1) : String(Math.round(egMs)), unit: 'ms' }
    if (spd === '' && shMs !== null && fallback!.calls >= MIN_SAMPLE && list.filter(x => x.k === 'discover' && x.ms !== undefined).length >= MIN_SAMPLE && egMs > 0 && shMs > egMs) {
      const f = shMs / egMs
      spd = `${f >= 10 ? String(Math.round(f)) : f.toFixed(1).replace(/\.0$/, '')}× faster`
    }
  }
  const extra = [secondLook(list), latency(list)].filter((r): r is ProofRow => r !== null)
  const byToolMap = secondLookByTool(list)
  const byToolList = Object.entries(byToolMap)
    .map(([tool, s]) => ({ tool, ...s }))
    .sort((a, b) => b.pct - a.pct || b.followed - a.followed || a.tool.localeCompare(b.tool))
  return {
    tiles,
    sizes: rows,
    breakdown,
    gap: gapOf(rows),
    sizeRatio: sizeRatioOf(rows),
    speedup: spd,
    source: usedFallback ? 'mixed' : 'host',
    ...(byToolList.length > 0 ? { secondLookByTool: byToolList } : {}),
    rows: [...extra, ...steering(list)],
  }
}
