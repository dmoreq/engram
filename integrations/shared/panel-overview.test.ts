import { test } from 'node:test'
import assert from 'node:assert/strict'
import { bento, overviewBlocks, overviewColumns } from './panel-overview.ts'
import { CELL_PX, CW, GAP, X, capPct, tierOf } from './panel-kit.ts'
import { parseSessionDoc, toViewModel } from './session-view.ts'

const DOC = JSON.stringify({
  schema: 'engram.session/2', calls: 10, errors: 0, misses: 1, stale: 0, reliability_pct: 100, miss_rate_pct: 10, stale_rate_pct: 0,
  p50_ms: 20, p95_ms: 120, saved_tokens: 12345, saved_dollars: { low: 0.04, high: 0.12 }, generated_at: 1000,
  scope: { repo: '/w/engram', agent: 'claude-code', since: 0 }, tools: [], pillars: [], recent: [],
})
const vm = toViewModel(parseSessionDoc(DOC)!, {})
const draw = (blocks: ({ draw: (y: number) => string } | null | false)[]) => blocks.map(b => (b ? b.draw(0) : '')).join('')

test('tierOf cuts at 45 and 85 columns and defaults to normal', () => {
  assert.deepEqual([24, 44, 45, 58, 84, 85, 140].map(tierOf), ['compact', 'compact', 'normal', 'normal', 'normal', 'wide', 'wide'])
  assert.equal(tierOf(undefined), 'normal')
})

test('capPct keeps a wide pane to a fixed pixel width and never passes 100', () => {
  assert.equal(capPct(440, 110), Math.round((100 * 440) / (110 * CELL_PX)))
  assert.equal(capPct(440, 40), 100)
  assert.equal(capPct(440, undefined), 92)
})

test('compact bento stacks Saved, Adoption and the tiles in one column', () => {
  assert.equal(bento(vm).length, 1)
  const stacked = bento(vm, true)
  assert.equal(stacked.length, 3)
  assert.deepEqual(stacked.map(b => b.h), [192, 108, 76])
  // A card's path ends at x + w - 12: full width (376) for Saved and Adoption, half width (184) for the left tile.
  const right = (n: number) => `H${X + n - 12}`
  assert.ok(stacked[0]!.draw(0).includes(right(CW)) && stacked[1]!.draw(0).includes(right(CW)))
  assert.ok(stacked[2]!.draw(0).includes(right((CW - GAP) / 2)))
  assert.ok(bento(vm)[0]!.draw(0).includes(right((CW - GAP) / 2)))
  assert.ok(!stacked[0]!.draw(0).includes(right((CW - GAP) / 2)))
})

test('the wide split keeps every block of the single column, once', () => {
  const [left, right] = overviewColumns(vm, '')
  const single = overviewBlocks(vm, '').filter(Boolean).length
  assert.equal(left.filter(Boolean).length + right.filter(Boolean).length, single)
  assert.equal(draw(left) + draw(right), draw(overviewBlocks(vm, '')))
})
