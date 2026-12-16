import { test } from 'node:test'
import assert from 'node:assert/strict'
import { ACCENT, BAD, NEUTRAL, PAINT, SURFACE, TONE, WARN, boxColor, tint, type Hue, type Level } from './tokens.ts'

test('tint appends a two-digit alpha and clamps it', () => {
  assert.equal(tint('#22C55E', 0), '#22C55E00')
  assert.equal(tint('#22C55E', 0.1), '#22C55E1A')
  assert.equal(tint('#22C55E', 1), '#22C55EFF')
  assert.equal(tint('#22C55E', 2), '#22C55EFF')
  assert.equal(tint('#22C55EFF', 0.5), '#22C55E80')
})

test('every level maps to a hue and the palette has one accent, warning and error', () => {
  for (const level of ['ok', 'warn', 'bad', 'idle'] as Level[]) assert.ok(TONE[level] in PAINT)
  assert.deepEqual(Object.keys(PAINT), ['accent', 'accent60', 'accent30', 'warn', 'bad', 'neutral'])
  assert.deepEqual(['accent60', 'accent30'].map(h => PAINT[h as Hue].color), [ACCENT, ACCENT])
  assert.deepEqual([PAINT.accent.alpha, PAINT.accent60.alpha, PAINT.accent30.alpha], [1, 0.6, 0.3])
})

test('surface recipes and box colours are translucent', () => {
  for (const v of [SURFACE.card, SURFACE.line, SURFACE.track, SURFACE.tone('warn'), SURFACE.ring('bad'), boxColor('accent60')]) assert.match(v, /^#[0-9A-F]{8}$/)
})

const lum = (hex: string) => {
  const c = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(v => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
const contrast = (a: string, b: string) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05)

test('graphic colours keep 3:1 on light and dark cards and grounds', () => {
  const grounds = ['#FFFFFF', '#F6F5F2', '#1D1C19', '#151412']
  for (const [name, color] of Object.entries({ ACCENT, WARN, BAD, NEUTRAL })) {
    for (const ground of grounds) assert.ok(contrast(color, ground) >= 3, `${name} on ${ground}: ${contrast(color, ground).toFixed(2)}`)
  }
})

test('the palette is not the violet or teal of the old one', () => {
  for (const old of ['#8B5CF6', '#14B8A6', '#7C3AED', '#0D9488']) assert.ok(![ACCENT, WARN, BAD].includes(old))
})
