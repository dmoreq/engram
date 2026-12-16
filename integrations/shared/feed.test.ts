import assert from 'node:assert/strict'
import { test } from 'node:test'

import { ageShort, liveOf } from './feed.ts'
import type { Recent } from './feed.ts'

const call = (t: number, tool: string, outcome: Recent['outcome'] = 'ok'): Recent => ({
  t, tool, outcome, latency_ms: 1.5, items: 3, saved_tokens: 900, stale: false,
})

test('age uses the shortest unit', () => {
  assert.deepEqual([ageShort(3), ageShort(89), ageShort(120), ageShort(7200)], ['3s', '89s', '2m', '2h'])
})

test('engram and host rows merge newest first; engram ledger entries are not repeated', () => {
  const ledger = [{ t: 98, k: 'discover' }, { t: 99, k: 'eg:search' }, { t: 90, k: 'edit' }]
  const live = liveOf([call(99, 'search'), call(80, 'callers', 'empty')], ledger, 100)
  assert.deepEqual(live.rows.map(r => r.label), ['search', 'rg', 'edit', 'callers'])
  assert.equal(live.rows[1].engram, false)
  assert.equal(live.rows[3].level, 'warn')
  assert.match(live.rows[0].detail, /1.5 ms/)
})

test('status is live within two minutes and idle after', () => {
  assert.equal(liveOf([call(95, 'search')], [], 100).status.text, 'engram live  5s')
  assert.equal(liveOf([call(95, 'search')], [], 100).status.level, 'ok')
  assert.equal(liveOf([call(0, 'search')], [], 600).status.text, 'engram idle  10m')
  assert.equal(liveOf(undefined, [], 100).status.text, 'no engram call yet')
})

test('older host entries are dropped once the journal feed is full', () => {
  const recent = Array.from({ length: 10 }, (_, i) => call(100 - i, 'search'))
  const live = liveOf(recent, [{ t: 5, k: 'discover' }], 101)
  assert.equal(live.rows.length, 10)
  assert.ok(live.rows.every(r => r.engram))
})
