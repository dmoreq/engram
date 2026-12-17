import { test } from 'node:test'
import assert from 'node:assert/strict'
import { THEME, W, clip, shares, column, doc, measure, rect, text, track, wrap } from './panel-kit.ts'
import { toViewModel } from './session-view.ts'
import type { SessionDoc } from './session-view.ts'
import { overviewBlocks } from './panel-overview.ts'
import { evidenceBlocks } from './panel-evidence.ts'
import { activity, toolRow, toolsFoot, toolsHead } from './panel-tools.ts'
import { bandSvg } from './panel-band.ts'
import { errorSvg, headerSvg, retrySvg, tabSvg, waitingSvg, windowParts } from './panel-chrome.ts'

const lum = (hex: string) => {
  const c = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(v => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  return 0.2126 * c[0]! + 0.7152 * c[1]! + 0.0722 * c[2]!
}
const contrast = (a: string, b: string) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05)
const col = (name: string, theme: 1 | 2) => THEME.find(t => t[0] === name)![theme]!

test('text and accent colours keep 4.5:1 on the card and the ground in both themes', () => {
  for (const theme of [1, 2] as const) {
    for (const name of ['text', 'sub', 'accent', 'warn', 'bad']) {
      for (const ground of ['card', 'bg']) {
        const c = contrast(col(name, theme).slice(0, 7), col(ground, theme))
        assert.ok(c >= 4.5, `${name} on ${ground} (${theme === 1 ? 'light' : 'dark'}): ${c.toFixed(2)}`)
      }
    }
  }
})

test('the theme is a media query over literal classes, with no variables or animation', () => {
  const svg = doc(W, 10, rect(0, 0, 4, 4, 'card'))
  assert.match(svg, /@media \(prefers-color-scheme:dark\)/)
  assert.match(svg, /\.f-card\{fill:#FFFFFF\}/)
  assert.doesNotMatch(svg, /var\(--|<animate|<set |<title|onclick|href=/)
})

test('text is escaped and sized by estimate', () => {
  assert.match(text(0, 0, '<b>&"x"'), /&lt;b&gt;&amp;&quot;x&quot;/)
  assert.equal(measure('abcd', 10, 'mono'), 24)
  assert.equal(clip('abcdefghij', 30, 10, 'mono'), 'abcd…')
  assert.deepEqual(wrap('one two three four', 50, 10, 2, 'mono'), ['one two', 'three f…'])
})

test('a track draws a clipped bar with its target tick', () => {
  const svg = track(0, 0, 100, 50, 'accent', 75)
  assert.match(svg, /clip-path/)
  assert.match(svg, /fill-opacity="0.6"/)
})

const DOC: SessionDoc = {
  schema: 'engram.session/1', calls: 10, errors: 1, misses: 1, stale: 0, reliability_pct: 90, miss_rate_pct: 10, stale_rate_pct: 0,
  p50_ms: 20, p95_ms: 120, saved_tokens: 12345, saved_dollars: { low: 0.04, high: 0.12 }, generated_at: 1000,
  previous: { calls: 5, saved_tokens: 6000, reliability_pct: 100, p95_ms: 100 },
  scope: { agent: 'claude-code', since: 0 },
  timeline: [{ t: 0, calls: 2, errors: 0, saved_tokens: 1 }, { t: 60, calls: 6, errors: 1, saved_tokens: 3 }],
  funnel: { ok: 8, empty_miss: 1, ambiguous: 0, errors: 1, stale: 0, truncated: 0 },
  anomalies: [{ severity: 'WARN', signal: 'Impact checked before only 6 of 11 edits & more', action: 'Run engram impact on a symbol before changing it.' }],
  tools: [{ tool: 'search', calls: 6, errors: 0, misses: 1, stale: 0, miss_rate_pct: 16, p50_ms: 20, p95_ms: 90, saved_tokens: 9000 }],
  pillars: [],
  recent: [{ t: 998, tool: 'search', outcome: 'ok', latency_ms: 1.5, items: 3, saved_tokens: 900, stale: false }],
}
const vm = toViewModel(DOC, { now: 1000, ledger: [{ t: 5, k: 'discover' }] })

test('every panel is a well-formed static Svg inside the host size limit', () => {
  const all = [
    column(overviewBlocks(vm, 'boom'), 'overview'), column(evidenceBlocks(vm), 'evidence'),
    activity(vm), toolsHead(), toolRow(vm.tools[0]!, 1, true), toolRow(vm.tools[0]!, 1, false), toolsFoot(),
    headerSvg(vm.status), headerSvg(null), tabSvg(2, 'Tools', true, 1), bandSvg(vm.capsule).left, bandSvg(vm.capsule).right,
    waitingSvg(true), waitingSvg(false), errorSvg('eg missing', true), errorSvg('', false), retrySvg(), windowParts(vm.updated, '1h').leftSvg,
  ]
  for (const svg of all) {
    assert.ok(svg.length < 131072)
    // Scales with its slot: a viewBox on the design grid, no fixed pixel size.
    assert.match(svg, /^<svg [^>]*viewBox="0 0 \d+/)
    assert.doesNotMatch(svg.slice(0, svg.indexOf('>')), /\s(width|height)="/)
    assert.match(svg, /<\/svg>$/)
    assert.doesNotMatch(svg, /<animate|<set |<title|onclick|href=|<image|@font-face|<script/)
    assert.equal((svg.match(/<svg/g) ?? []).length, (svg.match(/<\/svg>/g) ?? []).length, 'balanced')
  }
})

test('the overview carries the design sections in order and escapes text', () => {
  const svg = column(overviewBlocks(vm, ''), 'overview')
  const order = ['saved', 'adoption', 'attention', 'live'].map(w => svg.indexOf(`>${w}<`))
  assert.ok(order.every(i => i > 0), `missing section: ${order}`)
  assert.deepEqual(order, [...order].sort((a, b) => a - b))
  assert.match(svg, /more/)
  assert.match(svg, /&amp; more/)
  assert.ok(!svg.includes('engram ('))
})

test('the header never names a project or branch and shows the status pill', () => {
  const svg = headerSvg(vm.status)
  assert.match(svg, /aria-label="engram, refresh"/)
  assert.match(svg, />ngram</)
  assert.match(svg, /Live|Idle/)
  assert.doesNotMatch(svg, /\(main\)|engram \(/)
})

test('shares gives whole percentages that always sum to 100', () => {
  for (const boxes of [[104, 98, 92, 106], [344, 56], [210, 44, 40, 40, 40, 26]]) {
    const out = shares(boxes)
    assert.equal(out.reduce((a, b) => a + b, 0), 100)
    assert.ok(out.every(v => Number.isInteger(v) && v > 0))
  }
})
