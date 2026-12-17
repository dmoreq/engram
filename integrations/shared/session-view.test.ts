import { test } from 'node:test'
import assert from 'node:assert/strict'
import {
  CUE, TABS, adoption, ageLabel, diagnostics, parseSessionDoc, scopeLabel, toViewModel, windowSince,
  type SessionDoc,
} from './session-view.ts'

const base: SessionDoc = {
  schema: 'engram.session/2', calls: 10, errors: 1, misses: 1, stale: 0,
  reliability_pct: 100, miss_rate_pct: 10, stale_rate_pct: 0, p50_ms: 20, p95_ms: 120,
  saved_tokens: 12_345, saved_dollars: { low: 0.04, high: 0.12 },
  generated_at: 1000, scope: { repo: '/w/engram', agent: 'claude-code', since: 400 },
  previous: { calls: 8, saved_tokens: 6000, reliability_pct: 100, p95_ms: 240 },
  timeline: [{ t: 0, calls: 4, errors: 1, saved_tokens: 1 }, { t: 1, calls: 6, errors: 0, saved_tokens: 2 }],
  funnel: { ok: 8, empty_miss: 1, ambiguous: 0, errors: 1, stale: 0, truncated: 0 },
  anomalies: [],
  tools: [
    { tool: 'search', calls: 6, errors: 0, misses: 1, stale: 0, miss_rate_pct: 16.7, p50_ms: 10, p95_ms: 50, saved_tokens: 9000 },
    { tool: 'callers', calls: 4, errors: 1, misses: 0, stale: 0, miss_rate_pct: 0, p50_ms: 30, p95_ms: 90, saved_tokens: 3345 },
  ],
  pillars: [{ pillar: 'Graph', calls: 4, saved_tokens: 3345, share_pct: 27.1 }],
}

