// GENERATED from integrations/shared/panel-tools.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Tools tab as Svg: the activity chart, then the ranked list cut into a head,
// one Svg per tool (a Button each in the host) and a foot, so the card reads
// as one while every row stays pressable.

import type { ToolRow, ViewModel } from './session-view.ts'
import { CW, W, X, card, clip, column, doc, eyebrow, measure, rect, text, toneOf, track } from './panel-kit.ts'
import type { Block, Tone } from './panel-kit.ts'

const PAD = 14
const ROW_X = X + 8 // rows sit 8px inside the card

/** 24 flat-topped bars, the busiest in the accent, the rest at 30%; errors stack on top in the error colour. */
export function activity(vm: ViewModel): string {
  const a = vm.activity
  const calls = a.bars.reduce((s, b) => s + b.calls, 0)
  const h = PAD + 13 + 10 + 72 + 10 + 13 + PAD
  const block: Block = {
    h,
    draw: y => {
      const n = Math.max(1, a.bars.length)
      const bw = (CW - 2 * PAD - 3 * (n - 1)) / n
      const base = y + PAD + 13 + 10 + 72
      const peak = a.bars.findIndex(b => b.calls === a.peak && a.peak > 0)
      const bars = a.bars.map((b, i) => {
        const hc = Math.max(2, b.hCalls * 72)
        const he = b.errors > 0 ? Math.max(2, b.hErrors * 72) : 0
        const x = X + PAD + i * (bw + 3)
        const isOpen = i === n - 1
        const bar = isOpen
          ? `<rect x="${x}" y="${base - hc}" width="${bw}" height="${hc}" rx="2" fill="none" class="s-accent" stroke-dasharray="2 2"/>`
          : rect(x, base - hc, bw, hc, i === peak ? 'accent' : 'a3', 2)
        return bar + (he > 0 ? rect(x, base - he, bw, he, 'bad', 2) : '')
      }).join('')
      const ly = base + 10 + 10
      return card(y, h) + eyebrow(X + PAD, y + PAD + 10, 'activity') +
        eyebrow(X + CW - PAD, y + PAD + 10, [a.rate.replace('/min', ' calls/min'), `${calls} calls`].filter(Boolean).join(' · '), { anchor: 'end' }) +
        bars + eyebrow(X + PAD, ly, a.from) +
        eyebrow(X + CW / 2, ly, a.peakAt === '' ? `peak ${a.peak}` : `peak ${a.peak} at ${a.peakAt}`, { anchor: 'middle', fill: 'accent' }) +
        eyebrow(X + CW - PAD, ly, a.to, { anchor: 'end' })
    },
  }
  return column([block], `Calls over time, ${a.summary}`, 8)
}

/** Top of the list card with its eyebrow row. */
export function toolsHead(): string {
  const h = PAD + 13 + 6
  return doc(W, h, card(0, h, { rb: 0 }) + eyebrow(X + PAD, PAD + 10, 'tools') + eyebrow(X + CW - PAD, PAD + 10, 'by saved tokens', { anchor: 'end' }), 'Tools by saved tokens')
}

const SELECTED_DETAIL = 4 + 4 * 14 + 3 * 6 + 16
const rowHeight = (selected: boolean) => 71 + (selected ? SELECTED_DETAIL + 6 : 0)

/** One tool: rank, name, saved, share, a 4px share bar, counters; the selected row opens its detail. */
export function toolRow(t: ToolRow, rank: number, selected: boolean): string {
  const h = rowHeight(selected)
  const tone: Tone = toneOf(t.level)
  const right = X + CW - 16
  const chips = t.chips.map(c => ({ ...c, label: `${c.label} ${c.value}` }))
  let cx = ROW_X + 8
  const chipSvg = chips.map(c => {
    const out = text(cx, 50, c.label, { size: 11, font: 'mono', fill: c.level === 'warn' ? 'warn' : c.level === 'bad' ? 'bad' : 'sub' })
    cx += measure(c.label, 11, 'mono') + 12
    return out
  }).join('')
  const detail = !selected ? '' : rect(ROW_X + 8, 63, CW - 32, SELECTED_DETAIL - 4, 'bg', 8) +
    t.detail.map((d, i) => text(ROW_X + 18, 63 + 8 + 11 + i * 20, d.label, { size: 11.5, fill: 'sub' }) + text(right - 10, 63 + 8 + 11 + i * 20, d.value, { size: 11.5, font: 'mono', anchor: 'end' })).join('')
  const body = (selected ? rect(ROW_X, 0, CW - 16, h, 'raised', 8) : '') +
    eyebrow(ROW_X + 8, 21, String(rank)) +
    text(ROW_X + 28, 21, clip(t.name, 130, 12.5, 'mono'), { size: 12.5, font: 'mono', weight: 500 }) +
    text(right - 36, 21, t.saved.replace(/^~/, ''), { size: 12, font: 'mono', fill: tone === 'sub' ? 'accent' : tone, anchor: 'end' }) +
    text(right, 21, `${Math.round(t.sharePct)}%`, { size: 11, font: 'mono', fill: 'sub', anchor: 'end' }) +
    track(ROW_X + 8, 30, CW - 32, t.sharePct, 'accent') + chipSvg + detail
  const rings = rect(X, 0, 1, h, 'line') + rect(X + CW - 1, 0, 1, h, 'line')
  return doc(W, h, rect(X, 0, CW, h, 'card') + rings + body, `${t.name}, saved ${t.saved}`)
}

/** Bottom of the list card and the hint line under it. */
export function toolsFoot(): string {
  return doc(W, 12 + 8 + 16 + 12, card(0, 12, { rt: 0 }) + eyebrow(X + 4, 12 + 8 + 11, 'click a tool for latency and miss detail.'), 'Tools hint')
}
