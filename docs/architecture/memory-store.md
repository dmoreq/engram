# Architecture: Memory Store

Project memory persists agent-authored notes — decisions, gotchas, facts,
procedures, and contrastive directives — across index rebuilds and across sessions.
Grounded in research from Zero-Mem ([arXiv:2607.29377](https://arxiv.org/abs/2607.29377)),
Agent Zero Memory ([arXiv:2608.29606](https://arxiv.org/abs/2608.29606)), and
Agent-Native Memory Systems ([arXiv:2606.24775](https://arxiv.org/abs/2606.24775)),
`eg` operationalizes memory with **zero LLM tokens**, FNV-1a 64 Citation-Lock
provenance anchors, and sub-millisecond SQLite performance.

This page describes the storage shape, the retrieval scoring, the reference-currency
model, directive delivery, and the confinement rules.

```mermaid
erDiagram
    memories {
        int id PK
        string key UK
        int rev
        string kind
        int content_hash
        string refs
        int created_at
        int updated_at
        int anchored_at
    }
    memory_refs {
        int memory_id FK
        string ref_raw
        string file_path
        string symbol_name
        int anchor_hash
    }
    memories ||--o{ memory_refs : "anchored by"
    memories ||--|| memories_fts : "indexed by FTS5"
```

```mermaid
sequenceDiagram
    participant Agent
    participant Mem as memory.db
    participant Idx as index.db

    Agent->>Mem: eg mem write k --refs "src/walk.rs#read_bounded"
    Mem->>Idx: compute FNV-1a 64 anchor_hash
    Mem-->>Agent: stored (1 row per key, rev=N)
    Agent->>Mem: eg mem query "read bounded"
    Mem->>Idx: compare live anchor_hash vs memory_refs
    alt ref missing or hash changed
        Idx-->>Mem: broken or modified anchor
        Mem-->>Agent: note + [stale-ref] alert
    else anchor intact
        Idx-->>Mem: anchor valid
        Mem-->>Agent: ranked note
    end
```

## Data Management Model & Two Stores

```mermaid
stateDiagram-v2
    [*] --> Active: eg mem write
    Active --> Active: content changed -> rev + 1 in place
    Active --> Active: eg mem touch -> refresh anchored_at
    Active --> StaleRef: AST ref changed or missing
    Active --> [*]: eg mem delete
```

```mermaid
flowchart LR
    Q[eg mem query] --> L["Saturating BM25<br/>w=0.50, |bm25|/(|bm25|+4)"]
    Q --> R["Ref Coverage<br/>w=0.30"]
    Q --> T["Recency Decay<br/>w=0.20, 14d half-life"]
    L & R & T --> F["Fusion + Local Prior (+0.12) + Broken Penalty (-0.15)"]
```

Under the formal agent-native memory system framework $\mathcal{M}_{sys} = \langle \mathcal{R}, \mathcal{S}, \mathcal{Q}, \mathcal{U} \rangle$ ([arXiv:2606.24775](https://arxiv.org/abs/2606.24775)), `eg` implements representation $\mathcal{R}$ as raw interaction notes, extraction $\mathcal{S}$ through caller-provided schemas, retrieval $\mathcal{Q}$ via saturating FTS5 BM25 + reference/recency ranking, and update $\mathcal{U}$ through 1-row-per-key in-place `rev + 1` updates:

| Store | Location | Scope |
|---|---|---|
| Local | `.engram/memory.db` | One repository's decisions, gotchas, facts, procedures, and directives |
| Global | `~/.engram/memory.db` | Cross-project conventions, directives, and developer profile |

`$ENGRAM_GLOBAL_DIR` overrides the global location.

Memory is **primary data**, unlike the index. It is never rebuilt from source
and is never reset by `eg doctor --invalidate`. Preserving raw human/agent notes
avoids the destructive information loss of write-time LLM summarization while
maintaining sub-2ms query latency.

## Schema (v7)

[`schema/memory.sql`](../../schema/memory.sql) defines `memories`, `memory_refs`,
`memory_embeddings`, and the `memories_fts` FTS5 virtual table:

- `memories`: 1 row per `key` (`key TEXT NOT NULL UNIQUE`, `<= 200` chars, no control characters).
  - `rev` — 1-based revision counter; updating a key with different content increments `rev = old rev + 1` in place under one transaction.
  - `kind` — closed set: `decision`, `gotcha`, `fact`, `procedure`, `directive`.
  - `session`, `source`, `created_at`, `updated_at`, `anchored_at` — `ENGRAM_SESSION` attribution, writer origin (`cli | mcp | import`), creation epoch, last content update epoch, and last verification epoch (`0` = unverified).
  - `body` — prose, capped at 8192 bytes; secrets are rejected at the trust boundary.
  - `tags`, `refs` — bounded token lists (`<= 16` items each; tags `<= 32` chars, refs `<= 256` chars).
  - `content_hash` — FNV-1a 64 over `(kind, body, tags, refs)`, so an identical replay is an idempotent no-op instead of a revision bump.
- `memory_refs`: normalized per-reference provenance rows `(memory_id, ref_raw, file_path, symbol_name, anchor_hash)` with `ON DELETE CASCADE`, indexed on `file_path` and `symbol_name`.
- `memories_fts` — `unicode61 remove_diacritics 2` FTS5 over `mem_fts_text(key, tags, body)`, so Vietnamese tones fold and `đ` maps to `d`.
- `memory_embeddings` — optional dense vector `(memory_id, model_stamp, content_hash, dim, vec)` populated automatically on `eg mem write` / `eg mem import` when `--features judge` and a local model registry are available.

`refs` stay out of the FTS text; the reference signal covers them separately.

`PRAGMA user_version` is strictly gated against `MEMORY_SCHEMA_VERSION = 7`:
only `user_version == 7` opens (after `user_version == 0` initializes
`schema/memory.sql` on write open). Any other version exits `5` with restore
or reset guidance (`eg mem export` / remove `.engram/memory.db`).

Secondary indexes live in the same file (not in `schema/indexes.sql`): memory
writes are single-row transactions with no bulk-insert phase to post-index.

## Retrieval & Ranking

Grounded in [Zero-Mem](https://arxiv.org/abs/2607.29377), `eg mem query` consumes **0 LLM tokens**. Candidate notes are admitted when `lex_raw.is_some() || ref_cov > 0.0 || graph_boost > 0.0 || sem_cos >= SEM_ADMIT_FLOOR` (`0.42`) and scored across local and global stores using saturating cross-store fusion in `memory::rank::fuse`:

| Signal | Weight / Adjustment | Formula / Meaning |
|---|---|---|
| Lexical | `0.50` | Saturating FTS5 BM25: `|bm25| / (|bm25| + 4.0)` over `key`, `tags`, and `body` |
| Reference | `0.30` | Token overlap (`ref_cov`) between `--ref` / query terms and `refs` |
| Recency | `0.20` | 14-day half-life decay: `1.0 / (1.0 + age_days / 14.0)` |
| Semantic cosine | `0.35` (`W_SEM`) | Dense cosine over `memory_embeddings` (`SEM_ADMIT_FLOOR = 0.42`, fused when `--features judge` + registry are active; gracefully omitted otherwise) |
| Graph association | `<= 0.20` | 1-hop `index.db` neighbor boost (`0.20` `calls`, `0.16` `inherits`, `0.12` `imports`, `0.16 * prob` `co_changes`) |
| Local prior | `+0.12` | Added to local repository notes so project context outranks global notes at equal relevance |
| Broken penalty | `-0.15` | Applied to local notes whose `memory_refs` resolve as `[broken-ref]` |

Ties break deterministically on `score`, local-before-global, `updated_at DESC`,
and `key ASC`. `eg mem query` with no terms (or `--all`) lists notes by
`updated_at DESC, key ASC`.

By default `eg mem query` searches both local and global stores (local keys shadow
colliding global keys); `--local` restricts to `.engram/memory.db` and
`--global` restricts to `~/.engram/memory.db`.

## Reference Currency & Citation Locks

Implementing the **Citation-Lock** and provenance model of [Agent Zero Memory](https://arxiv.org/abs/2608.29606), local notes anchor to exact codebase entities through `--refs` in `memory_refs` using an FNV-1a 64 `anchor_hash` computed at write time:

- `file#Symbol` — hashes the symbol's line range `(line_start..=line_end)` in `index.db`.
- `file:start-end` — hashes the specified line range in the file on disk.
- `file` — hashes the bounded file contents (or reads `files.content_hash` from `index.db`).

At query time, `memory_refs` anchors are verified against `.engram/index.db` and disk:

- `[stale-ref] [broken-ref]` — referenced file or symbol no longer exists.
- `[stale-ref] [modified-ref]` — live `anchor_hash` differs from stored `anchor_hash`; re-auditing required.
- `eg mem touch <key>` refreshes `anchored_at` without incrementing `rev` once
  the reader has re-audited the anchor.

## Pillar 0: Contrastive Directives & 3-Channel Push

User corrections and lasting preferences are stored with `--kind directive` using
`DO: ...` / `AVOID: ...` lines and tagged with `always` or domain facets
(`report`, `design`, `ui`, `code`, `test`, `benchmark`, `schema`, `docs`, `git`).
Directives are delivered across three channels:

1. **Channel 1 (`mem query`)**: Pinned matching directives (`always` or domain-matched from query terms) are appended under a `768`-byte default budget, preserving `exit 0` on domain-only hits even when FTS/ref search returns 0 notes.
2. **Channel 2 (MCP session-first delivery)**: The first qualifying MCP call in a session surfaces matching directives inline once.
3. **Channel 3 (Bidirectional Graph <-> Memory <-> Reuse Surfacing)**: `eg context`, `eg callers`, `eg impact`, `eg impact --diff`, and `eg symbols --ranked` query `memory_refs` for targeted files/symbols (up to `2` direct 0-hop notes) plus up to `5` highest-PageRank 1-hop `calls` neighbors (`(via callee/caller ...)`), capping at `3` valid non-broken `gotcha`/`decision` notes. `eg reuse` also appends up to `2` valid anchored `decision`/`directive` notes (`decisions (N):`) for surfaced candidates.

## Lifecycle & Adaptive Output Budget

- **Write** — insert or update the single row for `key` in `memories`, refresh `memory_refs` and `memories_fts`, and commit in one transaction. Identical `content_hash` is a no-op; changed content increments `rev + 1` in place.
- **Touch** — `eg mem touch <key>` refreshes `anchored_at` without creating a new revision.
- **Get / Delete** — `eg mem get <key>` fetches the note and its `rev` count; `eg mem delete <key>` hard-deletes the row and cascades to `memory_refs` and `memories_fts`.
- **Query & Adaptive `--max-bytes` Overflow** — `eg mem query --max-bytes <N>` (clamped `128..=32768`) renders full notes while they fit in the byte budget; remaining notes that exceed the full-note budget fall back to compact single-line `+ ` overflow cards (or directive cards) before truncating with `[budget capped: N of M notes]`. `--compact` renders all rows as compact single-line cards.
- **Export / Import** — `eg mem export` writes JSONL to stdout (and the untrusted-data caveat to stderr). `eg mem import <path>` restores a JSONL export (or `-` for stdin) in one transaction with `source=import`; conflicting keys are skipped (exiting `2` when `imported == 0 && conflicts > 0`) unless `--force` increments `rev + 1`.

## Concurrency and failure classes

Writes use one immediate transaction with a 5-second busy timeout. A writer
that loses the lock exits `4` (`memory write in progress — retry`) rather than
reporting a unique-key violation. Corruption maps to exit `3` with a restore
hint, and schema skew maps to exit `5`.

## Confinement and provenance

Writes are confined to `.engram/` and `~/.engram/`. Symlinked store paths are
refused, the global directory is created `0700`, and `memory.db` plus
`usage.log` are `0600` on Unix. A repository that commits `.engram/` to Git is
rejected with exit `2` (`eg: security: ...`): a tracked store would let a
repository inject attacker-authored notes into every agent that reads it.

## Related

- [Code index architecture](code-index.md)
- [Usage: project memory](../guides/usage.md#project-memory)
- [Agent integration](../guides/agent-integration.md)
