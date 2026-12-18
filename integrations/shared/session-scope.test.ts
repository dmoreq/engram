import { test } from 'node:test'
import assert from 'node:assert/strict'
import { scopeSessionDocToConversation, type UsageLogRow } from './session-scope.ts'
import type { SessionDoc } from './session-view.ts'

const baseDoc = (repo: string): SessionDoc => ({
  schema: 'engram.session/2',
  engram_version: '1.5.0',
  generated_at: 1000,
  scope: { repo, agent: 'opencode', since: 800 },
  calls: 2,
  errors: 0,
  misses: 0,
  stale: 0,
  reliability_pct: 100,
  miss_rate_pct: 0,
  stale_rate_pct: 0,
  p50_ms: 10,
  p95_ms: 20,
  saved_tokens: 2000,
  saved_dollars: { low: 0.01, high: 0.02 },
  index: { symbols: 500, stale_files: 0 },
  tools: [],
  pillars: [],
})

test('scopeSessionDocToConversation isolates calls to current conversation and preserves index', () => {
  const rows: UsageLogRow[] = [
    { ts: 900, ts_ms: 900_000, tool: 'search', repo: '/r', agent: 'opencode', exit_code: 0, result_count: 2, shown: 2, latency_us: 10_000, output_bytes: 400, src_bytes: 4000 },
    { ts: 910, ts_ms: 910_000, tool: 'context', repo: '/r', agent: 'opencode', exit_code: 0, result_count: 3, shown: 3, latency_us: 15_000, output_bytes: 600, src_bytes: 6000 },
  ]
  const scoped = scopeSessionDocToConversation(
    baseDoc('/r'),
    '/r/.engram/usage.log',
    [{ t: 900, ts_ms: 900_050, repo: '/r', tool: 'search', ms: 50 }],
    800,
    1000,
    () => ({ readable: true, entries: rows }),
  )
  assert.equal(scoped.calls, 1)
  assert.equal(scoped.tools[0]?.tool, 'search')
  assert.equal(scoped.src_bytes, 4000)
  assert.deepEqual(scoped.index, { symbols: 500, stale_files: 0 })
})
