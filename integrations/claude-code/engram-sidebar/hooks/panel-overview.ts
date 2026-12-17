// GENERATED from integrations/shared/panel-overview.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Overview tab as Svg blocks on the design's grid: bento, attention, pillars,
// loop, live feed. Every block is a pure function of the view model.

import { TARGET_PCT, formatTokens } from './session-view.ts'
import type { Tile, ViewModel } from './session-view.ts'
import { CW, GAP, X, card, clip, eyebrow, measure, rect, segments, text, toneOf, track, wrap } from './panel-kit.ts'
import type { Block, Tone } from './panel-kit.ts'

const PAD = 14
const valueTone = (t: Tile): Tone => (t.level === 'warn' ? 'warn' : t.level === 'bad' ? 'bad' : 'text')

/** Small bento card: eyebrow, 19px mono value with a unit, one quiet caption. */
function small(x: number, y: number, w: number, t: Tile): string {
  const unit = t.unit === '' ? '' : text(x + 12 + measure(t.value, 19, 'mono', -0.6) + 1, y + 10 + 13 + 3 + 17, t.unit, { size: 11.5, fill: 'sub' })
  return card(y, 76, { x, w }) +
    eyebrow(x + 12, y + 20, t.label) +
    text(x + 12, y + 41, t.value, { size: 19, weight: 300, font: 'mono', ls: -0.6, fill: valueTone(t) }) + unit +
    text(x + 12, y + 61, clip(t.caption, w - 24, 11), { size: 11, fill: 'sub' })
}

function sparkline(x: number, y: number, w: number, h: number, values: number[]): string {
  const peak = Math.max(...values)
  if (values.length < 2 || peak <= 0) return ''
  const pts = values.map((v, i) => [x + (i / (values.length - 1)) * w, y + h - 4 - (v / peak) * (h - 8)] as const)
  const [lx, ly] = pts[pts.length - 1]!
  return `<polyline points="${pts.map(([a, b]) => `${a.toFixed(1)},${b.toFixed(1)}`).join(' ')}" fill="none" class="s-accent" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round"/><circle cx="${lx.toFixed(1)}" cy="${ly.toFixed(1)}" r="2.8" class="f-accent"/>`
}

function deltaLine(vm: ViewModel): { text: string; tone: Tone } | null {
  const d = vm.saved.delta
  if (d === null) return null
  const arrow = d.text.startsWith('+') ? '↑ ' : d.text.startsWith('-') ? '↓ ' : ''
  return { text: `${arrow}${d.text.replace(/^[+-]/, '')} ${vm.baseline}`, tone: d.level === 'ok' ? 'accent' : d.level === 'warn' ? 'warn' : 'sub' }
}

/** Saved card at x with width w: value, unit, estimate, delta and the sparkline. */
function savedCard(vm: ViewModel, x: number, y: number, w: number): string {
  const { saved } = vm
  const value = text(x + PAD, y + 65, saved.value, { size: 40, weight: 300, font: 'mono', ls: -2.4 })
  const unit = saved.unit === '' ? '' : text(x + PAD + measure(saved.value, 40, 'mono', -2.4) + 5, y + 65, saved.unit, { size: 11.5, fill: 'sub' })
  const approx = saved.caption === '' ? 'estimated' : `${saved.caption.replace(/^~/, '≈ ')} estimated`
  const d = deltaLine(vm)
  return card(y, 192, { x, w }) +
    eyebrow(x + PAD, y + 24, saved.label) + value + unit +
    text(x + PAD, y + 90, clip(approx, w - 2 * PAD, 11.5), { size: 11.5, fill: 'sub' }) +
    (d === null ? '' : text(x + PAD, y + 109, clip(d.text, w - 2 * PAD, 12), { size: 12, weight: 600, fill: d.tone })) +
    sparkline(x + PAD, y + 118, w - 2 * PAD, 60, vm.activity.saved)
}

/** Adoption card at x with width w: value, target tick, bar and caption. */
function adoptionCard(vm: ViewModel, x: number, y: number, w: number): string {
  const { adoption } = vm
  return card(y, 108, { x, w }) +
    eyebrow(x + PAD, y + 24, adoption.label) + eyebrow(x + w - PAD, y + 24, `target ${TARGET_PCT}`, { anchor: 'end' }) +
    text(x + PAD, y + 57, adoption.value, { size: 28, weight: 300, font: 'mono', ls: -1.2 }) +
    track(x + PAD, y + 70, w - 2 * PAD, adoption.pct, 'accent', TARGET_PCT) +
    text(x + PAD, y + 90, clip(adoption.caption, w - 2 * PAD, 11.5), { size: 11.5, fill: 'sub' })
}

/**
 * Saved (tall) beside Adoption and two small tiles; breaches, when any, in a row below.
 * Compact (a narrow pane) stacks them in one column: Saved, Adoption, then the two tiles side by side.
 */
