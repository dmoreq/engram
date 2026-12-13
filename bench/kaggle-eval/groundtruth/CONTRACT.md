# Ground-truth authoring contract

Workspace root: `bench/kaggle-eval` (relative to the engram repository root).
Corpus: `corpus/cattrs` — a pinned clone of `python-attrs/cattrs` at
`150d96fa9ed27bafd5e7be744e236e6e1efc214d`, MIT licensed. Treat it as read-only;
copy it to `results/scratch/` before mutating anything.

Toolchain:
- `eg` (engram 1.3.8) is on `PATH`.
- Python env: `bench/kaggle-eval/.venv/bin/python`.
- Run the corpus test suite with
  `cd corpus/cattrs && PYTHONPATH=src ../../.venv/bin/python -m pytest <node> -q`.

Hard rule: ground truth must never be derived from `eg` output. Derive it from
the source code with `ast`, `rg`, and execution of the project's own tests.

Each authoring agent writes exactly one file, `groundtruth/parts/<category>.json`,
and touches no other tracked file. Shape:

```json
{
  "category": "impact",
  "samples": [ <sample>, ... ]
}
```

Every sample has:

| Field | Type | Meaning |
| --- | --- | --- |
| `sample_id` | string | `<category>-01` .. `<category>-10` |
| `category` | string | `impact` \| `rootcause` \| `reuse` \| `memory` |
| `question` | string | The exact prompt text handed to the model |
| `gt` | object | Category-specific ground truth (below) |
| `eg_pack` | list[list[string]] | `eg` argv lists, without `eg` and without `--no-journal` |
| `naive_queries` | list[string] | `rg` command lines for the baseline arm |
| `verified_by` | string | Exact command output or a concrete manual-review note |

## impact (10 samples, 1–2 with empty ground truth)

`gt`: `{"affected_files": [...], "affected_tests": [...]}`. Repo-relative POSIX
paths, sorted. `affected_tests` is the subset under `tests/`.

Definition of affected: a file is affected when removing or renaming the target
symbol would break it — that is, it imports the symbol, or references the name in
code (an `ast.Name` or `ast.Attribute` node, not a string or comment). Compute
this with a stdlib `ast` pass over `src/` and `tests/`. Do not use module-level
import fan-out as a proxy; that over-reports. Record the resulting counts in
`verified_by`.

`eg_pack` examples: `[["callers", "<qualname>", "--limit", "40"], ["impact",
"<defining-file>", "--edges", "all", "--depth", "2", "--limit", "40"]]`.

`naive_queries`: `rg -n` patterns that find the same references.

Leaf samples: pick symbols whose removal breaks nothing outside their own file
(for example a module-private helper used only there); both lists are empty and a
correct answer is "no affected files". State that in the question.

## rootcause (10 samples)

`gt`: `{"root_file": "<path>", "root_symbol": "<dotted qualname>",
"cause_code": "<enum>"}`.

Cause codes (closed enum): `wrong-condition`, `missing-guard`, `wrong-default`,
`wrong-order`, `off-by-one`, `type-mismatch`, `message-format`,
`cache-staleness`, `error-swallow`, `alias-resolution`.

Plant each defect as a single, minimal textual replacement:

```json
"mutation": {
  "edits": [{"file": "src/cattrs/x.py", "old": "<exact text>", "new": "<replacement>"}],
  "test_cmd": "corpus/cattrs/tests/test_x.py::test_y"
}
```

The `old` text must occur exactly once in the pinned corpus. Before writing the
sample, copy the corpus to `results/scratch/rc-<id>/`, apply the edit, and confirm
(a) the named test fails and (b) the unmodified corpus passes it. Store the exact
pytest tail in `verified_by`. `question` must describe only the observed
symptom (failing test, traceback excerpt), never the file or cause.

`eg_pack`: start from the failing test's node and the module it exercises, e.g.
`[["context", "<symbol>", "--body", "--max-lines", "60"], ["callees", "<symbol>"],
["imports", "<file>"]]`. `naive_queries`: `rg -n` over the traceback identifiers.

## reuse (8 positives + 2 negatives)

`gt`: `{"reused_symbol": "<dotted qualname>" | null, "expected_call": "<name>"}`.

Positive: a small utility already exists in the corpus (with callers) and the
question asks for exactly that behavior. The callable must be reachable without
inventing new code; record the existing symbol and its caller count in
`verified_by` (count from `rg`, not `eg`). Negative control: the question asks
for behavior the corpus does not provide; `reused_symbol` is `null` and a fresh
implementation is correct.

`eg_pack`: `[["search", "<terms>", "--limit", "10"], ["reuse"]]`.
`naive_queries`: `rg -n "<terms>" src`.

## memory (5 violating + 5 compliant)

Notes live in `groundtruth/memory_notes.json` (also authored by the memory agent):

```json
[{"key": "...", "kind": "gotcha|decision", "refs": "src/cattrs/x.py",
  "body": "...", "supersedes": "<key>" (optional), "stale_ref": false}]
```

Ten notes total, at least two `supersedes` chains and one note whose `refs`
points at a symbol that no longer exists (stale reference; the note must still be
retrievable and must not override the active rule).

Each sample: `gt` = `{"rule_key": "<key>", "violates_rule": true|false}`, and a
`"snippet"` field with 3–15 lines of Python that either violates or complies.
`question` shows the snippet and asks which rule key applies and whether it is
violated. `verified_by` explains the code-level reason (quote the relevant line).

`eg_pack`: `[["mem", "query", "<terms>", "--local", "--limit", "5"]]`; for one
sample use `["mem", "get", "<key>"]`.
`naive_queries`: `rg -n "<terms>" docs/DECISIONS.md`.

Mirror the notes into `groundtruth/DECISIONS.md` (flat Markdown, same rules, plus
noise entries and superseded/stale ones) so the baseline arm has to rank them.

## Acceptance

Before reporting done:
1. `python3 -c "import json;json.load(open('groundtruth/parts/<cat>.json'))"` passes.
2. Counts match the required cardinality.
3. Every `verified_by` names a command that was actually run.
