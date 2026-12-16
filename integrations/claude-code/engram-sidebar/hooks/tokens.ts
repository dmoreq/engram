// GENERATED from integrations/shared/tokens.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Design tokens for every engram session pane. Pure data and pure functions.
// Minimalism: one accent, one warning, one error, everything else neutral.
// The host exposes no light/dark mode to a plugin, so each colour is a single
// compromise value that stays visible on a light and on a dark surface; text
// colours are never set here (the host theme keys `warning` and `error`, and
// the default and dim text colours, follow the person's theme and keep their
// contrast). These values paint the terminal fallback only: Box bars and card
// tints. The desktop panels are Svg with the design's exact light and dark
// tables (`panel-kit.ts`). Graphics need 3:1 (WCAG 1.4.11); `tokens.test.ts`
// checks that against a light card, a dark card and both pane grounds.
// Static only: colour, never motion.

export type Level = 'ok' | 'warn' | 'bad' | 'idle'
/** The accent at three strengths (pillars: Graph, Reuse, Memory), warn, bad, and neutral. */
export type Hue = 'accent' | 'accent60' | 'accent30' | 'warn' | 'bad' | 'neutral'
export type Paint = { color: string; alpha: number }

export const ACCENT = '#3585B5'
export const WARN = '#AD7E2C'
export const BAD = '#C84640'
export const NEUTRAL = '#8A8780'

export const PAINT: Record<Hue, Paint> = {
  accent: { color: ACCENT, alpha: 1 },
  accent60: { color: ACCENT, alpha: 0.6 },
  accent30: { color: ACCENT, alpha: 0.3 },
  warn: { color: WARN, alpha: 1 },
  bad: { color: BAD, alpha: 1 },
  neutral: { color: NEUTRAL, alpha: 0.6 },
}

/** Hue each outcome level draws in. */
export const TONE: Record<Level, Hue> = { ok: 'accent', warn: 'warn', bad: 'bad', idle: 'neutral' }

/** `#RRGGBB` plus an alpha in 0..1 becomes `#RRGGBBAA`, so a fill blends into a light or a dark host. */
export function tint(color: string, alpha: number): string {
  const a = Math.round(Math.max(0, Math.min(1, alpha)) * 255)
  return `${color.slice(0, 7)}${a.toString(16).padStart(2, '0').toUpperCase()}`
}

/** Hue as a Box colour: the paint's colour at its alpha. */
export const boxColor = (hue: Hue): string => tint(PAINT[hue].color, PAINT[hue].alpha)

/** Card, ring, track and callout recipes: one place for every alpha. */
export const SURFACE = {
  card: tint(NEUTRAL, 0.07),
  line: tint(NEUTRAL, 0.35),
  track: tint(NEUTRAL, 0.22),
  /** Attention and callout fills, about 10%. */
  tone: (hue: 'accent' | 'warn') => tint(PAINT[hue].color, 0.1),
  /** Ring of a card that draws attention (the error card). */
  ring: (hue: 'warn' | 'bad') => tint(PAINT[hue].color, 0.7),
} as const
