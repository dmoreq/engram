// GENERATED from integrations/shared/panel-band.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Capsule band above the prompt as Svg: a 44px raised bar with the mark and a
// few slots, then a separate Hide piece so the host can wrap it in a Button.

import type { Slot } from './session-view.ts'
import { doc, measure, rect, text, toneOf } from './panel-kit.ts'
import type { Tone } from './panel-kit.ts'
import { mark } from './panel-chrome.ts'

const H = 44
const HIDE_W = 56
const BAND_W = 400
/** Design widths of the band's two pieces (bar, Hide), for proportional sizing. */
export const BAND_BOXES = [BAND_W - HIDE_W, HIDE_W]

const slotTone = (s: Slot): Tone => (s.level === 'warn' ? 'warn' : s.level === 'bad' ? 'bad' : s.label === 'engram' ? 'accent' : 'text')

/** Left part of the band: mark, then slots separated by 1px rules. The first (adoption) shows its value alone. */
export function bandSvg(slots: Slot[]): { left: string; right: string } {
  const leftW = BAND_W - HIDE_W
  let x = 12
  let body = rect(0, 0, leftW + 10, H, 'raised', 10) + mark(x, 13, 16, 18)
  x += 16 + 8
  slots.forEach((s, i) => {
    if (i > 0) {
      body += rect(x, 15, 1, 14, 'line')
      x += 1 + 8
    }
    const tone = slotTone(s)
    const value = s.value
    if (i === 0 && s.label === 'engram') {
      body += text(x, 27, value, { size: 12.5, font: 'mono', fill: tone })
      x += measure(value, 12.5, 'mono') + 8
    } else if (s.label === 'idx') {
      body += text(x, 27, `idx ${value}`, { size: 12.5, font: 'mono', fill: s.level === 'warn' ? 'warn' : 'sub' })
      x += measure(`idx ${value}`, 12.5, 'mono') + 8
    } else {
      body += text(x, 27, s.label, { size: 12.5, fill: 'sub' }) + text(x + measure(s.label, 12.5) + 4, 27, value, { size: 12.5, font: 'mono', fill: tone })
      x += measure(s.label, 12.5) + 4 + measure(value, 12.5, 'mono') + 8
    }
  })
  const alt = slots.map(s => `${s.label} ${s.value}`).join(', ')
  return {
    left: doc(leftW, H, body, `engram ${alt}`),
    right: doc(HIDE_W, H, rect(-10, 0, HIDE_W + 10, H, 'raised', 10) + text(HIDE_W / 2 - 2, 27, 'Hide', { size: 12, weight: 500, fill: toneOf('idle'), anchor: 'middle' }), 'Hide'),
  }
}
