import { test } from 'node:test'
import assert from 'node:assert/strict'
import {
  TABS, adoption, ageLabel, parseSessionDoc, scopeLabel, toViewModel, windowSince,
  type SessionDoc,
} from './session-view.ts'

const base: SessionDoc = {
  schema: 'engram.session/2', calls: 10, errors: 1, misses: 1, stale: 0,
  reliability_pct: 96, miss_rate_pct: 10, stale_rate_pct: 0, p50_ms: 20, p95_ms: 120,
  saved_tokens: 12_345, saved_dollars: { low: 0.04, high: 0.12 },
  generated_at: 1000, scope: { repo: '/w/engram', agent: 'antigravity', since: 400 },
  previous: { calls: 8, saved_tokens: 6000, reliability_pct: 98, p95_ms: 240, stale: 1, stale_rate_pct: 12.5 },
  timeline: [
    { t: 400, calls: 4, errors: 1, saved_tokens: 1000, graph: 2, reuse: 1, memory: 1 },
    { t: 700, calls: 6, errors: 0, saved_tokens: 2000, graph: 3, reuse: 2, memory: 1 },
  ],
  funnel: { ok: 8, empty_miss: 1, ambiguous: 0, errors: 1, stale: 0, truncated: 0 },
  tools: [
    { tool: 'search', calls: 6, errors: 0, misses: 1, stale: 0, miss_rate_pct: 16.7, p50_ms: 10, p95_ms: 50, saved_tokens: 9000 },
    { tool: 'callers', calls: 4, errors: 1, misses: 0, stale: 0, miss_rate_pct: 0, p50_ms: 30, p95_ms: 90, saved_tokens: 3345 },
  ],
  pillars: [{ pillar: 'Graph', calls: 4, saved_tokens: 3345, share_pct: 27.1 }],
}

test('saved hero and adoption bind cleanly', () => {
  const vm = toViewModel(base, { ledger: [500, 600, 700].map(t => ({ t, k: 'discover' })), now: 1010 })
  assert.equal(vm.kind, 'ready')
  assert.deepEqual([vm.saved.value, vm.saved.unit], ['12.3k', 'tok'])
  assert.equal(vm.saved.caption, 'about $0.04\u20130.12')
  assert.equal(vm.saved.delta?.text, '+106%')
  assert.equal(vm.adoption.value, '77%')
  assert.equal(vm.adoption.caption, '10 of 13 lookups')
})

test('adoption counts only discovery calls inside the window', () => {
  const vm = toViewModel(base, { ledger: [100, 399, 400, 900].map(t => ({ t, k: 'discover' })) })
  assert.equal(vm.adoption.caption, '10 of 12 lookups')
  assert.equal(toViewModel({ ...base, calls: 0 }).adoption.value, '-')
  assert.equal(adoption(3, 1).pct, 75)
  assert.equal(adoption(0, 0).pct, null)
})

test('attention collects up to 3 actionable items and clears when healthy', () => {
  const healthy = toViewModel(base)
  assert.equal(healthy.attention.length, 0)
  assert.equal(healthy.status.level, 'ok')
  assert.equal(healthy.status.count, 0)

  const sick = toViewModel({
    ...base,
    reliability_pct: 80,
    p95_ms: 900,
    engine: {
      index: { exists: true, files: 100, stale_files: 6 },
      memory: { exists: true, notes: 10, valid: 7, changed: 1, lost: 2, stale_keys: ['alpha', 'beta'] },
    },
  })
  assert.equal(sick.attention.length, 1)
  assert.equal(sick.status.count, 1)
  assert.equal(sick.status.level, 'warn')
  assert.equal(sick.attention[0]!.action, 'rebuild')

  const memOnly = toViewModel({
    ...base,
    engine: { memory: { exists: true, notes: 10, valid: 0, changed: 5, lost: 1, stale_keys: ['a', 'b', 'c'] } },
  })
  assert.equal(memOnly.attention.length, 0)
  assert.equal(memOnly.status.level, 'ok')
  assert.equal(memOnly.status.count, 0)
})

test('swimlanes mark second-look grep amber and regular grep muted', () => {
  const ledger = [
    { t: 500, k: 'eg:search' },
    { t: 510, k: 'discover', code: true },
    { t: 520, k: 'edit', code: true },
    { t: 600, k: 'read' },
    { t: 610, k: 'read' },
    { t: 620, k: 'read' },
    { t: 630, k: 'discover', code: true },
  ]
  const vm = toViewModel(base, { ledger, now: 1000 })
  assert.equal(vm.swimlanes.grepCount, 2)
  assert.equal(vm.swimlanes.secondLookCount, 1)
  assert.equal(vm.swimlanes.grep[0]!.secondLook, true)
  assert.equal(vm.swimlanes.grep[1]!.secondLook, false)
  assert.equal(vm.swimlanes.editCount, 1)
  assert.equal(vm.swimlanes.chatAdoptionPct, 33)
  assert.equal(vm.swimlanes.spanLabel, 'last 2 minutes')
})

