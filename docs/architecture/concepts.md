# Concepts

`eg` answers questions about code relationships from a local index. It does
not run your program, call a language server, or read a remote service. This
page explains the model behind every command, so a result is easier to
interpret and easier to question.

## The index, not the runtime

```mermaid
flowchart LR
    Src[Source Files] --> TS[Tree-sitter AST]
    TS --> Res{Static Resolver}
    Res -->|Unique target| Unamb[unambiguous edge]
    Res -->|Multiple targets| Amb["[ambiguous] candidates"]
    Res -->|Dynamic/external| Unres[unresolved count]
```

A build walks the repository, parses supported source files, and writes
`.engram/index.db`. Queries read that index. If source changes after a build, the
index is stale until you run `eg build` again. `eg` never rebuilds in the
background.

Supported source languages are Python, JavaScript, TypeScript/TSX, Rust, HTML/SVG, and CSS. Web markup and stylesheets contribute `element`, `selector`, and `style_var` symbols plus cross-language DOM/CSS edges; `.json` and Markdown stay outside the symbol table.
Source files larger than 1 MiB are skipped. The walk is Git-visible and
ignore-aware; generated files are tagged during the build.

## Files, symbols, and edges

A **symbol** is a definition: a module, class, function, method, trait, or
interface. Each symbol has a name and a qualified name (`qualname`). A method
is normally addressed as `Class.method`; the CLI resolves a bare name when it
is unique and exits `2` with candidates when it is not.

An **edge** records a static relationship between symbols:

| Kind | Meaning |
|---|---|
| `calls` | The source symbol contains a call site for the destination symbol |
| `imports` | The source file imports the destination module or symbol |
| `inherits` | A class or type inherits from, extends, or implements another |
| `type_ref` | A typed receiver or annotation references a class; used as a resolution hint |
| `contains` | Lexical parent relationship; internal to scoping, not a navigation surface |

An edge has a **confidence**:

- `EXTRACTED`: one destination was resolved from source.
- `AMBIGUOUS`: the source construct could refer to more than one candidate, or
  a star import prevents a unique target. The row is reported as a candidate,
  not as a proven call.

A call site with no resolvable destination is not an edge. It is counted in
`unresolved` and may appear in `eg unresolved`. Builtins and external library
calls are commonly unresolved; they are not evidence that the code is wrong.

## Pointers and output

Most navigation rows are **pointers**: `path:line`. Some rows append a detail:

```text
shop/service.py:9 shop.service.apply_discount
shop/models.py:20 [ambiguous] shop.models.DiscountedOrder.discount
```

- The first token is the source location.
- `[ambiguous]` means the edge is a candidate, not a proven call.
- The trailing text identifies the symbol or relationship.
- `showing N of M` means the display cap truncated the result; `M` is the
  indexed total, not proof that every row is reachable at runtime.
- A header such as `eg: 3 of 12 result files changed since build` means the
  displayed files changed on disk after the index was built. Rebuild before
  relying on those rows.

`eg context` prints a definition range (and optional bounded source lines via `--body`), a caller section, and a callee section. `eg impact`
groups rows by caller file by default; `--sites` lists each site, `--diff` maps uncommitted git hunks to affected callers and tests, and `--co-change` surfaces files historically edited together.

`--explain` is supported on `eg reuse` (appending detector and reason codes to each
candidate) and `eg mem query` (appending one causal `why:` line per shown
ranked note).

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Success with a result |
| `1` | Empty result, missing target, or missing index |
| `2` | Invalid usage or an ambiguous bare name |
| `3` | Corrupt index |
| `4` | Another build holds the lock |
| `5` | Schema version mismatch; rebuild with `eg build` |
| `6` | Internal or I/O error |
| `7` | Parse-error rate exceeded the build threshold |

Exit `1` is not proof that no relationship exists. It means the index has no
result for that query shape, or the target is absent. Check `unresolved`,
staleness, supported languages, and display limits before concluding absence.

## Trust contract

Navigation output is ground truth for the fields it returns: a pointer names an
indexed file and line, and the detail identifies the symbol or relationship the
index recorded. It is not a complete model of runtime behavior.

These surfaces are **candidates**, not proof:

- `arch` (`--focus drspaces`, `--focus slim`, `largest files`): ranked refactoring and crossing-hotspot candidates (`cycles` and `coupling` are deterministic static facts over the resolved graph); verify before splitting or deleting modules.
- `reuse`: structural duplication candidates; verify before merging or deleting.
- `unresolved`: locations where the static resolver failed; it does not prove
  that a call is external or dynamic.
- `mem query` / `mem get`: agent-authored project notes; verify anchored code
  before relying on them.

Source reads still gate edits and behavioral claims.

## Static boundaries

- Dynamic dispatch, reflection, untyped receivers, and external libraries can
  hide callers, callees, paths, and dependents.
- One index covers one repository. `eg` does not answer cross-repository
  questions or search by the meaning of arbitrary behavior descriptions.
- `eg search` covers indexed identifiers, paths, signatures, and extracted `doc_summary` comments (Python docstrings, Rust doc lines, TS/JS JSDoc), with optional/auto-fallback `--semantic` hybrid RRF when `search_vec` is populated (`eg build --embed`); it does not index full function bodies or arbitrary inline comments.
- An index can be stale. `eg` never rebuilds automatically, and `eg doctor`
  reports health rather than repairing behavior.
- A static result is a starting point for inspection. It is not a test result,
  a runtime trace, or a guarantee of complete coverage.

## Local data

The index, usage journal, and lock files live under `.engram/`. The journal records
command names, arguments, result counts, exit codes, and latency; it does not
record file contents. Pass `--no-journal` or set `ENGRAM_NO_JOURNAL=1` to disable it.
`eg` makes no network requests and installs no hooks or background processes.

## Theoretical Foundations & Agent Failure Modes

`eg` is architected as an empirical countermeasure to failure modes documented in AI agent research:

