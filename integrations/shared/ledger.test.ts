import { test } from 'node:test'
import assert from 'node:assert/strict'
import { annotate, classifyShell, classifyTool, discoveryCalls, isCodeLookup, record, workflowCoverage, LEDGER_MAX, type Entry } from './ledger.ts'

test('shell discovery is the first stage of a pipeline, not a filter', () => {
  assert.equal(classifyShell('rg -n foo src | head -20'), 'discover')
  assert.equal(classifyShell('cd /repo && rg foo'), 'discover')
  assert.equal(classifyShell('find . -name "*.rs"'), 'discover')
  assert.equal(classifyShell('git grep -n foo'), 'discover')
  assert.equal(classifyShell('FOO=1 grep -r bar .'), 'discover')
  assert.equal(classifyShell('cargo test 2>&1 | grep FAILED'), null)
  assert.equal(classifyShell('git log --oneline | rg fix'), null)
})

test('eg calls and shell edits get their own kinds', () => {
  assert.equal(classifyShell('eg search toViewModel --limit 5'), 'eg:search')
  assert.equal(classifyShell('eg --root /r callers foo'), 'eg:callers')
  assert.equal(classifyShell('eg --version'), 'eg:other')
  assert.equal(classifyShell('eg mem query "stale index"'), 'eg:mem_query')
  assert.equal(classifyShell('sed -i "" s/a/b/ file.ts'), 'edit')
  assert.equal(classifyShell('perl -pi -e "s/a/b/" f.py'), 'edit')
  assert.equal(classifyShell('sed -n 1,20p file.ts'), 'read')
  assert.equal(classifyShell('cat a.ts | head -5'), 'read')
  assert.equal(classifyShell('ls -la'), null)
})

test('native and MCP tools map to ledger kinds', () => {
  assert.equal(classifyTool({ tool: 'Grep' }), 'discover')
  assert.equal(classifyTool({ tool: 'Glob' }), 'discover')
  assert.equal(classifyTool({ tool: 'Edit' }), 'edit')
  assert.equal(classifyTool({ tool: 'mcp__engram__search' }), 'eg:search')
  assert.equal(classifyTool({ tool: 'Bash', command: 'rg x' }), 'discover')
  assert.equal(classifyTool({ tool: 'Bash' }), null)
  assert.equal(classifyTool({ tool: 'Read' }), 'read')
})

test('record keeps a week and a bounded count, and stores no command text', () => {
  const week = 7 * 86400
  const aged = record([{ t: 1, k: 'edit' }], 'discover', week + 100)
  assert.deepEqual(aged, [{ t: week + 100, k: 'discover' }])
  const big = Array.from({ length: LEDGER_MAX + 5 }, (_, i) => ({ t: 1000 + i, k: 'edit' }))
  assert.equal(record(big, 'edit', 5000).length, LEDGER_MAX)
  assert.deepEqual(Object.keys(aged[0]!), ['t', 'k'])
})

test('discoveryCalls counts only discovery inside the window', () => {
  const list: Entry[] = [{ t: 1, k: 'discover' }, { t: 5, k: 'discover' }, { t: 6, k: 'eg:search' }]
  assert.equal(discoveryCalls(list, 5), 1)
})

const seq = (kinds: string[]): Entry[] => kinds.map((k, i) => ({ t: 100 + i, k }))

test('coverage: memory, search before edit, reuse after edit', () => {
  const full = seq(['eg:mem_query', 'eg:search', 'edit', 'edit', 'eg:reuse'])
  assert.deepEqual(workflowCoverage(full, 0), {
    memory: true, search: { covered: 1, total: 1 }, reuse: { covered: 1, total: 1 },
  })
  const bare = seq(['discover', 'edit', ...Array(15).fill('discover')])
  assert.deepEqual(workflowCoverage(bare, 0), {
    memory: false, search: { covered: 0, total: 1 }, reuse: { covered: 0, total: 1 },
  })
})

test('coverage: a pending burst is not counted against reuse, no edits is null', () => {
  const pending = seq(['eg:callers', 'edit', 'discover'])
  assert.deepEqual(workflowCoverage(pending, 0).reuse, { covered: 0, total: 0 })
  assert.deepEqual(workflowCoverage(seq(['eg:search']), 0), {
    memory: null, search: { covered: 0, total: 0 }, reuse: { covered: 0, total: 0 },
  })
})

test('coverage: separate bursts count separately and the window filters old entries', () => {
  const two = seq(['eg:search', 'edit', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'discover', 'edit'])
  assert.equal(workflowCoverage(two, 0).search.total, 2)
  assert.equal(workflowCoverage(two, 116).search.total, 1)
})

test('annotate fills the newest unmeasured entry of a kind', () => {
  const list: Entry[] = [{ t: 1, k: 'discover', n: 40 }, { t: 2, k: 'discover' }, { t: 3, k: 'edit' }]
  assert.deepEqual(annotate(list, 'discover', { n: 90, ms: 5 })[1], { t: 2, k: 'discover', n: 90, ms: 5 })
  assert.equal(annotate(list, 'eg:search', { n: 1 }), list)
})

test('record keeps measured fields and code lookups exclude docs and logs', () => {
  assert.deepEqual(record([], 'discover', 10, { sym: true }), [{ t: 10, k: 'discover', sym: true }])
  assert.equal(isCodeLookup('rg foo src/'), true)
  assert.equal(isCodeLookup('rg foo README.md'), false)
  assert.equal(isCodeLookup(undefined), true)
})