test('deltas colour by meaning rather than arrow direction', () => {
  const vm = toViewModel(base)
  assert.equal(vm.deltas.length, 4)
  const byName = Object.fromEntries(vm.deltas.map(d => [d.name, d]))
  assert.equal(byName.Calls!.level, 'ok')
  assert.equal(byName.Saved!.level, 'ok')
  assert.equal(byName.Reliable!.level, 'warn')
  assert.equal(byName['Out of date']!.level, 'ok')
  assert.equal(toViewModel({ ...base, previous: null }).deltas.length, 0)
})

test('small previous bases show raw count, zero-call previous hides delta, huge growth uses multiplier', () => {
  const small = toViewModel({ ...base, previous: { ...base.previous!, calls: 2, saved_tokens: 3 } })
  assert.equal(small.saved.delta?.text, 'was 3')
  const emptyPrev = toViewModel({ ...base, previous: { ...base.previous!, calls: 0, saved_tokens: 0 } })
  assert.equal(emptyPrev.saved.delta, null)
  assert.equal(emptyPrev.deltas.length, 0)
  const huge = toViewModel({ ...base, saved_tokens: 14_000, previous: { ...base.previous!, calls: 5, saved_tokens: 1000 } })
  assert.equal(huge.saved.delta?.text, '14\u00D7')
  assert.equal(toViewModel({ ...base, previous: null }).saved.delta, null)
})

test('tools include abbr, savedTokens, detailLine, and rank by saved tokens', () => {
  const vm = toViewModel(base)
  assert.equal(vm.tools[0]!.name, 'search')
  assert.equal(vm.tools[0]!.abbr, 'SE')
  assert.equal(vm.tools[0]!.savedTokens, 9000)
  assert.match(vm.tools[0]!.detailLine, /Time p50 \/ p95 10 \/ 50 ms/)
  assert.equal(Math.round(vm.tools.reduce((a, t) => a + t.sharePct, 0)), 100)
  assert.equal(vm.tools[1]!.level, 'bad')
})

test('outcomes use Story labels and levels', () => {
  const vm = toViewModel(base)
  assert.deepEqual(vm.outcomes.map(o => [o.label, o.level]), [['Found it', 'ok'], ['Missed', 'warn'], ['Blocked', 'bad']])
})

test('activity carries pillar counts, peak, and time axis', () => {
  const a = toViewModel(base).activity
  assert.equal(a.peak, 6)
  assert.equal(a.bars[0]!.graph, 2)
  assert.equal(a.bars[0]!.reuse, 1)
  assert.equal(a.bars[0]!.memory, 1)
  assert.match(a.from, /^\d\d:\d\d$/)
  assert.equal(a.summary, '10 calls, peak 6')
})

test('empty states preserve waiting vs elsewhere with repo counts', () => {
  const waiting = toViewModel({ ...base, calls: 0 })
  assert.equal(waiting.kind, 'waiting')
  assert.deepEqual(waiting.elsewhereRepos, [])
  const away = toViewModel({ ...base, calls: 0, elsewhere: { calls: 3, repos: [{ name: 'other', calls: 3 }] } })
  assert.equal(away.kind, 'elsewhere')
  assert.deepEqual(away.elsewhereRepos, [{ name: 'other', calls: 3 }])
})

test('projects place current repo first, then elsewhere repos sorted by calls', () => {
  const vm = toViewModel({
    ...base,
    calls: 5,
    elsewhere: { calls: 12, repos: [{ name: 'gateway', calls: 9 }, { name: 'billing', calls: 3 }] },
  })
  assert.deepEqual(vm.projects.map(p => [p.name, p.calls, !!p.current]), [
    ['engram', 5, true],
    ['gateway', 9, false],
    ['billing', 3, false],
  ])
})

test('footer, scopeLabel, ageLabel, windowSince, parseSessionDoc, and TABS', () => {
  const vm = toViewModel({ ...base, engram_version: '1.6.0' }, { now: 1005 })
  assert.match(vm.footer, /^antigravity \/ since \d\d:\d\d {2}\| {2}eg 1\.6\.0 {2}\| {2}5s ago$/)
  assert.match(scopeLabel(base), /^antigravity \/ since \d\d:\d\d$/)
  assert.equal(ageLabel(0, 600), '10m ago')
  assert.equal(ageLabel(undefined, 5), '')
  assert.equal(windowSince('session', 100, 1000), 100)
  assert.equal(windowSince('1h', 100, 10_000), 6400)
  assert.equal(parseSessionDoc('{"schema":"x"}'), null)
  assert.equal(parseSessionDoc('not json'), null)
  assert.deepEqual(TABS.map(t => t.id), ['overview', 'evidence', 'engine', 'tools'])
})

test('an older document without new fields still builds a valid view', () => {
  const old = {
    schema: 'engram.session/2', calls: 2, errors: 0, misses: 0, stale: 0,
    reliability_pct: 100, miss_rate_pct: 0, stale_rate_pct: 0, p50_ms: 5, p95_ms: 9,
    saved_tokens: 100, saved_dollars: { low: 0, high: 0 },
    tools: [{ tool: 'search', calls: 2, saved_tokens: 100 }], pillars: [],
  } as unknown as SessionDoc
  const vm = toViewModel(old)
  assert.equal(vm.kind, 'ready')
  assert.equal(vm.saved.caption, '')
  assert.equal(vm.attention.length, 0)
  assert.equal(vm.deltas.length, 0)
  assert.equal(vm.activity.bars.length, 0)
})
