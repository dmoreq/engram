import { test } from 'node:test'
import assert from 'node:assert/strict'
import { annotate, inflight, classifyShell, classifyShellAll, classifyTool, discoveryCalls, extractPatchPaths, impactCoverage, isCodeLookup, isCodePath, isPureEgShell, isPureSymbolSearch, isRepoDiscovery, isVerifyCommand, record, workflowCoverage, LEDGER_MAX, type Entry } from './ledger.ts'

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

test('antigravity tools and impactCoverage map cleanly', () => {
  assert.equal(classifyTool({ tool: 'grep_search' }), 'discover')
  assert.equal(classifyTool({ tool: 'find_by_name' }), 'discover')
  assert.equal(classifyTool({ tool: 'read_file' }), 'read')
  assert.equal(classifyTool({ tool: 'view_file' }), 'read')
  assert.equal(classifyTool({ tool: 'replace_file_content' }), 'edit')
  assert.equal(classifyTool({ tool: 'run_command', command: 'rg foo src/' }), 'discover')
  assert.equal(classifyTool({ tool: 'call_mcp_tool', server: 'engram', toolName: 'impact' }), 'eg:impact')
  assert.equal(classifyTool({ tool: 'call_mcp_tool', server: 'other', toolName: 'impact' }), null)
  const list = seq(['eg:impact', 'edit', ...Array(15).fill('discover'), 'eg:search', 'edit'])
  assert.deepEqual(impactCoverage(list, 0), { covered: 1, total: 2 })
  assert.equal(isPureEgShell('eg search foo'), true)
  assert.equal(isPureEgShell('unzip -l a.zip && eg mem query x'), false)
  assert.equal(isPureEgShell('rg foo src/'), false)
  assert.equal(isCodePath('/repo/src/main.rs'), true)
  assert.equal(isCodePath('/tmp/eg-repo/src/main.rs', '/tmp/eg-repo'), true)
  assert.equal(isCodePath('/tmp/eg-repo/src/main.rs'), false)
  assert.equal(isCodePath('/repo/plugin.json'), false)
  assert.equal(isCodePath('/repo/docs/guide.md'), false)
  assert.equal(isRepoDiscovery('rg foo ~/.gemini/config/'), false)
  assert.equal(isRepoDiscovery('rg foo /other/path', '/repo'), false)
  assert.equal(isRepoDiscovery('rg foo /repo/src', '/repo'), true)
  assert.equal(isRepoDiscovery('fd . docs/'), false)
  assert.equal(isRepoDiscovery("fd -HI '\\.(jsonl|md)$' bench/kaggle-eval/results docs/baselines"), false)
  assert.equal(isRepoDiscovery('fd . tests/cli'), true)
  const mixed: Entry[] = [
    { t: 10, k: 'discover', code: false },
    { t: 11, k: 'discover', code: true },
    { t: 12, k: 'edit', code: false },
  ]
  assert.equal(discoveryCalls(mixed, 0), 1)
  assert.equal(workflowCoverage(mixed, 0).memory, null)
})

test('inflight lists unannotated recent calls only', () => {
  const list: Entry[] = [
    { t: 100, k: 'eg:search', ts_ms: 100_000 },
    { t: 100, k: 'eg:callers', ts_ms: 100_500, n: 40, ms: 20 },
    { t: 10, k: 'discover' },
  ]
  const out = inflight(list, 103_000)
  assert.deepEqual(out.map(x => x.k), ['eg:search'])
  assert.equal(out[0]!.startedMs, 100_000)
})

test('path-qualified eg, isPureSymbolSearch, and isVerifyCommand classify accurately', () => {
  assert.equal(classifyShell('./target/release/eg search foo'), 'eg:search')
  assert.equal(classifyShell('~/.cargo/bin/eg --root /r callers bar'), 'eg:callers')
  assert.equal(isPureEgShell('./target/release/eg mem query x'), true)
  assert.deepEqual(classifyShellAll('eg build && eg reuse a.rs && eg impact --diff'), ['eg:build', 'eg:reuse', 'eg:impact'])

  assert.deepEqual(isPureSymbolSearch('rg -n foo_bar src/'), { ok: true, term: 'foo_bar' })
  assert.deepEqual(isPureSymbolSearch('rg -rn foo_bar src/'), { ok: true, term: 'foo_bar' })
  assert.deepEqual(isPureSymbolSearch('rg -ni "EmbedTask|task_prefix" src/ | head -n 40'), { ok: true, term: 'EmbedTask task_prefix' })
  assert.deepEqual(isPureSymbolSearch('rg -A 3 "MyClass.run" src/'), { ok: true, term: 'MyClass.run' })
  assert.deepEqual(isPureSymbolSearch('rg "foo.*bar" src/'), { ok: false, term: '' })
  assert.deepEqual(isPureSymbolSearch('rg -l foo src/'), { ok: false, term: '' })
  assert.deepEqual(isPureSymbolSearch('rg foo src/ | xargs rm'), { ok: false, term: '' })
  assert.deepEqual(isPureSymbolSearch('rg foo README.md'), { ok: false, term: '' })

  assert.equal(isVerifyCommand('cargo test --locked'), true)
  assert.equal(isVerifyCommand('python3 -m pytest tests/'), true)
  assert.equal(isVerifyCommand('node --test hooks/hook.test.mjs'), true)
  assert.equal(isVerifyCommand('git diff --stat'), true)
  assert.equal(isVerifyCommand('rg foo src/'), false)
})

test('apply_patch, eg arch, and extractPatchPaths classify accurately', () => {
  assert.equal(classifyTool({ tool: 'apply_patch' }), 'edit')
  assert.equal(classifyShell('eg arch --diff'), 'eg:arch')
  assert.deepEqual(classifyShellAll('eg build && eg arch --diff'), ['eg:build', 'eg:arch'])
  const patch = [
    '*** Begin Patch',
    '*** Update File: src/main.rs',
    '@@',
    '-let x = 1;',
    '+let x = 2;',
    '*** Add File: src/helper.rs',
    '+pub fn ok() {}',
    '*** Delete File: src/old.rs',
    '*** Update File: src/main.rs',
    '*** End Patch',
  ].join('\n')
  assert.deepEqual(extractPatchPaths(patch), ['src/main.rs', 'src/helper.rs', 'src/old.rs'])
  assert.deepEqual(extractPatchPaths(''), [])
})
