// Pure per-conversation S1 isolation for the `session` window:
// filters repo-wide `eg session --json` down to calls recorded in THIS
// conversation's ledger, preventing cross-chat leakage.
// Zero Node/host APIs: callers inject `readUsageEntries`.

import type { SessionDoc } from './session-view.ts'

const TIMELINE_BUCKETS = 24
const PRICE_PER_TOKEN = 0.000003
const CACHE_LOW = 0.05
const CACHE_HIGH = 0.1

const DIAG_TOOLS = new Set(['session', 'usage', 'stats', 'doctor', 'dashboard', 'other', 'build'])
const GRAPH_TOOLS = new Set(['arch', 'callers', 'callees', 'context', 'impact', 'imports', 'symbols'])
const SEARCH_TOOLS = new Set(['search', 'reuse'])

export type ConvEgCall = {
  t: number
  ts_ms?: number
  repo?: string
  tool: string
  ms?: number
  sub?: boolean
}

export type UsageLogRow = {
  ts: number
  ts_ms?: number
  tool: string
  repo?: string
  agent?: string
  exit_code?: number
  result_count?: number
  shown?: number
  latency_us?: number
  output_bytes?: number
  src_bytes?: number
  net_saved_tokens?: number
  net_tokens_saved?: number
  stale?: boolean
  truncated?: boolean
  dup?: boolean | number
  autobuild_us?: number
  mem_keys?: string[]
  outcome?: string
}

export type ReadUsageFn = (
  usageLogPath: string,
  since: number,
  agent: string,
) => { readable: boolean; entries: UsageLogRow[] }

function estimatedTokensSaved(tool: string, shown: number, resultCount: number): number {
  if (GRAPH_TOOLS.has(tool) && tool !== 'symbols') return shown * 350 + 100
  if (tool === 'search') return shown * 300 + 100
  if (tool === 'reuse') return resultCount === 0 ? 0 : resultCount * 800 + 1200
  if (tool === 'symbols') return shown * 150
  if (tool === 'mem_query' || tool === 'mem_get') return resultCount === 0 ? 0 : shown * 250 + 100
  if (tool === 'build') return 500
  return 0
}

function exitClass(code: number): 'ok' | 'empty' | 'ambiguous' | 'error' {
  if (code === 0) return 'ok'
  if (code === 1) return 'empty'
  if (code === 2) return 'ambiguous'
  return 'error'
}

function percentile(sorted: number[], q: number): number | null {
  if (sorted.length === 0) return null
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil(sorted.length * q) - 1))
  return sorted[idx] ?? null
}

function pillarFor(tool: string): string {
  if (tool === 'reuse') return 'Reuse'
  if (tool === 'search') return 'Search'
  if (tool === 'symbols') return 'Symbols'
  if (tool === 'build') return 'Build'
  if (GRAPH_TOOLS.has(tool)) return 'Graph'
  if (tool.startsWith('mem_')) return 'Memory'
  return 'Other'
}

export function nearestUnusedIndex<T>(
  items: T[],
  used: Set<number>,
  target: number | { start: number; end: number },
  getT: (item: T) => number,
  accept: (item: T) => boolean,
  maxDiff = 20,
): number {
  const end = typeof target === 'object' && target !== null ? target.end : target
  const start = typeof target === 'object' && target !== null ? target.start : target
  let bestIdx = -1
  let bestDiff = maxDiff
  for (let i = 0; i < items.length; i++) {
    const item = items[i]!
    if (used.has(i) || !accept(item)) continue
    const itemT = getT(item)
    const diff = itemT < start ? start - itemT : itemT > end ? itemT - end : 0
    if (diff <= bestDiff) {
      bestDiff = diff
      bestIdx = i
      if (diff <= 1) break
    }
  }
  return bestIdx
}

