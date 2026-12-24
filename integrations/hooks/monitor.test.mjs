import { test } from 'node:test';
import assert from 'node:assert/strict';
import { findSymbolLookup } from './shared/ledger.mjs';

test('findSymbolLookup accepts repository symbol searches inside chains and pipes', () => {
  const ok = [
    ['ls; rg -n "load_ids|read_ids" scripts/*.py | head', ['load_ids', 'read_ids']],
    ["rg -n 'class CandidateIndex' -A25 src | head", ['CandidateIndex']],
    ["grep -rn 'compute_x\\|get_y' --include=*.py . | grep -v venv", ['compute_x', 'get_y']],
    ['cd /r/sub && git grep -n "notify_all("', ['notify_all']],
    ['rg "Restorer\\(" /r/src', ['Restorer']],
  ];
  for (const [cmd, terms] of ok) assert.deepEqual(findSymbolLookup(cmd, '/r'), { eligible: true, reason: 'ok', terms }, cmd);
});

test('findSymbolLookup rejects text, docs, single files, other repositories, and heredoc bodies', () => {
  const no = [
    ['cargo test', 'no_search'],
    ['rg --files src', 'no_search'],
    ['cat <<EOF\nrg load_ids src\nEOF', 'no_search'],
    ['rg -n "failed to load|retry later" src', 'not_symbol'],
    ['rg -i grok src', 'not_symbol'],
    ['rg "case\\.tsv" src', 'not_symbol'],
    ['rg load_ids docs README.md', 'non_code'],
    ["rg load_ids -g '*.md'", 'non_code'],
    ['rg load_ids src/a.py', 'file_scope'],
    ['rg load_ids /other/src', 'out_of_repo'],
    ['cd /r2 && rg load_ids', 'out_of_repo'],
    ['cd ~/x; rg load_ids src', 'out_of_repo'],
  ];
  for (const [cmd, reason] of no) assert.deepEqual(findSymbolLookup(cmd, '/r'), { eligible: false, reason, terms: [] }, cmd);
});
