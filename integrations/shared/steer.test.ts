import { test } from 'node:test'
import assert from 'node:assert/strict'
import { HINT, ROUTING, hintAfter, offersEngram } from './steer.ts'

test('the routing section names the tools and stays short', () => {
  assert.ok(ROUTING.split('\n').length <= 6)
  for (const word of ['search', 'callers', 'reuse', 'mem_query', 'ToolSearch']) assert.match(ROUTING, new RegExp(word))
})

test('the section applies when engram or ToolSearch is offered', () => {
  assert.equal(offersEngram(['Bash', 'ToolSearch']), true)
  assert.equal(offersEngram(['Bash', 'mcp__engram__search']), true)
  assert.equal(offersEngram(['Bash', 'Read']), false)
})

test('hint appears after discovery when engram was not used lately', () => {
  assert.equal(hintAfter([], 0, 1000, 'rg foo src'), HINT)
  assert.equal(hintAfter([{ t: 1, k: 'discover' }], 0, 1000, undefined), HINT)
})

test('hint is rate limited, skipped near engram use and for non-code targets', () => {
  assert.equal(hintAfter([], 950, 1000, 'rg foo'), null)
  assert.equal(hintAfter([{ t: 1, k: 'eg:search' }, { t: 2, k: 'discover' }], 0, 1000, 'rg foo'), null)
  assert.equal(hintAfter([], 0, 1000, 'rg foo README.md'), null)
  assert.equal(hintAfter([], 0, 1000, 'rg foo node_modules'), null)
  const old = Array.from({ length: 12 }, (_, i) => ({ t: i, k: 'discover' }))
  assert.equal(hintAfter([{ t: 0, k: 'eg:search' }, ...old], 0, 1000, 'rg foo'), HINT)
  // mem_query and build must not suppress navigation steering.
  assert.equal(hintAfter([{ t: 990, k: 'eg:mem_query' }, { t: 991, k: 'eg:build' }], 0, 1000, 'rg foo'), HINT)
})