function matchEntriesToConv(entries: UsageLogRow[], convEgCalls: ConvEgCall[]): UsageLogRow[] {
  const used = new Set<number>()
  const matched: UsageLogRow[] = []
  for (const call of convEgCalls) {
    const hasMs = typeof call.ts_ms === 'number' && call.ts_ms > 0
    const endMs = hasMs ? call.ts_ms! : call.t * 1000
    const startedMs = typeof call.ms === 'number' && call.ms > 0 ? endMs - call.ms : endMs
    const bestIdx = nearestUnusedIndex(
      entries,
      used,
      hasMs ? { start: startedMs - 500, end: endMs + 500 } : { start: startedMs / 1000, end: endMs / 1000 },
      (e) => (hasMs ? (typeof e.ts_ms === 'number' ? e.ts_ms : e.ts * 1000) : e.ts),
      (e) => {
        if (e.tool !== call.tool) return false
        if (call.repo && typeof e.repo === 'string' && e.repo && e.repo !== call.repo) {
          return false
        }
        return true
      },
      hasMs ? 20_000 : 20,
    )
    if (bestIdx >= 0) {
      used.add(bestIdx)
      matched.push(entries[bestIdx]!)
    }
  }
  return matched.sort((a, b) => (a.ts_ms ?? a.ts * 1000) - (b.ts_ms ?? b.ts * 1000))
}

function emptyMeasured() {
  return {
    calls: 0,
    sized_calls: 0,
    avg_bytes: null,
    p50_ms: null,
    graph: { calls: 0, sized_calls: 0, avg_bytes: null },
    search: { calls: 0, sized_calls: 0, avg_bytes: null },
    memory: { calls: 0, sized_calls: 0, avg_bytes: null },
  }
}

function emptyDoc(doc: SessionDoc, nowSec: number): SessionDoc {
  return {
    ...doc,
    generated_at: nowSec,
    calls: 0,
    errors: 0,
    misses: 0,
    stale: 0,
    reliability_pct: 100,
    miss_rate_pct: 0,
    stale_rate_pct: 0,
    p50_ms: null,
    p95_ms: null,
    saved_tokens: 0,
    net_saved_tokens: 0,
    src_bytes: 0,
    out_bytes: 0,
    saved_dollars: { low: 0, high: 0 },
    previous: null,
    timeline: [],
    recent: [],
    funnel: { ok: 0, empty_miss: 0, ambiguous: 0, errors: 0, stale: 0, truncated: 0 },
    tools: [],
    pillars: [],
    measured: emptyMeasured(),
  }
}

function measuredGroup(rows: UsageLogRow[], pred: (tool: string) => boolean) {
  let calls = 0
  let sumBytes = 0
  let sized = 0
  for (const e of rows) {
    if (!pred(e.tool)) continue
    calls++
    if (typeof e.output_bytes === 'number') {
      sumBytes += e.output_bytes
      sized++
    }
  }
  return { calls, sized_calls: sized, avg_bytes: sized > 0 ? Math.round(sumBytes / sized) : null }
}

/**
 * Filter a repo-wide `eg session --json` document down to calls recorded in
 * THIS conversation's ledger, preventing cross-chat leakage.
 */
