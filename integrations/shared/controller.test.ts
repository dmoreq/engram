import { test } from 'node:test'
import assert from 'node:assert/strict'
import { SessionController, buildSessionArgs, describeEgFailure } from './controller.ts'
import type { SessionDoc } from './session-view.ts'

const mkDoc = (calls: number, engineVer = 1): SessionDoc => ({
  schema: 'engram.session/2',
  calls,
  errors: 0,
  misses: 0,
  stale: 0,
  reliability_pct: 100,
  miss_rate_pct: 0,
  stale_rate_pct: 0,
  p50_ms: 5,
  p95_ms: 10,
  saved_tokens: calls * 300,
  saved_dollars: { low: 0.01, high: 0.02 },
  engine: { index: { exists: true, symbols: engineVer * 100 } },
  tools: [],
  pillars: [],
})

test('buildSessionArgs includes --window and --compare or --engine-only cleanly', () => {
  assert.deepEqual(
    buildSessionArgs({ root: '/r', since: 100, window: '30d', compare: true, agent: 'opencode' }),
    ['session', '--json', '--since', '100', '--agent', 'opencode', '--root', '/r', '--window', '30d', '--compare'],
  )
  assert.deepEqual(
    buildSessionArgs({ root: '/r', engineOnly: true }),
    ['session', '--json', '--engine-only', '--root', '/r'],
  )
})

test('describeEgFailure maps ENOENT, timeout, exit 2, exit 5, and generic exit', () => {
  assert.match(describeEgFailure('ENOENT'), /not found/)
  assert.match(describeEgFailure(1, '', true), /timed out/)
  assert.match(describeEgFailure(2), /too old/)
  assert.match(describeEgFailure(5), /schema skew/)
  assert.match(describeEgFailure(6, 'boom\nmore'), /eg exit 6: boom/)
})

test('SessionController caches per-window docs, deduplicates concurrent calls, and invalidates on usage probe', async () => {
  let runs = 0
  let engineRuns = 0
  const ctrl = new SessionController({
    runSession: async ({ window, engineOnly }) => {
      if (engineOnly) {
        engineRuns++
        return { doc: null, engine: { index: { exists: true, symbols: 999 } }, error: '' }
      }
      runs++
      await new Promise((r) => setTimeout(r, 10))
      return { doc: mkDoc(window === '30d' ? 50 : 5), engine: null, error: '' }
    },
  })

  // Concurrent requests for the same window coalesce into 1 spawn
  const [a, b] = await Promise.all([
    ctrl.getSession({ cacheKey: 'c1:30d', repo: '/r', winId: '30d', since: 0, agent: 'opencode', nowMs: 1000 }),
    ctrl.getSession({ cacheKey: 'c1:30d', repo: '/r', winId: '30d', since: 0, agent: 'opencode', nowMs: 1000 }),
  ])
  assert.equal(runs, 1)
  assert.equal(a.doc?.calls, 50)
  assert.equal(b.doc?.calls, 50)

  // Within TTL (120s for 30d), cached hit spawns 0 times
  const c = await ctrl.getSession({ cacheKey: 'c1:30d', repo: '/r', winId: '30d', since: 0, agent: 'opencode', nowMs: 5000 })
  assert.equal(runs, 1)
  assert.equal(c.doc?.calls, 50)

  // Engine change triggers --engine-only patch without full re-run
  ctrl.recordProbe('/r', { engineChanged: true })
  const d = await ctrl.getSession({ cacheKey: 'c1:30d', repo: '/r', winId: '30d', since: 0, agent: 'opencode', nowMs: 10_000 })
  assert.equal(runs, 1)
  assert.equal(engineRuns, 1)
  assert.equal(d.doc?.engine?.index?.symbols, 999)

  // Usage change invalidates cached docs
  ctrl.recordProbe('/r', { usageChanged: true })
  await ctrl.getSession({ cacheKey: 'c1:30d', repo: '/r', winId: '30d', since: 0, agent: 'opencode', nowMs: 10_500 })
  assert.equal(runs, 2)
})

test('SessionController runSingleFlightBuild rejects concurrent builds and clears repo cache', async () => {
  let builds = 0
  const ctrl = new SessionController({
    runSession: async () => ({ doc: mkDoc(1), engine: null, error: '' }),
    runBuild: async () => {
      builds++
      await new Promise((r) => setTimeout(r, 20))
      return { ok: true, error: '', durationMs: 20 }
    },
  })

  const [r1, r2] = await Promise.all([ctrl.runSingleFlightBuild('/r'), ctrl.runSingleFlightBuild('/r')])
  assert.equal(builds, 1)
  assert.equal(r1.ok, true)
  assert.equal(r2.conflict, true)
})