### 1. Exploration Collapse & The Historical Memory Paradox (RepoReuse)
In [RepoReuse](https://arxiv.org/abs/2609.35357) (*Ma et al., 2026*), empirical auditing of 3,000 multi-turn agent sessions revealed two structural breakdowns:
- **Exploration Gap vs. Execution Gap**: As task turns progress, an agent's repository exploration recall ($\text{recall}_{\text{repo}}$) collapses from 83.6% down to 35.4%. Even when agents inspect their own previous code ($\text{recall}_{\text{self}} \approx 99.6\%$), actual reuse ($\text{reuse}_{\text{self}}$) still declines from 83.9% to 69.1%, resulting in duplicate code in **50.8% of multi-turn task chains** by Turn 5.
- **The Historical Memory Paradox**: Feeding raw source code into prompts (**Source Memory**) severely exacerbates duplication: $C_{dup}$ reaches **70.7%** (and **94.7%** at Turn 5) because models copy-paste and alter code in-context rather than importing existing modules. In contrast, providing **Interface Memory** (signatures, types, and caller counts) lowers $C_{dup}$ to **46.7%** while doubling reuse.
- **Verification & Post-Solution Lag**: [Agent-as-a-Judge](https://arxiv.org/abs/2601.05111) (*Zhuge et al., 2026*) and [Termination Lag](https://arxiv.org/abs/2611.14960) (*2026*) show that reliable agent verification requires tool-executing AST checks and bounded post-patch scouting (`eg impact --diff`, `eg doctor`). [SWE-CI](https://arxiv.org/abs/2603.03823) (*Chen et al., 2026*) demonstrates that multi-iteration CI maintenance degrades without continuous architectural grounding.
- **`eg` Implementation**: `eg search` generates zero-body Concise Interface Cards ranked by caller centrality (`BM25 + log(1 + callers)`), solving the exploration gap without triggering the copy-paste paradox. Post-edit `eg reuse` guards against $C_{dup} \ge 80\%$ duplication across call graphs and [DECKARD](https://doi.org/10.1109/ICSE.2007.30)-style (`D_AST`) AST MinHash clones.

### 2. Zero-Token Memory & Provenance Citation Locks (Zero-Mem & Agent Zero Memory)
Traditional agent memory systems introduce latency and hallucination by placing LLMs on memory operations:
- **Zero-Token Memory Operations**: [Zero-Mem](https://arxiv.org/abs/2607.29377) (*Xiao et al., 2026*) proves that eliminating LLMs from memory indexing, retrieval, and conflict resolution cuts latency by 57.6% (0.22s/query), eliminates 100% of LLM token costs, and achieves superior benchmark accuracy compared to prompt-heavy memory.
- **Destructive Summarization**: [Zhou et al.](https://arxiv.org/abs/2606.24775) (2026) demonstrated across 12 memory systems that storing raw interaction records yields 2× higher retrieval accuracy than LLM-generated summaries (24.2 EM vs 8.5 EM on LoCoMo), and local deterministic maintenance is Pareto-optimal ($30\text{--}40\times$ faster than global LLM graph rebuilding).
- **Citation-Locked Provenance**: [Agent Zero Memory](https://arxiv.org/abs/2608.29606) (*Wu & Zhu, 2026*) establishes that memory hallucination can only be eliminated when notes carry immutable provenance triples $\pi(x) = \langle \text{source}, \text{timestamp}, \text{raw evidence pointer} \rangle$ verified by citation locks.
- **`eg` Implementation**: `eg mem` executes all operations with **0 LLM tokens** in sub-millisecond SQLite time. Notes are anchored directly to AST definitions via `--refs`. `eg mem query` and `eg context` automatically verify anchors against the live AST index, badging broken or modified anchors with `[stale-ref]` alerts.

### 3. Graph-Guided Fault Localization & Architectural Network Analysis
Research on repository-level coding agents shows that flat lexical search misses structural dependencies and multi-hop relationships:
- **Heterogeneous Code Graphs & k-Hop Retrieval**: [LocAgent](https://arxiv.org/abs/2503.09089) (*Chen et al., ACL 2025*) models repositories as directed heterogeneous graphs (`calls`, `imports`, `inherits`, `contains`), reaching `92.7%` file-level fault localization. [RepoGraph](https://arxiv.org/abs/2410.14684) (*Ouyang et al., ICLR 2025*) pairs line-level Tree-sitter AST graphs with k-hop ego-graph retrieval for LLM agents.
- **Hybrid Retrieval & Matryoshka Prefiltering**: `eg search --semantic` combines FTS5 BM25, dense cosine over truncated `128d` `f16` [Matryoshka Representation Learning](https://arxiv.org/abs/2205.13147) (*Kusupati et al., NeurIPS 2022*) vectors (`search_vec`), and caller/PageRank priors via [Reciprocal Rank Fusion (RRF)](https://doi.org/10.1145/1571941.1572114) (*Cormack et al., SIGIR 2009*).
- **Hub Damping & Structural Health**: [Adamic-Adar](https://doi.org/10.1016/S0378-8733(03)00009-1) (*Adamic & Adar, 2003*) damps high-degree utility hubs via `1 / ln(1 + deg(u))`. Classical static network metrics — Tarjan SCC + greedy Feedback Arc Set ([Tarjan, 1972](https://doi.org/10.1137/0201010); [Eades et al., 1993](https://doi.org/10.1016/0020-0190(93)90079-O)), Robert C. Martin coupling (`Ca`, `Ce`, `I`, *Martin, 2003*), [Personalized PageRank](https://doi.org/10.1145/511446.511513) (*Page et al., 1999*; *Haveliwala, WWW 2002*), and Design Rule Spaces ([DRSpaces](https://doi.org/10.1145/2568225.2568295), *Xiao et al., ICSE 2014*) — surface cycles, unstable dependencies, and co-evolving crossing hotspots.
- **`eg` Implementation**: `src/query/graph_csr.rs` contracts the repository into a shared CSR graph. `eg symbols --ranked --seed` runs BM25-seeded Personalized PageRank with `Class/Struct <-> Method` containment and convex git `co_changes` (`beta = 0.25`). `eg context --hops 2` ranks 2-hop heterogeneous bridges with Adamic-Adar damping. `eg arch` combines contracted SCC + FAS break sites, Martin coupling, `churn`-backed crossing hotspots, `largest files`, and structural slimming candidates.

## Where to go next

- [CLI reference](../reference/cli-reference.md): command syntax, options, and output shapes.
- [Usage guide](../guides/usage.md): workflow choices and fallback steps.
- [Agent integration](../guides/agent-integration.md): MCP, skill routing, and the trust contract.
- [Evaluation](../benchmarks/evaluation.md): reported measurements and their limits.
- [Public benchmark](../../bench/README.md): a reproducible pointer regression corpus.
