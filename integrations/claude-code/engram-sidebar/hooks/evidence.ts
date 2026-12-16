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

export type SizeRow = { key: Side; label: string; hue: Hue; calls: number; avg: number; total: number; value: string }
export type ProofRow = { label: string; value: string; caption: string; level: Level }
/** Headline number with its unit: `100` `tok`, caption names the shell-search side. */
export type ProofTile = { label: string; value: string; unit: string; caption: string }
export type Proof = {
  /** Two big tiles: tokens per engram call and engram latency p50; empty value `-` until measured. */
  tiles: ProofTile[]
  sizes: SizeRow[]
  /** Plain-words comparison of engram answers against shell search; empty without enough calls on both sides. */
  gap: string
  rows: ProofRow[]
}

const sideOf = (k: string): Side | null => (k.startsWith('eg:') ? 'engram' : k === 'discover' ? 'discover' : k === 'read' ? 'read' : null)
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

/** Null until the host measured at least one call, so the pane shows nothing it cannot back. */
export function proofOf(all: Entry[], since: number): Proof | null {
  const list = all.filter(x => x.t >= since)
  const rows = sizes(list)
  if (rows.every(r => r.calls === 0)) return null
  const extra = [secondLook(list), latency(list)].filter((r): r is ProofRow => r !== null)
  return { tiles: tilesOf(list, rows), sizes: rows, gap: gapOf(rows), rows: [...extra, ...steering(list)] }
}
