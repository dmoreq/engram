// GENERATED from integrations/shared/panel-chrome.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Chrome as Svg: header, tabs, window switch and the two non-data states.
// Each piece is its own Svg so the host can wrap the pressable ones in a
// Button; all are 400px wide on the design grid.

import { TABS, WINDOWS } from './session-view.ts'
import type { TabId, ViewModel, WindowId } from './session-view.ts'
import { CW, W, X, card, clip, doc, eyebrow, measure, rect, text, toneOf, wrap } from './panel-kit.ts'
import type { Tone } from './panel-kit.ts'

// The engram mark on the design's 46x50 view box.
const MARK_PATH = 'M 41.32 14 L 24 4 L 6.68 14 L 6.68 34 L 24 44 L 41.32 34'
const NODES = [[24, 4], [41.32, 14], [41.32, 34], [24, 44], [6.68, 34], [6.68, 14]]

/** The mark at x, y with a 22x24 box, in the logo colour. */
export function mark(x: number, y: number, w = 22, h = 24): string {
  const nodes = NODES.map(([cx, cy]) => `<circle cx="${cx}" cy="${cy}" r="3.6"/>`).join('')
  return `<svg x="${x}" y="${y}" width="${w}" height="${h}" viewBox="9 7 46 50"><g transform="translate(8 8)"><g class="s-logo" fill="none" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round"><path d="${MARK_PATH}"/><line x1="41.32" y1="14" x2="24" y2="24"/></g><g class="f-logo">${nodes}<circle cx="24" cy="24" r="3.8"/></g></g></svg>`
}

const REFRESH = '<path d="M21 12a9 9 0 1 1-3-6.7L21 8"/><path d="M21 3v5h-5"/>'

/** Header card: mark, italic serif wordmark, the status pill and the refresh glyph. The whole card is the refresh Button. */
export function headerSvg(status: ViewModel['status'] | null): string {
  const h = 44
  const refreshX = X + CW - 8 - 28
  let pill = ''
  if (status !== null && status.pill !== '') {
    const w = 10 + 6 + 6 + measure(status.pill, 12, 'sans') + 10
    const px = refreshX - 8 - w
    const dot: Tone = toneOf(status.level)
    pill = rect(px, 9, w, 26, 'raised', 7) + `<circle cx="${px + 13}" cy="22" r="3" class="f-${dot}"/>` + text(px + 22, 26.5, status.pill, { size: 12, weight: 500 })
  }
  const icon = `<g transform="translate(${refreshX + 7} 15) scale(${14 / 24})" class="s-sub" fill="none" stroke-width="2" stroke-linecap="round">${REFRESH}</g>`
  return doc(W, h + 8, card(0, h) + mark(X + 14, 10) + text(X + 38, 30, 'ngram', { size: 24, font: 'serif', italic: true }) + pill + icon, 'engram, refresh')
}

/** Box widths of the four tabs; they add up to the pane width. */
export const TAB_BOX = [104, 98, 92, 106]
const TAB_X = [14, 1, 1, 1]

/** One tab: a raised pill when active, its label centred, the row count in mono beside Tools. */
export function tabSvg(index: number, label: string, active: boolean, count?: number): string {
  const w = TAB_BOX[index]!
  const x = TAB_X[index]!
  const pillW = Math.max(70, w - 16)
  const suffix = count === undefined ? '' : String(count)
  const total = measure(label, 12.5) + (suffix === '' ? 0 : 4 + measure(suffix, 11, 'mono'))
  const lx = x + (pillW - total) / 2
  const tone: Tone = active ? 'text' : 'sub'
  return doc(w, 38, (active ? rect(x, 0, pillW, 30, 'raised', 8) : '') + text(lx, 19.5, label, { weight: 500, fill: tone }) +
    (suffix === '' ? '' : text(lx + measure(label, 12.5) + 4, 19.5, suffix, { size: 11, font: 'mono', fill: tone })), label)
}

export const tabParts = (vm: ViewModel, tab: TabId) =>
  TABS.map((t, i) => ({ id: t.id, svg: tabSvg(i, t.label, t.id === tab, t.id === 'tools' && vm.tools.length > 0 ? vm.tools.length : undefined), label: t.label }))

const PILL_FONT = 11.5
const pillWidth = (label: string) => Math.round(measure(label.toLowerCase(), PILL_FONT, 'mono') + 16)

/** The window switch: the left Svg (freshness line) and one Svg per window button. */
export function windowParts(updated: string, active: WindowId) {
  const pills = WINDOWS.map((w, i) => {
    const label = w.label.toLowerCase()
    const body = pillWidth(w.label)
    const box = body + (i === WINDOWS.length - 1 ? X + 4 : 2)
    const svg = doc(box, 34, (w.id === active ? rect(0, 2, body, 24, 'raised', 6) : '') + text(8, 18, label, { size: PILL_FONT, font: 'mono', fill: w.id === active ? 'text' : 'sub' }), label)
    return { id: w.id, label: w.label, box, svg }
  })
  const left = W - pills.reduce((s, p) => s + p.box, 0)
  return { left, boxes: [left, ...pills.map(p => p.box)], leftSvg: doc(left, 34, eyebrow(X + 4, 18, clip(updated, left - X - 8, 11, 'mono')), updated), pills }
}

/** Waiting or elsewhere: the prompt line in a card. */
export function waitingSvg(waiting: boolean): string {
  const lines = wrap(waiting ? 'Numbers appear once the agent calls context, impact or search in this window.' : 'Calls from this agent exist in other repositories.', CW - 28, 11.5, 3)
  const h = 14 + 13 + 10 + 20 + 8 + lines.length * 17 + 14
  const body = card(0, h) + eyebrow(X + 14, 24, waiting ? 'state · waiting' : 'state · elsewhere') +
    text(X + 14, 54, waiting ? '> waiting for first call_' : '> no calls in this repo yet_', { size: 15, weight: 300, font: 'mono' }) +
    lines.map((l, i) => text(X + 14, 76 + i * 17, l, { size: 11.5, fill: 'sub' })).join('')
  return doc(W, h + 8, body, waiting ? 'waiting for first call' : 'no calls in this repo yet')
}

/** Error card up to the retry row; `retrySvg` continues it. */
export function errorSvg(message: string, failed: boolean): string {
  const lines = failed ? wrap(message, CW - 28, 11.5, 3) : []
  const h = 14 + 13 + 8 + 24 + 8 + lines.length * 17
  const ring = failed ? 'bad' : 'line'
  const body = card(0, h, { rb: failed ? 0 : 12, ring }) +
    eyebrow(X + 14, 24, failed ? 'state · error' : 'engram', { fill: failed ? 'bad' : 'sub' }) +
    text(X + 14, 56, failed ? 'Cannot read engram' : 'Waiting for the first poll', { size: 22, font: 'serif', italic: true }) +
    lines.map((l, i) => text(X + 14, 78 + i * 17, l, { size: 11.5, fill: 'sub' })).join('')
  return doc(W, failed ? h : h + 8, body, failed ? 'Cannot read engram' : 'Waiting for the first poll')
}

/** Bottom of the error card: the underlined `retry` is the Button. */
export function retrySvg(): string {
  return doc(W, 36 + 8, card(0, 36, { rt: 0, ring: 'bad' }) + text(X + 14, 19, 'retry', { size: 12, weight: 500, font: 'mono', fill: 'bad', underline: true }), 'retry')
}