test('the hero answers "is engram helping": saved tokens, dollars and adoption', () => {
  const vm = toViewModel(base, { ledger: [500, 600, 700].map(t => ({ t, k: 'discover' })), now: 1010 })
  assert.equal(vm.kind, 'ready')
  assert.deepEqual([vm.saved.value, vm.saved.unit], ['12.3k', 'tok'])
  assert.equal(vm.saved.caption, '~$0.04-0.12')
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

test('healthy metrics stay quiet and breaches surface with a count', () => {
  const ok = toViewModel(base)
  assert.deepEqual(ok.tiles.map(s => s.label), ['Hit rate', 'p95', 'Errors'])
  assert.equal(ok.status.label, 'OK')
  const sick = toViewModel({ ...base, reliability_pct: 90, stale_rate_pct: 20 })
  assert.deepEqual(sick.tiles.map(s => s.label), ['Hit rate', 'p95', 'Errors', 'Reliability', 'Stale'])
  assert.equal(sick.status.label, 'Check 2')
  assert.equal(sick.status.level, 'warn')
  assert.equal(CUE[sick.status.level], '!')
})

test('an ERR anomaly makes the status bad and leads the attention list', () => {
  const vm = toViewModel({ ...base, anomalies: [{ severity: 'ERR', signal: 's', action: 'a' }] })
  assert.equal(vm.status.level, 'bad')
  assert.equal(vm.attention[0].level, 'bad')
  assert.equal(vm.status.label, 'Check 1')
})

test('small previous bases show a raw count, not a percent', () => {
  const small = toViewModel({ ...base, previous: { ...base.previous!, saved_tokens: 3 } })
  assert.equal(small.saved.delta?.text, 'was 3')
  assert.equal(toViewModel({ ...base, previous: null }).saved.delta, null)
})

test('tools rank by saved tokens, shares sum to 100, errors flag the row', () => {
  const vm = toViewModel(base)
  assert.equal(vm.tools[0].name, 'search')
  assert.equal(Math.round(vm.tools.reduce((a, t) => a + t.sharePct, 0)), 100)
  assert.equal(vm.tools[1].level, 'bad')
})

test('outcomes carry a level each so the legend can colour them', () => {
  const vm = toViewModel(base)
  assert.deepEqual(vm.outcomes.map(o => [o.label, o.level]), [['Hit', 'ok'], ['Miss', 'warn'], ['Error', 'bad']])
})

test('activity has a time axis, a peak and a text summary for the terminal', () => {
  const a = toViewModel(base).activity
  assert.equal(a.peak, 6)
  assert.equal(a.bars[1].hCalls, 1)
  assert.match(a.from, /^\d\d:\d\d$/)
  assert.equal(a.summary, '10 calls, peak 6')
})

test('empty states are three distinct kinds', () => {
  const waiting = toViewModel({ ...base, calls: 0 })
  assert.equal(waiting.kind, 'waiting')
  assert.equal(waiting.status.label, '')
  const away = toViewModel({ ...base, calls: 0, elsewhere: { calls: 3, repos: [{ name: 'other', calls: 3 }] }, outdated_servers: 2 })
  assert.equal(away.kind, 'elsewhere')
  assert.equal(away.status.label, 'Check 2')
  assert.match(away.attention[0].signal, /3 calls in other repos: other/)
  assert.equal(diagnostics(base).length, 0)
})

test('footer joins scope, version and age', () => {
  const vm = toViewModel({ ...base, engram_version: '1.4.1' }, { now: 1005 })
  assert.match(vm.footer, /^claude-code \/ since \d\d:\d\d {2}\| {2}eg 1\.4\.1 {2}\| {2}5s ago$/)
  assert.match(scopeLabel(base), /^claude-code \/ since \d\d:\d\d$/)
  assert.doesNotMatch(scopeLabel(base), /engram \//)
  assert.equal(ageLabel(0, 600), '10m ago')
  assert.equal(ageLabel(undefined, 5), '')
})

test('window start, parse', () => {
  assert.equal(windowSince('session', 100, 1000), 100)
  assert.equal(windowSince('1h', 100, 10_000), 6400)
  assert.equal(parseSessionDoc('{"schema":"x"}'), null)
  assert.equal(parseSessionDoc('not json'), null)
})

test('an older document without the new fields still builds a view', () => {
  const old = { schema: 'engram.session/1', calls: 2, errors: 0, misses: 0, stale: 0,
    reliability_pct: 100, miss_rate_pct: 0, stale_rate_pct: 0, p50_ms: 5, p95_ms: 9,
    saved_tokens: 100, saved_dollars: { low: 0, high: 0 },
    tools: [{ tool: 'search', calls: 2, saved_tokens: 100 }], pillars: [] } as unknown as SessionDoc
  const vm = toViewModel(old)
  assert.equal(vm.kind, 'ready')
  assert.equal(vm.saved.caption, '')
  assert.equal(vm.tools[0].detail[1].value, '0 (0.0%)')
  assert.equal(vm.activity.bars.length, 0)
})

test('the saved series feeds the sparkline and tiny dollar ranges collapse', () => {
  assert.deepEqual(toViewModel(base).activity.saved, [1, 2])
})

test('tiny dollar ranges collapse', () => {
  assert.equal(toViewModel({ ...base, saved_dollars: { low: 0.001, high: 0.004 } }).saved.caption, '<$0.01')
})

test('pillars group tools into graph, reuse and memory', () => {
  const vm = toViewModel(base)
  assert.deepEqual(vm.pillars.map(p => [p.key, p.calls, p.level]), [['graph', 4, 'ok'], ['reuse', 6, 'ok'], ['memory', 0, 'idle']])
  assert.equal(vm.pillars[1]!.saved, '9.0k tok')
})

test('workflow is null without edits and reports the loop with them', () => {
  assert.equal(toViewModel(base).workflow, null)
  const ledger = ['eg:mem_query', 'eg:search', 'edit', 'eg:reuse'].map((k, i) => ({ t: 500 + i, k }))
  const flow = toViewModel(base, { ledger }).workflow
  assert.deepEqual(flow?.map(s => [s.label, s.value, s.level]), [
    ['Memory first', 'yes', 'ok'], ['Search before edit', '1/1', 'ok'], ['Reuse after edit', '1/1', 'ok'],
  ])
})

test('bento tiles carry captions and errors turn bad', () => {
  const vm = toViewModel(base)
  assert.deepEqual(vm.tiles.map(t => [t.label, t.value, t.caption]), [
    ['Hit rate', '80%', '8 of 10'], ['p95', '120', 'p50 20 ms'], ['Errors', '1', '100.0% reliable'],
  ])
  assert.equal(vm.tiles[2].level, 'bad')
})

test('pillars take their hue and a share of calls', () => {
  const vm = toViewModel(base)
  assert.deepEqual(vm.pillars.map(p => [p.key, p.hue]), [['graph', 'accent'], ['reuse', 'accent60'], ['memory', 'accent30']])
  assert.equal(vm.pillars[1].sharePct, 60)
  assert.equal(Math.round(vm.pillars[0].sharePct), 40)
})

test('tool rows list only non-zero counters as chips', () => {
  const vm = toViewModel(base)
  assert.deepEqual(vm.tools[0].chips.map(c => c.label), ['calls', 'miss'])
  assert.deepEqual(vm.tools[1].chips.map(c => c.label), ['calls', 'err'])
})

test('activity names the peak time and the call rate', () => {
  const vm = toViewModel({ ...base, timeline: [{ t: 400, calls: 2, errors: 0, saved_tokens: 0 }, { t: 700, calls: 8, errors: 0, saved_tokens: 0 }] })
  assert.equal(vm.activity.rate, '1.0/min')
  assert.match(vm.activity.peakAt, /^\d\d:\d\d$/)
  assert.equal(toViewModel({ ...base, timeline: [] }).activity.rate, '')
})

test('activity labels carry the date once the window spans more than a day', () => {
  const week = toViewModel({ ...base, generated_at: 700_000, timeline: [{ t: 100_000, calls: 3, errors: 0, saved_tokens: 0 }, { t: 400_000, calls: 8, errors: 0, saved_tokens: 0 }] }).activity
  for (const label of [week.from, week.to, week.peakAt]) assert.match(label, /^\d\d-\d\d \d\d:\d\d$/)
})

test('live feed and capsule follow the recent calls', () => {
  const recent = [{ t: 995, tool: 'search', outcome: 'ok' as const, latency_ms: 2, items: 3, saved_tokens: 900, stale: false }]
  const vm = toViewModel({ ...base, recent }, { now: 1000, ledger: [{ t: 990, k: 'discover' }] })
  assert.equal(vm.live.status.text, 'engram live  5s')
  assert.deepEqual(vm.live.rows.map(r => r.label), ['search', 'rg'])
  assert.deepEqual(vm.capsule.map(c => c.label), ['engram', 'saved', 'last', 'idx'])
  assert.equal(vm.capsule[2].value, '5s')
  const none = toViewModel(base, { now: 1000 })
  assert.deepEqual(none.capsule.map(c => c.label), ['engram', 'saved', 'idx'])
  const stale = toViewModel({ ...base, stale: 2, stale_rate_pct: 20 }, { now: 1000 })
  assert.equal(stale.capsule[2].value, 'stale 2')
})

test('the pill names live or idle beside the status, and updated names the age and calls', () => {
  const recent = [{ t: 995, tool: 'search', outcome: 'ok' as const, latency_ms: 2, items: 3, saved_tokens: 900, stale: false }]
  assert.equal(toViewModel({ ...base, errors: 0, recent }, { now: 1000 }).status.pill, 'Live \u00B7 OK')
  assert.equal(toViewModel({ ...base, errors: 0 }, { now: 1000 }).status.pill, 'Idle \u00B7 OK')
  assert.equal(toViewModel({ ...base, calls: 0 }, { now: 1000 }).status.pill, 'Idle')
  assert.equal(toViewModel(base, { now: 1005 }).updated, 'updated 5s ago \u00B7 10 calls')
  assert.equal(toViewModel({ ...base, generated_at: undefined }).updated, '10 calls')
})

test('four tabs, tools count comes from the ranked rows', () => {
  assert.deepEqual(TABS.map(t => t.id), ['overview', 'evidence', 'engine', 'tools'])
  assert.equal(toViewModel(base).tools.length, 2)
})

test('proof comes from measured ledger entries and is null without them', () => {
  assert.equal(toViewModel(base).proof, null)
  const ledger = [
    { t: 500, k: 'eg:search', n: 400, ms: 12 }, { t: 501, k: 'discover', n: 1200, ms: 40, sym: true },
  ]
  const proof = toViewModel(base, { ledger })!.proof!
  assert.equal(proof.sizes[0].avg, 100)
  assert.equal(proof.sizes[1].avg, 300)
})

test('elsewhere only surfaces when calls === 0, and stale index stays out of attention', () => {
  const active = toViewModel({
    ...base,
    calls: 5,
    elsewhere: { calls: 12, repos: [{ name: 'other', calls: 12 }] },
    index: { symbols: 100, stale_files: 7 },
  })
  assert.equal(active.attention.length, 0)
  assert.deepEqual(active.index, { symbols: 100, staleFiles: 7 })
  const empty = toViewModel({
    ...base,
    calls: 0,
    elsewhere: { calls: 12, repos: [{ name: 'other', calls: 12 }] },
  })
  assert.equal(empty.attention.length, 1)
  assert.match(empty.attention[0].signal, /12 calls in other repos/)
})

test('Check N deduplicates stale anomaly and stale_rate_pct breach', () => {
  const vm = toViewModel({
    ...base,
    calls: 5,
    stale: 1,
    stale_rate_pct: 20,
    anomalies: [{ severity: 'ERR', signal: 'engram stale 20.0%', action: 'eg build' }],
  })
  assert.equal(vm.status.count, 1)
  assert.equal(vm.status.label, 'Check 1')
})

test('suppressStaleAttention clears stale anomaly and stale breach when auto-build is active', () => {
  const vm = toViewModel(
    {
      ...base,
      calls: 3,
      stale: 1,
      stale_rate_pct: 33.3,
      anomalies: [{ severity: 'ERR', signal: 'engram stale 33.3%', action: 'eg build (engram)' }],
    },
    { suppressStaleAttention: true },
  )
  assert.equal(vm.attention.length, 0)
  assert.equal(vm.status.count, 0)
  assert.equal(vm.status.label, 'OK')
  assert.equal(vm.tiles.some(t => t.label === 'Stale'), false)
})