export function bento(vm: ViewModel, compact = false): Block[] {
  const col = (CW - GAP) / 2
  const rx = X + col + GAP
  const { tiles } = vm
  const extra = tiles.slice(2).filter(t => t.level !== 'idle')
  const tile = (i: number, x: number, y: number, w: number) => (tiles[i] === undefined ? '' : small(x, y, w, tiles[i]!))
  const lead: Block[] = compact
    ? [
      { h: 192, draw: y => savedCard(vm, X, y, CW) },
      { h: 108, draw: y => adoptionCard(vm, X, y, CW) },
      { h: 76, draw: y => tile(0, X, y, col) + tile(1, rx, y, col) },
    ]
    : [{ h: 192, draw: y => savedCard(vm, X, y, col) + adoptionCard(vm, rx, y, col) + tile(0, rx, y + 116, (col - GAP) / 2) + tile(1, rx + (col - GAP) / 2 + GAP, y + 116, (col - GAP) / 2) }]
  if (extra.length === 0) return lead
  const w = (CW - GAP * (extra.length - 1)) / extra.length
  return [...lead, { h: 76, draw: y => extra.map((t, i) => small(X + i * (w + GAP), y, w, t)).join('') }]
}

/** Warn tint, warn eyebrow and count; each signal in the normal colour with its action below. */
export function attention(vm: ViewModel): Block | null {
  if (vm.attention.length === 0) return null
  const bad = vm.attention.some(a => a.level === 'bad')
  const tone: Tone = bad ? 'bad' : 'warn'
  const inner = CW - 2 * PAD
  const rows = vm.attention.map(a => ({ title: wrap(a.signal, inner, 12.5, 2), action: wrap(a.action, inner, 11.5, 2, 'sans') }))
  const rowH = (r: (typeof rows)[number]) => r.title.length * 15 + 2 + r.action.length * 14
  const h = PAD + 13 + 10 + rows.reduce((s, r) => s + rowH(r), 0) + (rows.length - 1) * 21 + PAD
  return {
    h,
    draw: y => {
      let cy = y + PAD + 13 + 10
      const body = rows.map((r, i) => {
        const top = cy
        const out = (i > 0 ? rect(X + PAD, top - 11, inner, 1, 'warns') : '') +
          r.title.map((l, k) => text(X + PAD, top + 11 + k * 15, l, { weight: 500 })).join('') +
          r.action.map((l, k) => text(X + PAD, top + r.title.length * 15 + 12 + k * 14, l, { size: 11.5, fill: 'sub' })).join('')
        cy += rowH(r) + 21
        return out
      }).join('')
      return card(y, h, { fill: 'warns', ring: 'warns' }) + eyebrow(X + PAD, y + PAD + 10, 'attention', { fill: tone }) +
        text(X + CW - PAD, y + PAD + 10, String(vm.attention.length), { size: 11.5, font: 'mono', fill: tone, anchor: 'end' }) + body
    },
  }
}

const SWATCH: Record<string, Tone> = { accent: 'accent', accent60: 'a2', accent30: 'a3', warn: 'warn', bad: 'bad', neutral: 'sub' }
export const swatch = (hue: string): Tone => SWATCH[hue] ?? 'sub'

/** Share bar of rounded segments over legend rows: swatch, name, `28 calls  18.1k`. */
export function pillars(vm: ViewModel): Block | null {
  const ps = vm.pillars
  const calls = ps.reduce((s, p) => s + p.calls, 0)
  if (calls === 0) return null
  const saved = ps.reduce((s, p) => s + p.savedTokens, 0)
  const h = PAD + 13 + 10 + 6 + 10 + ps.length * 15 + (ps.length - 1) * 7 + PAD
  return {
    h,
    draw: y => {
      const rows = ps.map((p, i) => {
        const ry = y + PAD + 13 + 10 + 6 + 10 + i * 22
        const right = p.calls === 0 ? '-' : p.saved.replace(/ tok$/, '')
        return rect(X + PAD, ry + 3.5, 8, 8, swatch(p.hue), 2) + text(X + PAD + 16, ry + 11.5, p.label) +
          `<text x="${X + CW - PAD}" y="${ry + 11.5}" text-anchor="end" font-family="'Geist Mono', ui-monospace, 'SF Mono', Menlo, monospace" font-size="12" class="f-text"><tspan class="f-sub">${p.calls} calls</tspan>${'  '}${right.replace(/&/g, '&amp;')}</text>`
      }).join('')
      return card(y, h) + eyebrow(X + PAD, y + PAD + 10, 'pillars') +
        eyebrow(X + CW - PAD, y + PAD + 10, `${calls} calls · ${formatTokens(saved)} saved`, { anchor: 'end' }) +
        segments(X + PAD, y + PAD + 13 + 10, CW - 2 * PAD, ps.map(p => ({ pct: p.sharePct, fill: swatch(p.hue) }))) + rows
    },
  }
}

