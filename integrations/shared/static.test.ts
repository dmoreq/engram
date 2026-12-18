import { test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

// The pane is static by design: no motion of any kind in shared or adapter sources.
const BANNED = /\banimate|<animate|<set |transition|keyframes|isInteractive|hover=|setInterval|requestAnimationFrame/
const dirs = [
  import.meta.dirname,
  join(import.meta.dirname, '..', 'claude-code', 'engram-sidebar', 'hooks'),
  join(import.meta.dirname, '..', 'antigravity', 'engram-sidebar', 'hooks'),
  join(import.meta.dirname, '..', 'antigravity', 'engram-sidebar', 'sidecars', 'engram_sidebar'),
  join(import.meta.dirname, '..', 'antigravity', 'engram-sidebar', 'sidecars', 'engram_sidebar', 'public'),
  join(import.meta.dirname, '..', 'opencode', 'engram-sidebar'),
]

test('sources contain no animation, hover effect, or interactive Svg', () => {
  for (const dir of dirs) {
    if (!existsSync(dir)) continue
    for (const name of readdirSync(dir).filter(n => /\.(ts|tsx|mjs|js|css)$/.test(n) && !/\.test\.|static/.test(n))) {
      const text = readFileSync(join(dir, name), 'utf8').split('\n').filter(l => !l.trim().startsWith('//') && !l.trim().startsWith('*') && !l.trim().startsWith('/*'))
      const hit = text.find(l => BANNED.test(l))
      assert.equal(hit, undefined, `${name}: ${hit}`)
    }
  }
})