export function scopeSessionDocToConversation(
  doc: SessionDoc,
  usageLogPath: string,
  convEgCalls: ConvEgCall[],
  since: number,
  nowSec: number,
  readUsage: ReadUsageFn,
  globalUsageLogPath = '',
): SessionDoc {
  if (!doc) return doc
  if (!Array.isArray(convEgCalls) || convEgCalls.length === 0) {
    return emptyDoc(doc, nowSec)
  }

  const agent = doc.scope?.agent || 'antigravity'
  const { readable, entries } = readUsage(usageLogPath, since, agent)
  let matched = readable ? matchEntriesToConv(entries, convEgCalls) : []
  const repo = typeof doc.scope?.repo === 'string' ? doc.scope.repo : ''

  if (matched.length < convEgCalls.length && repo && globalUsageLogPath) {
    const repoPrefix = repo.endsWith('/') ? repo : `${repo}/`
    const globalRes = readUsage(globalUsageLogPath, since, agent)
    if (globalRes.readable) {
      const worktreeEntries = globalRes.entries.filter(
        (e) => typeof e.repo === 'string' && (e.repo.startsWith(repoPrefix) || (!readable && e.repo === repo)),
      )
      if (worktreeEntries.length > 0) {
        matched = matchEntriesToConv([...entries, ...worktreeEntries], convEgCalls)
      }
    }
  }

  if (!readable && matched.length === 0) {
    return doc.calls <= convEgCalls.length ? doc : emptyDoc(doc, nowSec)
  }
  if (matched.length === 0) {
    return emptyDoc(doc, nowSec)
  }

  let errors = 0
  let misses = 0
  let stale = 0
  let savedTokens = 0
  let netSavedTokens = 0
  let srcBytesTotal = 0
  let outBytesTotal = 0
  const allLats: number[] = []
  const funnel = { ok: 0, empty_miss: 0, ambiguous: 0, errors: 0, stale: 0, truncated: 0 }
  const toolMap = new Map<
    string,
    { tool: string; calls: number; errors: number; misses: number; stale: number; lats: number[]; saved_tokens: number; items: number }
  >()
  const pillarMap = new Map<string, { pillar: string; calls: number; saved_tokens: number }>()

  for (const e of matched) {
    const cls = exitClass(e.exit_code ?? 0)
    const rc = Math.max(0, Number(e.result_count) || 0)
    const shown = Math.max(0, Number(e.shown ?? e.result_count) || 0)
    const latMs = typeof e.latency_us === 'number' ? e.latency_us / 1000 : null
    const saved = cls === 'ok' ? estimatedTokensSaved(e.tool, shown, rc) : 0

    if (e.stale) {
      stale++
      funnel.stale++
    }
    if (e.truncated) funnel.truncated++
    if ((e.exit_code ?? 0) === 0) funnel.ok++
    else if (e.exit_code === 1) funnel.empty_miss++
    else if (e.exit_code === 2) funnel.ambiguous++
    else funnel.errors++

    if (cls === 'error') errors++
    else if (cls === 'empty') misses++
    else if (cls === 'ok') {
      savedTokens += saved
      const net = typeof e.net_saved_tokens === 'number' ? e.net_saved_tokens : typeof e.net_tokens_saved === 'number' ? e.net_tokens_saved : saved
      netSavedTokens += net
      if (typeof e.src_bytes === 'number') srcBytesTotal += e.src_bytes
      if (typeof e.output_bytes === 'number') outBytesTotal += e.output_bytes
    }

    if (latMs !== null) allLats.push(latMs)

    const ta = toolMap.get(e.tool) ?? {
      tool: e.tool,
      calls: 0,
      errors: 0,
      misses: 0,
      stale: 0,
      lats: [],
      saved_tokens: 0,
      items: 0,
    }
    ta.calls++
    if (e.stale) ta.stale++
    if (cls === 'error') ta.errors++
    else if (cls === 'empty') ta.misses++
    else if (cls === 'ok') {
      ta.saved_tokens += saved
      ta.items += shown
    }
    if (latMs !== null) ta.lats.push(latMs)
    toolMap.set(e.tool, ta)

    const pName = pillarFor(e.tool)
    if (pName !== 'Other' || saved > 0) {
      const pa = pillarMap.get(pName) ?? { pillar: pName, calls: 0, saved_tokens: 0 }
      pa.calls++
      pa.saved_tokens += saved
      pillarMap.set(pName, pa)
    }
  }

  allLats.sort((a, b) => a - b)
  const calls = matched.length
  const tools = [...toolMap.values()]
    .map((ta) => {
      ta.lats.sort((a, b) => a - b)
      return {
        tool: ta.tool,
        calls: ta.calls,
        errors: ta.errors,
        misses: ta.misses,
        stale: ta.stale,
        miss_rate_pct: (100 * ta.misses) / ta.calls,
        p50_ms: percentile(ta.lats, 0.5),
        p95_ms: percentile(ta.lats, 0.95),
        saved_tokens: ta.saved_tokens,
        items: ta.items,
      }
    })
    .sort((a, b) => a.tool.localeCompare(b.tool))

  const pillars = [...pillarMap.values()]
    .map((p) => ({
      ...p,
      share_pct: savedTokens > 0 ? (100 * p.saved_tokens) / savedTokens : 0,
    }))
    .sort((a, b) => b.saved_tokens - a.saved_tokens || b.calls - a.calls)

  const recent = [...matched]
    .reverse()
    .slice(0, 12)
    .map((e) => {
      const cls = exitClass(e.exit_code ?? 0)
      const rc = Math.max(0, Number(e.result_count) || 0)
      const shown = Math.max(0, Number(e.shown ?? e.result_count) || 0)
      const saved = cls === 'ok' ? estimatedTokensSaved(e.tool, shown, rc) : 0
      const netSaved = typeof e.net_saved_tokens === 'number' ? e.net_saved_tokens : typeof e.net_tokens_saved === 'number' ? e.net_tokens_saved : saved
      return {
        t: Math.floor(e.ts),
        tool: e.tool,
        outcome: e.outcome || cls,
        latency_ms: typeof e.latency_us === 'number' ? Math.round((e.latency_us / 1000) * 100) / 100 : null,
        items: shown,
        saved_tokens: saved,
        net_saved_tokens: cls === 'ok' ? netSaved : 0,
        output_bytes: e.output_bytes ?? null,
        ...(typeof e.src_bytes === 'number' ? { src_bytes: e.src_bytes } : {}),
        stale: Boolean(e.stale),
        ...(typeof e.dup === 'number' || typeof e.dup === 'boolean' ? { dup: Boolean(e.dup) } : {}),
        ...(typeof e.autobuild_us === 'number' ? { autobuild_ms: Math.round((e.autobuild_us / 1000) * 100) / 100 } : {}),
        ...(Array.isArray(e.mem_keys) ? { mem_keys: e.mem_keys } : {}),
      }
    })

  const start = since > 0 ? since : Math.floor(matched[0]!.ts)
  const step = Math.max(1, (nowSec - start) / TIMELINE_BUCKETS)
  const timeline = Array.from({ length: TIMELINE_BUCKETS }, (_, i) => {
    const lo = start + step * i
    const hi = i + 1 === TIMELINE_BUCKETS ? Infinity : lo + step
    const bucket = matched.filter((e) => e.ts >= lo && e.ts < hi)
    let bErr = 0
    let bSaved = 0
    let bGraph = 0
    let bReuse = 0
    let bMemory = 0
    for (const e of bucket) {
      if (GRAPH_TOOLS.has(e.tool)) bGraph++
      else if (SEARCH_TOOLS.has(e.tool)) bReuse++
      else if (e.tool.startsWith('mem_')) bMemory++
      const cls = exitClass(e.exit_code ?? 0)
      if (cls === 'error') bErr++
      else if (cls === 'ok') {
        const rc = Math.max(0, Number(e.result_count) || 0)
        const shown = Math.max(0, Number(e.shown ?? e.result_count) || 0)
        bSaved += estimatedTokensSaved(e.tool, shown, rc)
      }
    }
    return { t: Math.floor(lo), calls: bucket.length, errors: bErr, saved_tokens: bSaved, graph: bGraph, reuse: bReuse, memory: bMemory }
  })

  const nonDiag = matched.filter((e) => !DIAG_TOOLS.has(e.tool))
  const mLats = nonDiag
    .map((e) => (typeof e.latency_us === 'number' ? e.latency_us / 1000 : null))
    .filter((v): v is number => v !== null)
    .sort((a, b) => a - b)
  let sumBytes = 0
  let sized = 0
  for (const e of nonDiag) {
    if (typeof e.output_bytes === 'number') {
      sumBytes += e.output_bytes
      sized++
    }
  }
  const measured = {
    calls: nonDiag.length,
    sized_calls: sized,
    avg_bytes: sized > 0 ? Math.round(sumBytes / sized) : null,
    p50_ms: percentile(mLats, 0.5),
    graph: measuredGroup(nonDiag, (t) => GRAPH_TOOLS.has(t)),
    search: measuredGroup(nonDiag, (t) => SEARCH_TOOLS.has(t)),
    memory: measuredGroup(nonDiag, (t) => t.startsWith('mem_')),
  }

  const dollars = savedTokens * PRICE_PER_TOKEN
  return {
    ...doc,
    generated_at: nowSec,
    calls,
    errors,
    misses,
    stale,
    reliability_pct: (100 * (calls - errors)) / calls,
    miss_rate_pct: (100 * misses) / calls,
    stale_rate_pct: (100 * stale) / calls,
    p50_ms: percentile(allLats, 0.5),
    p95_ms: percentile(allLats, 0.95),
    saved_tokens: savedTokens,
    net_saved_tokens: netSavedTokens,
    src_bytes: srcBytesTotal,
    out_bytes: outBytesTotal,
    saved_dollars: { low: dollars * CACHE_LOW, high: dollars * CACHE_HIGH },
    timeline,
    recent,
    funnel,
    tools,
    pillars,
    measured,
  }
}
