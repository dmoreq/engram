import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

// The pane is static by design: no motion of any kind in shared or adapter sources.
const BANNED = /\banimate|<animate|<set |transition|keyframes|isInteractive|hover=|setInterval|requestAnimationFrame/
const dirs = [import.meta.dirname, join(import.meta.dirname, '..', 'claude-code', 'engram-sidebar', 'hooks')]

test('sources contain no animation, hover effect, or interactive Svg', () => {
  for (const dir of dirs) {
    for (const name of readdirSync(dir).filter(n => /\.(ts|tsx)$/.test(n) && !/\.test\.|static/.test(n))) {
      const text = readFileSync(join(dir, name), 'utf8').split('\n').filter(l => !l.trim().startsWith('//') && !l.trim().startsWith('*') && !l.trim().startsWith('/*'))
      const hit = text.find(l => BANNED.test(l))
      assert.equal(hit, undefined, `${name}: ${hit}`)
    }
  }
})
