// GENERATED from integrations/shared/panel-kit.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Svg kit for the desktop panels: the design's pixel grid, its light and dark
// colour tables, text helpers, cards and rows. Pure strings, no host API.
// An Svg is drawn as an image, so the theme is carried by a CSS media query
// inside it (`prefers-color-scheme`); without media support the light table
// applies. Colours are literal values per class (no CSS variables), so any
// renderer that reads a `<style>` block draws them. No animation, no hover.

export const W = 400 // pane width the design is drawn for
export const X = 12 // outer padding
export const CW = W - 2 * X // card width
export const GAP = 8

// Class, light value, dark value. Each class exists as fill (`f-`) and stroke (`s-`).
export const THEME: [string, string, string][] = [
  ['card', '#FFFFFF', '#282C34'],
  ['raised', '#EFEDE8', '#2F343E'],
  ['bg', '#F6F5F2', '#21252B'],
  ['track', '#E6E3DC', '#3A404B'],
  ['line', '#E6E3DC', '#3A404B'],
  ['text', '#1B1B1A', '#ABB2BF'],
  ['sub', '#6B6A66', '#8B93A1'],
  ['accent', '#0369A1', '#98C379'],
  ['accents', '#0369A11A', '#98C37926'],
  ['a2', '#0369A199', '#98C379A0'],
  ['a3', '#0369A14D', '#98C37955'],
  ['warn', '#A16207', '#E5C07B'],
  ['warns', '#A162071A', '#E5C07B22'],
  ['bad', '#B91C1C', '#E67A83'],
  ['logo', '#0284C7', '#61AFEF'],
]

export type Tone = (typeof THEME)[number][0]

const rules = (col: 1 | 2) => THEME.map(t => `.f-${t[0]}{fill:${t[col]}}.s-${t[0]}{stroke:${t[col]}}`).join('')
const STYLE = `<style>${rules(1)}@media (prefers-color-scheme:dark){${rules(2)}}</style>`

const FONTS = {
  sans: "Inter, system-ui, -apple-system, 'Segoe UI', sans-serif",
  mono: "'Geist Mono', ui-monospace, 'SF Mono', Menlo, monospace",
  serif: "'Instrument Serif', Georgia, serif",
} as const
export type Font = keyof typeof FONTS
const EM: Record<Font, number> = { sans: 0.56, mono: 0.6, serif: 0.46 }

export const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')
const n = (v: number) => String(Math.round(v * 100) / 100)

/** Estimated width of a string: an Svg cannot measure text, so every layout works from this. */
export function measure(s: string, size: number, font: Font = 'sans', ls = 0): number {
  return [...s].length * (EM[font] * size + ls)
}

/** Cut a string to a pixel width with an ellipsis. */
export function clip(s: string, width: number, size: number, font: Font = 'sans'): string {
  const max = Math.max(1, Math.floor(width / (EM[font] * size)))
  const chars = [...s]
  return chars.length <= max ? s : `${chars.slice(0, Math.max(1, max - 1)).join('')}…`
}

/** Break a string into at most `lines` lines of a pixel width; the last line ends in an ellipsis when cut. */
export function wrap(s: string, width: number, size: number, lines: number, font: Font = 'sans'): string[] {
  const max = Math.max(4, Math.floor(width / (EM[font] * size)))
  const out: string[] = []
  let line = ''
  for (const word of s.split(/\s+/).filter(Boolean)) {
    const next = line === '' ? word : `${line} ${word}`
    if ([...next].length <= max) { line = next; continue }
    if (line !== '') out.push(line)
    line = word
  }
  if (line !== '') out.push(line)
  if (out.length <= lines) return out
  const kept = out.slice(0, lines)
  kept[lines - 1] = clip(`${kept[lines - 1]} ${out.slice(lines).join(' ')}`, width, size, font)
  return kept
}

export type TextOptions = {
  fill?: Tone
  size?: number
  weight?: number
  font?: Font
  anchor?: 'start' | 'end' | 'middle'
  italic?: boolean
  /** Letter spacing in pixels. */
  ls?: number
  underline?: boolean
}

/** One text run; `y` is the baseline. */
export function text(x: number, y: number, s: string, o: TextOptions = {}): string {
  const font = o.font ?? 'sans'
  const attrs = [
    `x="${n(x)}"`, `y="${n(y)}"`, `class="f-${o.fill ?? 'text'}"`,
    `font-family="${FONTS[font]}"`, `font-size="${o.size ?? 12.5}"`,
    o.weight === undefined ? '' : `font-weight="${o.weight}"`,
    o.anchor === undefined || o.anchor === 'start' ? '' : `text-anchor="${o.anchor}"`,
    o.italic ? 'font-style="italic"' : '',
    o.ls === undefined ? '' : `letter-spacing="${o.ls}"`,
    o.underline ? 'text-decoration="underline"' : '',
  ].filter(Boolean).join(' ')
  return `<text ${attrs}>${esc(s)}</text>`
}

/** Mono eyebrow: 11px, 0.4px tracking, the sub colour unless told otherwise. */
export const eyebrow = (x: number, y: number, s: string, o: TextOptions = {}) =>
  text(x, y, s.toLowerCase(), { size: 11, font: 'mono', ls: 0.4, fill: 'sub', ...o })

export const rect = (x: number, y: number, w: number, h: number, fill: Tone, r = 0, extra = '') =>
  `<rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${n(h)}"${r > 0 ? ` rx="${n(r)}"` : ''} class="f-${fill}"${extra}/>`

