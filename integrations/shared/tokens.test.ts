import { test } from 'node:test'
import assert from 'node:assert/strict'
import { SOFT_ONE_DARK, SOFT_ONE_LIGHT, type SoftOneTokens } from './tokens.ts'

const lum = (hex: string) => {
  const c = [1, 3, 5]
    .map(i => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map(v => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  return 0.2126 * c[0]! + 0.7152 * c[1]! + 0.0722 * c[2]!
}
const contrast = (a: string, b: string) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05)

test('both Soft One themes define the exact same token keys as valid #RRGGBB hex', () => {
  const lightKeys = Object.keys(SOFT_ONE_LIGHT).sort()
  const darkKeys = Object.keys(SOFT_ONE_DARK).sort()
  assert.deepEqual(lightKeys, darkKeys)
  for (const [name, table] of [['light', SOFT_ONE_LIGHT], ['dark', SOFT_ONE_DARK]] as const) {
    for (const [k, v] of Object.entries(table)) {
      assert.match(v, /^#[0-9A-F]{6}$/i, `${name}.${k}=${v}`)
    }
  }
})

test('Soft One matches exact ds/soft-one/tokens.json values', () => {
  assert.equal(SOFT_ONE_LIGHT['ink-muted'], '#696C77')
  assert.equal(SOFT_ONE_LIGHT['ok-ink'], '#3B7D3A')
  assert.equal(SOFT_ONE_LIGHT['danger-ink'], '#C0392B')
  assert.equal(SOFT_ONE_DARK['ink-muted'], '#8B929E')
  assert.equal(SOFT_ONE_DARK['ink-subtle'], '#7F848E')
  assert.equal(SOFT_ONE_DARK['danger-ink'], '#E06C75')
})

test('Soft One text tokens keep readable contrast on their paired grounds', () => {
  const checks: [string, (t: SoftOneTokens) => [string, string]][] = [
    ['ink on bg', t => [t.ink, t.bg]],
    ['ink on surface', t => [t.ink, t.surface]],
    ['ink-muted on bg', t => [t['ink-muted'], t.bg]],
    ['ink-muted on surface', t => [t['ink-muted'], t.surface]],
    ['ink-subtle on bg', t => [t['ink-subtle'], t.bg]],
    ['ink-subtle on surface', t => [t['ink-subtle'], t.surface]],
    ['on-ink on ink', t => [t['on-ink'], t.ink]],
    ['ok-ink on ok-tint', t => [t['ok-ink'], t['ok-tint']]],
    ['warn-ink on warn-tint', t => [t['warn-ink'], t['warn-tint']]],
    ['danger-ink on danger-tint', t => [t['danger-ink'], t['danger-tint']]],
  ]
  for (const [theme, table] of [['light', SOFT_ONE_LIGHT], ['dark', SOFT_ONE_DARK]] as const) {
    for (const [label, pair] of checks) {
      const [fg, bg] = pair(table)
      const ratio = contrast(fg, bg)
      assert.ok(ratio >= 3.7, `${theme} ${label} (${fg} on ${bg}): ${ratio.toFixed(2)} < 3.7`)
    }
  }
})

test('Soft One graphic marks remain distinguishable on surface and sunken grounds', () => {
  const onSurface: (keyof SoftOneTokens)[] = ['ok', 'warn', 'danger', 'gemini']
  for (const [theme, table] of [['light', SOFT_ONE_LIGHT], ['dark', SOFT_ONE_DARK]] as const) {
    for (const key of onSurface) {
      const fg = table[key]
      const r = contrast(fg, table.surface)
      assert.ok(r >= 3.0, `${theme} ${key} on surface (${fg} on ${table.surface}): ${r.toFixed(2)} < 3.0`)
      const rs = contrast(fg, table['surface-sunken'])
      assert.ok(rs >= 2.5, `${theme} ${key} on surface-sunken (${fg} on ${table['surface-sunken']}): ${rs.toFixed(2)} < 2.5`)
    }
  }
})
