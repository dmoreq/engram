import { test } from 'node:test'
import assert from 'node:assert/strict'
import { engineRows, progressStrip } from './panel-engine.ts'
import type { ViewModel } from './session-view.ts'

const vm = (over: Partial<ViewModel>) => ({ engine: null, pending: [], ...over }) as unknown as ViewModel

test('engineRows shows empty states when the engine is absent', () => {
  const rows = engineRows(vm({}))
  assert.deepEqual(rows.map(s => s.rows[0]![1]), ['index absent (run eg build)', 'judge absent (optional)', 'memory absent'])
})

test('engineRows adds resolved, parse and per-language coverage', () => {
  const rows = engineRows(vm({ engine: {
    index: { exists: true, files: 10, symbols: 50, edges: 200, resolved_edges: 150, parse_errors: 1, stale_files: 0 },
    judge: { available: true, registry_ok: true, embedded: 5, eligible: 10, by_lang: { rust: { embedded: 5, eligible: 10 } } },
    memory: { exists: true, notes: 3, kind_mix: { directive: 2 } },
  } }))
  const flat = Object.fromEntries(rows.flatMap(s => s.rows.map(r => [r[0], r[1]])))
  assert.equal(flat['Edges (resolved)'], '200 (75.0%)')
  assert.equal(flat['Parsed without errors'], '90.0%')
  assert.equal(flat['rust'], '5 / 10 (50.0%)')
  assert.equal(flat['Kinds'], 'dire 2')
})

test('progressStrip prefers build, then embed, then the newest in-flight call', () => {
  assert.equal(progressStrip(vm({}))?.tag, undefined)
  assert.equal(progressStrip(vm({ pending: [{ id: 'a', k: 'eg:search', startedMs: 1000 }] }), false, 3500)?.right, '2.5s')
  const embed = { engine: { judge: { embed_status: { state: 'running', lang: 'rust', done: 5, total: 10, sym_per_sec: 5 } } } }
  assert.deepEqual(progressStrip(vm(embed))?.pct, 50)
  assert.equal(progressStrip(vm(embed), true)?.tag, 'BUILD')
})
