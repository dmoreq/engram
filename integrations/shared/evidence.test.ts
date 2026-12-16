import assert from 'node:assert/strict'
import { test } from 'node:test'

import { proofOf } from './evidence.ts'
import type { Entry } from './ledger.ts'

const e = (t: number, k: string, n?: number, ms?: number, extra: Partial<Entry> = {}): Entry => ({ t, k, n, ms, ...extra })

test('nothing measured gives no proof', () => {
  assert.equal(proofOf([e(1, 'discover'), e(2, 'edit')], 0), null)
})

test('sizes are measured tokens per side and the gap needs a sample on both', () => {
  const list = [
    e(1, 'eg:search', 400, 10), e(2, 'eg:context', 400, 12), e(3, 'eg:search', 400, 14),
    e(4, 'discover', 1200, 40), e(5, 'discover', 1200, 50), e(6, 'discover', 1200, 60), e(7, 'read', 2400, 5),
  ]
  const proof = proofOf(list, 0)!
  assert.deepEqual(proof.sizes.map(s => [s.key, s.calls, s.avg, s.total]), [['engram', 3, 100, 300], ['discover', 3, 300, 900], ['read', 1, 600, 600]])
  assert.equal(proof.sizes[0].value, '100/call  300')
  assert.match(proof.gap, /67% smaller .*~600 tok fewer over 3 calls/)
  assert.equal(proofOf(list.slice(0, 4), 0)!.gap, '')
})

test('second look counts engram lookups followed by discovery, and skips pending ones', () => {
  const list = [
    e(1, 'eg:search', 4), e(2, 'discover', 4), e(3, 'edit'), e(4, 'edit'),
    e(5, 'eg:context', 4), e(6, 'edit'), e(7, 'edit'), e(8, 'edit'),
    e(9, 'eg:callers', 4), e(10, 'edit'), e(11, 'edit'), e(12, 'edit'),
    e(13, 'eg:search', 4),
  ]
  const row = proofOf(list, 0)!.rows.find(r => r.label === 'Needed a second look')!
  assert.equal(row.value, '33%')
  assert.match(row.caption, /1 of 3/)
  assert.equal(row.level, 'warn')
})

test('latency compares medians once both sides have three timed calls', () => {
  const list = [
    e(1, 'eg:search', 4, 10), e(2, 'eg:search', 4, 20), e(3, 'eg:search', 4, 30),
    e(4, 'discover', 4, 100), e(5, 'discover', 4, 200), e(6, 'discover', 4, 300),
  ]
  const row = proofOf(list, 0)!.rows.find(r => r.label === 'Latency p50')!
  assert.equal(row.value, '20 ms vs 200 ms')
  assert.equal(row.level, 'ok')
})

test('steering counts reminders used and missed lookups', () => {
  const list = [
    e(1, 'discover', 4, 1, { sym: true, h: true }), e(2, 'eg:search', 4, 1), e(3, 'edit'), e(4, 'edit'),
    e(5, 'discover', 4, 1, { sym: true, h: true }), e(6, 'edit'), e(7, 'edit'), e(8, 'edit'),
    e(9, 'discover', 4, 1, { sym: false }),
  ]
  const rows = proofOf(list, 0)!.rows
  assert.equal(rows.find(r => r.label === 'Reminders used')!.value, '1 of 2')
  assert.equal(rows.find(r => r.label === 'Lookups engram could answer')!.value, '2')
})

test('the window start drops older entries', () => {
  assert.equal(proofOf([e(1, 'eg:search', 40, 1)], 5), null)
})

test('breakdown splits graph vs search and computes sizeRatio and speedup', () => {
  const list = [
    e(1, 'eg:context', 400, 10), e(2, 'eg:impact', 400, 10), e(3, 'eg:search', 800, 10),
    e(4, 'discover', 4000, 200), e(5, 'discover', 4000, 200), e(6, 'discover', 4000, 200),
    e(7, 'read', 2000, 5),
  ]
  const proof = proofOf(list, 0)!
  assert.deepEqual(proof.breakdown.map(b => [b.label, b.calls, b.avg]), [
    ['engram graph', 2, 100],
    ['engram search', 1, 200],
    ['Read', 1, 500],
    ['Grep / shell', 3, 1000],
  ])
  assert.equal(proof.sizeRatio, 'engram answers are 7.5× smaller than shell search')
  assert.equal(proof.speedup, '20× faster')
})

test('diagnostic eg calls are excluded from proof and mem_query appears in breakdown', () => {
  const list = [
    e(1, 'eg:session', 4000, 100),
    e(2, 'eg:usage', 4000, 100),
    e(3, 'eg:other', 4000, 100),
    e(4, 'eg:mem_query', 800, 10),
    e(5, 'eg:search', 400, 10),
    e(6, 'discover', 4000, 200),
  ]
  const proof = proofOf(list, 0)!
  assert.equal(proof.sizes[0].calls, 2)
  assert.equal(proof.sizes[0].avg, 150)
  assert.equal(proof.breakdown.some(b => b.label === 'engram memory' && b.calls === 1), true)
})

test('proofOf falls back to eg-measured output_bytes and p50_ms when host ledger lacks pure eg samples', () => {
  const list = [
    e(1, 'discover', 1600, 100),
    e(2, 'discover', 1600, 200),
    e(3, 'discover', 1600, 300),
  ]
  const proof = proofOf(list, 0, {
    calls: 4,
    sized_calls: 4,
    avg_bytes: 800,
    p50_ms: 10,
    graph: { calls: 2, sized_calls: 2, avg_bytes: 600 },
    search: { calls: 2, sized_calls: 2, avg_bytes: 1000 },
  })!
  assert.equal(proof.source, 'mixed')
  assert.equal(proof.tiles[0].value, '200')
  assert.equal(proof.tiles[1].value, '10')
  assert.equal(proof.speedup, '20× faster')
  assert.equal(proof.breakdown.find(b => b.label === 'engram graph')?.calls, 2)
})