/** Rounded rectangle with separate top and bottom radii (cards split across rows). */
function roundPath(x: number, y: number, w: number, h: number, rt: number, rb: number): string {
  return `M${n(x + rt)} ${n(y)}H${n(x + w - rt)}${rt > 0 ? `A${rt} ${rt} 0 0 1 ${n(x + w)} ${n(y + rt)}` : ''}V${n(y + h - rb)}${rb > 0 ? `A${rb} ${rb} 0 0 1 ${n(x + w - rb)} ${n(y + h)}` : ''}H${n(x + rb)}${rb > 0 ? `A${rb} ${rb} 0 0 1 ${n(x)} ${n(y + h - rb)}` : ''}V${n(y + rt)}${rt > 0 ? `A${rt} ${rt} 0 0 1 ${n(x + rt)} ${n(y)}` : ''}Z`
}

export type CardOptions = {
  x?: number
  w?: number
  fill?: Tone
  /** Ring colour; the line colour by default. */
  ring?: Tone
  /** Corner radii top and bottom: 12 for a whole card, 0 where a card continues in the next Svg. */
  rt?: number
  rb?: number
}

/** Card: a 1px ring around a fill, radius 12. Both are paths so a card can be cut between two Svgs. */
export function card(y: number, h: number, o: CardOptions = {}): string {
  const x = o.x ?? X
  const w = o.w ?? CW
  const rt = o.rt ?? 12
  const rb = o.rb ?? 12
  return `<path d="${roundPath(x, y, w, h, rt, rb)}" class="f-${o.ring ?? 'line'}"/><path d="${roundPath(x + 1, y + (rt > 0 ? 1 : 0), w - 2, h - (rt > 0 ? 1 : 0) - (rb > 0 ? 1 : 0), Math.max(0, rt - 1), Math.max(0, rb - 1))}" class="f-${o.fill ?? 'card'}"/>`
}

/** A 4px track with a fill and an optional target tick; `pct` is 0..100. */
export function track(x: number, y: number, w: number, pct: number, fill: Tone, tick?: number, h = 4): string {
  const f = Math.max(0, Math.min(100, pct)) / 100 * w
  const id = `t${Math.round(x)}${Math.round(y * 10)}`
  return `<clipPath id="${id}"><rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${h}" rx="${h / 2}"/></clipPath><g clip-path="url(#${id})">${rect(x, y, w, h, 'track')}${f > 0 ? rect(x, y, f, h, fill) : ''}</g>` +
    (tick === undefined ? '' : rect(x + (tick / 100) * w - 0.75, y, 1.5, h, 'text', 0, ' fill-opacity="0.6"'))
}

/** Stacked bar of rounded segments with 3px gaps, 6px high (pillars, outcomes). */
export function segments(x: number, y: number, w: number, parts: { pct: number; fill: Tone }[]): string {
  const live = parts.filter(p => p.pct > 0)
  const room = w - 3 * Math.max(0, live.length - 1)
  const total = live.reduce((s, p) => s + p.pct, 0) || 1
  let cx = x
  return live.map(p => {
    const sw = Math.max(3, (p.pct / total) * room)
    const out = rect(cx, y, sw, 6, p.fill, 3)
    cx += sw + 3
    return out
  }).join('')
}

/** A block of a column: its height and how to draw it at a given top. */
export type Block = { h: number; draw: (y: number) => string }

/** Stack blocks with the design's 8px gap and a bottom margin into one Svg of the pane width. */
export function column(blocks: (Block | null | false)[], alt: string, bottom = X): string {
  const live = blocks.filter((b): b is Block => !!b)
  let y = 0
  const body = live.map(b => {
    const out = b.draw(y)
    y += b.h + GAP
    return out
  }).join('')
  return doc(W, Math.max(1, y - GAP + bottom), body, alt)
}

/** Svg document: the pane width, the theme style and a body. */
export function doc(w: number, h: number, body: string, alt = ''): string {
  // No width or height: the viewBox is the design grid and the host scales the Svg to its slot, keeping the aspect.
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="xMinYMin meet" role="img" aria-label="${esc(alt)}">${STYLE}${body}</svg>`
}

/** Whole-percent shares of a row of design boxes; they sum to 100 (the last takes the rounding remainder). */
export function shares(boxes: number[]): number[] {
  const total = boxes.reduce((s, b) => s + b, 0)
  const out = boxes.map(b => Math.floor((100 * b) / total))
  out[out.length - 1] = 100 - out.slice(0, -1).reduce((s, v) => s + v, 0)
  return out
}

/** Colour class of a level for text and fills. */
export const toneOf = (level: 'ok' | 'warn' | 'bad' | 'idle', idle: Tone = 'sub'): Tone =>
  level === 'ok' ? 'accent' : level === 'warn' ? 'warn' : level === 'bad' ? 'bad' : idle

/**
 * Layout tier of a pane `columns` cells wide. The cut-offs follow the Antigravity sidebar's
 * container queries (359 and 680 px) at about 8 px a cell: under 45 columns one stacked column,
 * from 85 columns two columns, else the 400 px design.
 */
export type Tier = 'compact' | 'normal' | 'wide'
export const tierOf = (columns: number | undefined): Tier => (columns === undefined ? 'normal' : columns < 45 ? 'compact' : columns >= 85 ? 'wide' : 'normal')

/** Desktop pixels per terminal cell; an estimate, the host reports cells only (a measured sample was about 7.6). */
export const CELL_PX = 8
/** Whole percent of a `columns`-wide pane that `px` design pixels take, at most 100: caps a wide pane's drawing so text does not grow with it. */
export const capPct = (px: number, columns: number | undefined): number => Math.min(100, Math.round((100 * px) / ((columns ?? 60) * CELL_PX)))
