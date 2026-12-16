import type { EngineInterface } from 'claude-code'

// Terminal fallback primitives: cards, tiles, bars, dividers. Plain functions
// that return Box and Text; the desktop draws Svg panels instead (panels.tsx).
// No state and no motion.
// Surfaces are translucent tints from the shared tokens so they blend into a
// light or a dark host; text colours stay host theme keys for contrast, and
// the host's own font is used (a Text takes no font family, only `mono`,
// `italic`, a size step and a weight).
import { PAINT, SURFACE, boxColor } from './tokens'
import type { Hue, Level } from './tokens'
import type { Chip } from './session-view'

export type Els = ReturnType<EngineInterface['ui']['resolve']>
type Node = unknown
export type SvgFn = (p: { source: string; alt: string }) => unknown

/** Text colour of a level: plain and dim stay the host's own; warn and bad use its theme keys. */
export const TEXT_KEY: Record<Level, string | undefined> = { ok: undefined, warn: 'warning', bad: 'error', idle: undefined }

/**
 * The host's Svg element on a surface that draws it. The terminal's table also
 * answers `Svg` (as a fragment that draws nothing), so the surface decides,
 * not the element: the terminal gets the Box and Text panes.
 */
export const svgFor = (els: Els, surface: string): SvgFn | undefined =>
  surface === 'terminal' ? undefined : (els as { Svg?: unknown }).Svg as SvgFn | undefined

// The host takes whole percentages only; a zero-width fill is left out.
export const pctWidth = (pct: number) => `${Math.round(Math.max(0, Math.min(100, pct)))}%`

type Part = { pct: number; hue: Hue }

function shareBar(els: Els, parts: Part[]) {
  const { Box } = els
  return (
    <Box flexDirection="row" width="100%" height={1} backgroundColor={SURFACE.track}>
      {parts.filter(p => Math.round(p.pct) > 0).map((p, i) => <Box key={`b-${i}`} width={pctWidth(p.pct)} height={1} backgroundColor={boxColor(p.hue)} />)}
    </Box>
  )
}

/** One-row share bar (loop, adoption, tools). */
export const bar = (els: Els, pct: number, hue: Hue) => shareBar(els, [{ pct, hue }])

/** Stacked bar (pillars, outcomes). */
export const stack = (els: Els, parts: Part[]) => shareBar(els, parts)

/** Dashed rule between rows. */
export function divider({ Text }: Els) {
  return <Text dimColor wrap="truncate">{'- '.repeat(120)}</Text>
}

/** Section label: lowercase mono caption in the sub colour. */
export function eyebrow({ Text }: Els, text: string, color?: string) {
  return <Text mono size="caption" dimColor={color === undefined} color={color}>{text.toLowerCase()}</Text>
}

export type CardOptions = {
  title: string
  subheader?: string
  /** Card fill; the neutral card by default. */
  fill?: string
  /** Ring colour; the neutral line by default. */
  ring?: string
  /** Eyebrow colour; the sub colour by default. */
  titleColor?: string
}

/** Card: 1 cell ring in a low-alpha line, a faint fill, an eyebrow title with a quiet subheader, then the body. */
export function card(els: Els, o: CardOptions, ...body: Node[]) {
  const { Box, Text } = els
  return (
    <Box flexDirection="column" gap={1} padding={1} borderStyle="round" borderColor={o.ring ?? SURFACE.line} backgroundColor={o.fill ?? SURFACE.card}>
      <Box flexDirection="row" justifyContent="space-between">
        {eyebrow(els, o.title, o.titleColor)}
        {o.subheader !== undefined && <Text dimColor size="caption" mono tabular>{o.subheader}</Text>}
      </Box>
      {body}
    </Box>
  )
}

/** Small colour square that keys a legend row to its bar segment. */
export function dot({ Box }: Els, hue: Hue) {
  return <Box width={1} height={1} backgroundColor={boxColor(hue)} />
}

/** Two-column legend: dot, name, right-aligned value. The text carries the meaning; the hue only keys it. */
export function legend(els: Els, rows: { key: string; hue: Hue; label: string; value: string }[]) {
  const { Box, Text } = els
  return (
    <Box flexDirection="row" flexWrap="wrap">
      {rows.map(r => (
        <Box key={`lg-${r.key}`} width="50%" flexDirection="row" gap={1} paddingRight={1}>
          {dot(els, r.hue)}
          <Box flexGrow={1}><Text size="caption" weight="medium">{r.label}</Text></Box>
          <Text size="caption" mono tabular>{r.value}</Text>
        </Box>
      ))}
    </Box>
  )
}

/** Inline counters: `calls 6  miss 1`, each coloured by its level. */
export function chips({ Box, Text }: Els, items: Chip[]) {
  return (
    <Box flexDirection="row" gap={2} flexWrap="wrap">
      {items.map(c => <Text key={`ch-${c.label}`} size="caption" mono tabular color={TEXT_KEY[c.level]} dimColor={TEXT_KEY[c.level] === undefined}>{`${c.label} ${c.value}`}</Text>)}
    </Box>
  )
}

/** Quiet pill: the share badge beside a ranked row, or the status in the header. One row high: a fill, no border, no dot. */
export function pill({ Box, Text }: Els, text: string, color?: string) {
  return (
    <Box paddingX={1} backgroundColor={SURFACE.card}>
      <Text size="caption" mono tabular color={color}>{text}</Text>
    </Box>
  )
}

/** Hero number in mono with its unit in the sub colour. The host has no light weight and no letter-spacing, so size and `mono` carry the look. */
export function hero({ Box, Text }: Els, o: { value: string; unit?: string; size: 'title' | 'heading'; color?: string }) {
  return (
    <Box flexDirection="row" gap={1} alignItems="flex-end">
      <Text mono tabular size={o.size} color={o.color}>{o.value}</Text>
      {o.unit !== undefined && o.unit !== '' && <Text dimColor size="caption">{o.unit}</Text>}
    </Box>
  )
}

export type BentoTile = {
  label: string
  value: string
  unit?: string
  caption: string
  /** Larger value for the 2x2 and 2x1 sizes. */
  big?: boolean
  trend?: Node
  /** Share bar under the value, 0..100. */
  pct?: number
  /** Text colour of the value (a status), host theme key. */
  valueColor?: string
}

/** Bento tile: label with trend, value, bar, caption. One primitive for every size. */
export function bentoTile(els: Els, t: BentoTile) {
  const { Box, Text } = els
  return (
    <Box key={`tile-${t.label}`} flexDirection="column" flexGrow={1} gap={t.big ? 1 : 0} padding={1} borderStyle="round" borderColor={SURFACE.line} backgroundColor={SURFACE.card}>
      <Box flexDirection="column">
        {eyebrow(els, t.label)}
        {t.trend}
      </Box>
      {hero(els, { value: t.value, unit: t.unit, size: t.big ? 'title' : 'heading', color: t.valueColor })}
      {t.pct !== undefined && bar(els, t.pct, 'accent')}
      <Text dimColor size="caption" mono tabular>{t.caption}</Text>
    </Box>
  )
}

/** Trend badge: ASCII arrow plus the change; a drop uses the warning colour, a rise the plain text. */
export function trend({ Text }: Els, delta: { text: string; level: Level } | null, baseline: string) {
  if (delta === null) return null
  const arrow = delta.text.startsWith('+') ? '^' : delta.text.startsWith('-') ? 'v' : ''
  return <Text size="caption" mono tabular color={TEXT_KEY[delta.level]} dimColor={delta.level === 'idle'}>{`${arrow} ${delta.text} ${baseline}`.trim()}</Text>
}