/** The loop around edits: label, `9 of 11`, percent, and a 4px track with the 75% tick. */
export function loop(vm: ViewModel): Block | null {
  if (vm.workflow === null) return null
  const steps = vm.workflow
  const rowH = (hasBar: boolean) => (hasBar ? 25 : 15)
  const h = PAD + 13 + 10 + steps.reduce((s, st) => s + rowH(st.pct !== null || st.label !== 'Memory first'), 0) + (steps.length - 1) * 10 + PAD
  return {
    h,
    draw: y => {
      let cy = y + PAD + 13 + 10
      const body = steps.map(st => {
        const memory = st.label === 'Memory first'
        const top = cy
        cy += rowH(!memory) + 10
        const fillTone = toneOf(st.level)
        const valueTone: Tone = st.level === 'warn' ? 'warn' : st.level === 'bad' ? 'bad' : 'text'
        const label = text(X + PAD, top + 11.5, st.label, { weight: 500 })
        const sub = memory ? 'mem_query at start' : st.value.replace('/', ' of ')
        const subX = X + PAD + measure(st.label, 12.5) + 4 + 6
        const right = memory ? st.value : st.pct === null ? '-' : `${Math.round(st.pct)}%`
        return label + text(subX, top + 11.5, sub, { size: 11.5, fill: 'sub' }) +
          text(X + CW - PAD, top + 11.5, right, { size: 12, font: 'mono', fill: valueTone, anchor: 'end' }) +
          (memory ? '' : track(X + PAD, top + 21, CW - 2 * PAD, st.pct ?? 0, fillTone, TARGET_PCT))
      }).join('')
      return card(y, h) + eyebrow(X + PAD, y + PAD + 10, 'loop') + eyebrow(X + CW - PAD, y + PAD + 10, `target ${TARGET_PCT}%`, { anchor: 'end' }) + body
    },
  }
}

/** Newest calls: a dot for engram calls, the name, the detail clipped to the room left, and the age. */
export function live(vm: ViewModel): Block {
  const rows = vm.live.rows
  const h = PAD + 13 + 8 + Math.max(1, rows.length) * 22 + Math.max(0, rows.length - 1) * 8 + PAD
  return {
    h,
    draw: y => {
      const top = y + PAD + 13 + 8
      const body = rows.length === 0
        ? text(X + PAD, top + 15, '> waiting for calls_', { size: 12, font: 'mono', fill: 'sub' })
        : rows.map((r, i) => {
          const ry = top + i * 30
          const base = ry + 15
          const tone: Tone = r.level === 'bad' ? 'bad' : r.level === 'warn' ? 'warn' : r.engram ? 'text' : 'sub'
          const nameX = X + PAD + 13
          const detailX = nameX + measure(r.label, 12, 'mono') + 8
          const room = X + CW - PAD - measure(r.age, 11.5) - 8 - detailX
          return (r.engram ? `<circle cx="${X + PAD + 2.5}" cy="${ry + 11}" r="2.5" class="f-accent"/>` : '') +
            text(nameX, base, r.label, { size: 12, font: 'mono', weight: r.engram ? 500 : 400, fill: tone }) +
            text(detailX, base, clip(r.detail, room, 11.5, 'mono'), { size: 11.5, font: 'mono', fill: 'sub' }) +
            text(X + CW - PAD, base, r.age, { size: 11.5, fill: 'sub', anchor: 'end' })
        }).join('')
      return card(y, h) + eyebrow(X + PAD, y + PAD + 10, 'live') + eyebrow(X + CW - PAD, y + PAD + 10, vm.live.status.text, { anchor: 'end' }) + body
    },
  }
}

/** One line of mono under the cards; an error text, when any, on a second line in the error colour. */
export function footer(line: string, error: string): Block {
  const lines = error === '' ? 1 : 2
  return {
    h: lines * 16,
    draw: y => eyebrow(X + 4, y + 11, clip(line, CW - 8, 11, 'mono')) + (error === '' ? '' : eyebrow(X + 4, y + 27, clip(error, CW - 8, 11, 'mono'), { fill: 'bad' })),
  }
}

export const overviewBlocks = (vm: ViewModel, error: string, compact = false): (Block | null)[] => [
  ...bento(vm, compact), attention(vm), pillars(vm), loop(vm), live(vm), footer(vm.footer, error),
]

/** Overview as two columns for a wide pane: the headline numbers on the left, the detail cards on the right. */
export const overviewColumns = (vm: ViewModel, error: string): [(Block | null)[], (Block | null)[]] => [
  [...bento(vm), attention(vm)],
  [pillars(vm), loop(vm), live(vm), footer(vm.footer, error)],
]
