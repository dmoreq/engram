// GENERATED from integrations/shared/panel-evidence.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Evidence tab as Svg blocks: two headline tiles, result size per path, the
// gap sentence, proof rows, outcomes. Measured values only.

import type { ViewModel } from './session-view.ts'
import { CW, GAP, X, card, clip, eyebrow, measure, rect, segments, text, toneOf, track, wrap } from './panel-kit.ts'
import type { Block, Tone } from './panel-kit.ts'

const PAD = 14
const HUE: Record<string, Tone> = { accent: 'accent', neutral: 'sub', warn: 'warn' }

/** Two 32px headline tiles; the first value is in the accent. */
function tiles(vm: ViewModel): Block | null {
  if (vm.proof === null) return null
  const col = (CW - GAP) / 2
  const list = vm.proof.tiles
  return {
    h: 98,
    draw: y => list.map((t, i) => {
      const x = X + i * (col + GAP)
      const unit = t.unit === '' ? '' : text(x + PAD + measure(t.value, 32, 'mono', -1.6) + 3, y + 70, t.unit, { size: 11.5, fill: 'sub' })
      return card(y, 98, { x, w: col }) + eyebrow(x + PAD, y + 24, t.label) +
        text(x + PAD, y + 70, t.value, { size: 32, weight: 300, font: 'mono', ls: -1.6, fill: i === 0 ? 'accent' : 'text' }) + unit +
        text(x + PAD, y + 88, clip(t.caption, col - 2 * PAD, 11.5), { size: 11.5, fill: 'sub' })
    }).join(''),
  }
}

/** Tokens per call by where the answer came from; the longest bar is 100%. */
function sizes(vm: ViewModel): Block | null {
  const proof = vm.proof
  if (proof === null) return null
  const rows = proof.sizes.filter(s => s.calls > 0)
  const max = Math.max(1, ...proof.sizes.map(s => s.avg))
  const gap = proof.gap === '' ? [] : wrap(proof.gap, CW - 2 * PAD - 20, 12, 2)
  const gapH = gap.length === 0 ? 0 : 10 + 16 + gap.length * 15
  const rowsH = rows.length === 0 ? 0 : 10 + rows.length * 28 + (rows.length - 1) * 10
  const h = PAD + 13 + 10 + 14 + rowsH + gapH + PAD
  return {
    h,
    draw: y => {
      const top = y + PAD + 13 + 10 + 14
      const body = rows.map((s, i) => {
        const ry = top + i * 38 + 10
        const tone = HUE[s.hue] ?? 'sub'
        const per = s.avg >= 1000 ? `${(s.avg / 1000).toFixed(1)}k` : String(s.avg)
        const label = s.label
        return text(X + PAD, ry + 11, label, { weight: 500 }) +
          text(X + PAD + measure(label, 12.5) + 6, ry + 11, `${s.calls} calls`, { size: 11.5, fill: 'sub' }) +
          text(X + CW - PAD, ry + 11, per, { size: 12, font: 'mono', anchor: 'end' }) +
          track(X + PAD, ry + 19, CW - 2 * PAD, (100 * s.avg) / max, tone)
      }).join('')
      const gy = top + rowsH + 10
      const note = gap.length === 0 ? '' : rect(X + PAD, gy, CW - 2 * PAD, gap.length * 15 + 16, 'accents', 8) +
        gap.map((l, k) => text(X + PAD + 10, gy + 8 + 11 + k * 15, l, { size: 12, fill: 'accent' })).join('')
      return card(y, h) + eyebrow(X + PAD, y + PAD + 10, 'evidence · measured') + eyebrow(X + CW - PAD, y + PAD + 10, 'host-measured', { anchor: 'end' }) +
        text(X + PAD, y + PAD + 13 + 10 + 11, 'Tokens per call, by where the answer came from', { size: 11.5, fill: 'sub' }) + body + note
    },
  }
}

/** Proof rows: label and caption on the left, a 14px mono value on the right, 1px rules between. */
function proofRows(vm: ViewModel): Block | null {
  const rows = vm.proof?.rows ?? []
  if (rows.length === 0) return null
  const h = 6 + rows.length * 51 + 6
  return {
    h,
    draw: y => card(y, h) + rows.map((r, i) => {
      const ry = y + 6 + i * 51
      const tone = toneOf(r.level, 'text')
      const room = CW - 2 * PAD - measure(r.value, 14, 'mono') - 12
      return (i > 0 ? rect(X + PAD, ry, CW - 2 * PAD, 1, 'line') : '') +
        text(X + PAD, ry + 22, clip(r.label, room, 12.5), { weight: 500 }) +
        text(X + PAD, ry + 38, clip(r.caption, room, 11.5), { size: 11.5, fill: 'sub' }) +
        text(X + CW - PAD, ry + 30, r.value, { size: 14, font: 'mono', fill: tone, anchor: 'end' })
    }).join(''),
  }
}

/** Outcomes: one stacked bar and a two-column legend. */
function outcomes(vm: ViewModel): Block | null {
  const os = vm.outcomes
  if (os.length === 0) return null
  const lines = Math.ceil(os.length / 2)
  const h = PAD + 13 + 10 + 6 + 10 + lines * 15 + (lines - 1) * 7 + PAD
  return {
    h,
    draw: y => {
      const colW = (CW - 2 * PAD - 16) / 2
      const rows = os.map((o, i) => {
        const x = X + PAD + (i % 2) * (colW + 16)
        const ry = y + PAD + 13 + 10 + 6 + 10 + Math.floor(i / 2) * 22
        return rect(x, ry + 3.5, 8, 8, toneOf(o.level, 'a2'), 2) + text(x + 15, ry + 11.5, o.label) +
          text(x + colW, ry + 11.5, String(o.count), { size: 12, font: 'mono', anchor: 'end' })
      }).join('')
      const total = os.reduce((s, o) => s + o.count, 0)
      return card(y, h) + eyebrow(X + PAD, y + PAD + 10, 'outcomes') + eyebrow(X + CW - PAD, y + PAD + 10, `${total} calls`, { anchor: 'end' }) +
        segments(X + PAD, y + PAD + 13 + 10, CW - 2 * PAD, os.map(o => ({ pct: o.pct, fill: toneOf(o.level, 'a2') }))) + rows
    },
  }
}

function waiting(): Block {
  return { h: 70, draw: y => card(y, 70) + eyebrow(X + PAD, y + 24, 'evidence') + text(X + PAD, y + 50, '> waiting for measured calls_', { size: 12, font: 'mono', fill: 'sub' }) }
}

function note(): Block {
  return { h: 32, draw: y => eyebrow(X + 4, y + 11, 'ledger keeps kind, time, size and duration only.') + eyebrow(X + 4, y + 27, 'never command or result text.') }
}

export const evidenceBlocks = (vm: ViewModel): (Block | null)[] => [
  tiles(vm), sizes(vm), proofRows(vm), vm.proof === null ? waiting() : null, outcomes(vm), note(),
]
