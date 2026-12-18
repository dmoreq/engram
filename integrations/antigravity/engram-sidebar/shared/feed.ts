// GENERATED from integrations/shared/feed.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Live feed: the newest engram calls (from `eg session --json` `recent`) merged
// with the host's discovery and edit entries, so "the agent ran rg and skipped
// engram" shows up next to the engram calls. Pure; kinds and times only.

import type { Level } from './tokens.ts'
import type { Entry } from './ledger.ts'

export type Recent = {
  t: number
  tool: string
  outcome: string
  latency_ms: number | null
  items: number
  saved_tokens: number
  net_saved_tokens?: number
  src_bytes?: number
  output_bytes?: number | null
  dup?: boolean
  autobuild_ms?: number | null
  mem_keys?: string[]
  sub?: boolean
  stale: boolean
}
export type FeedRow = { t: number; age: string; label: string; detail: string; level: Level; engram: boolean }
export type Live = { status: { text: string; level: Level }; rows: FeedRow[]; lastEngramAgo: number | null }

export const FEED_LIMIT = 10
/** An engram call newer than this counts as live. */
export const LIVE_SECS = 120

/** `3s`, `4m`, `2h`: the shortest honest age. */
export function ageShort(secs: number): string {
  const s = Math.max(0, Math.round(secs))
  if (s < 90) return `${s}s`
  if (s < 5400) return `${Math.round(s / 60)}m`
  return `${Math.round(s / 3600)}h`
}

const LEVEL: Record<string, Level> = { ok: 'ok', empty: 'warn', miss: 'warn', ambiguous: 'idle', error: 'bad' }
const HOST_LABEL: Record<string, string> = { discover: 'rg', edit: 'edit' }

function engramRow(r: Recent, now: number): FeedRow {
  const badges = [
    r.sub ? '[sub]' : '',
    r.dup ? '[dup]' : '',
    r.mem_keys && r.mem_keys.length > 0 ? '[mem]' : '',
  ].filter(Boolean).join(' ')
  const tok = r.net_saved_tokens ?? r.saved_tokens
  const detail = [
    badges,
    r.latency_ms === null ? '' : `${r.latency_ms} ms`,
    r.outcome === 'ok' ? `${r.items} items` : r.outcome,
    tok > 0 ? `~${tok} tok` : '',
    r.stale ? 'stale' : '',
  ].filter(Boolean).join('  ')
  const lvl = LEVEL[r.outcome] ?? 'bad'
  return { t: r.t, age: ageShort(now - r.t), label: r.tool, detail, level: r.stale && r.outcome === 'ok' ? 'warn' : lvl, engram: true }
}

function hostRow(e: Entry, now: number): FeedRow {
  const base = e.k === 'discover' ? 'discovery, not engram' : 'file edit'
  const detail = [
    e.sub ? '[sub]' : '',
    e.n === undefined ? base : `${base}  ${Math.round(e.n / 4)} tok`,
  ].filter(Boolean).join('  ')
  return { t: e.t, age: ageShort(now - e.t), label: HOST_LABEL[e.k] ?? e.k, detail, level: 'idle', engram: false }
}

/**
 * Newest first. Ledger entries of engram calls are dropped: the journal row
 * already carries them, with latency and result size.
 */
export function liveOf(recent: Recent[] | undefined, ledger: Entry[], now: number, limit = FEED_LIMIT): Live {
  const calls = recent ?? []
  const oldest = calls.length >= limit ? calls[calls.length - 1].t : 0
  const host = ledger.filter(e => HOST_LABEL[e.k] !== undefined && e.t >= oldest)
  const rows = [...calls.map(r => engramRow(r, now)), ...host.map(e => hostRow(e, now))]
    .sort((a, b) => b.t - a.t)
    .slice(0, limit)
  const lastEngramAgo = calls.length === 0 ? null : Math.max(0, now - calls[0].t)
  const live = lastEngramAgo !== null && lastEngramAgo <= LIVE_SECS
  const text = lastEngramAgo === null ? 'no engram call yet' : live ? `engram live  ${ageShort(lastEngramAgo)}` : `engram idle  ${ageShort(lastEngramAgo)}`
  return { status: { text, level: live ? 'ok' : 'idle' }, rows, lastEngramAgo }
}
