# Architecture: Memory Store

Project memory persists agent-authored notes — decisions, gotchas, facts, and
tasks — across index rebuilds and across sessions. Grounded in research from
Zero-Mem ([arXiv:2607.29377](https://arxiv.org/abs/2607.29377)), Agent Zero Memory
([arXiv:2608.29606](https://arxiv.org/abs/2608.29606)), and Agent-Native Memory Systems
([arXiv:2606.24775](https://arxiv.org/abs/2606.24775)), `eg` operationalizes memory
with **zero LLM tokens**, immutable AST provenance anchors, and sub-millisecond
SQLite performance.

This page describes the storage shape, the retrieval scoring, the reference-currency
model, and the confinement rules.

```mermaid
erDiagram
    memories {
        int id PK
        string key
        int rev
        string kind
        string scope
        string content_hash
        string refs
        int is_current
    }
    memories ||--|| memories_fts : "indexed by FTS5"
```

```mermaid
sequenceDiagram
    participant Agent
    participant Mem as memory.db
    participant Idx as index.db

    Agent->>Mem: eg mem write k --refs "src/walk.rs#read_bounded"
    Mem-->>Agent: stored (is_current=1, rev=N)
    Agent->>Mem: eg mem query "read bounded"
    Mem->>Idx: verify AST refs exist & unchanged
    alt ref missing or modified
        Idx-->>Mem: stale anchor
        Mem-->>Agent: note + [stale-ref] alert
    else ref intact
        Idx-->>Mem: anchor valid
        Mem-->>Agent: ranked note
    end
```

## Data Management Model & Two Stores

```mermaid
stateDiagram-v2
    [*] --> Active: eg mem write
    Active --> Active: --touch (refresh created_at/TTL)
    Active --> Superseded: --supersedes key
    Active --> StaleRef: AST ref changed/missing
    Superseded --> Pruned: eg mem gc
```

```mermaid
flowchart LR
    Q[eg mem query] --> L[SQLite FTS5 BM25<br/>w=0.50]
    Q --> R[AST Ref Overlap<br/>w=0.30]
    Q --> T[Recency Decay<br/>w=0.20]
    L & R & T --> F[Rank Fusion + Citation Lock Check]
```

Under the formal agent-native memory system framework $\mathcal{M}_{sys} = \langle \mathcal{R}, \mathcal{S}, \mathcal{Q}, \mathcal{U} \rangle$ ([arXiv:2606.24775](https://arxiv.org/abs/2606.24775)), `eg` implements representation $\mathcal{R}$ as raw interaction notes, extraction $\mathcal{S}$ through caller-provided schemas, retrieval $\mathcal{Q}$ via FTS5 BM25 + reference/recency ranking, and update $\mathcal{U}$ through content-hashed revision chains and TTL-based GC:

| Store | Location | Scope |
|---|---|---|
| Local | `.engram/memory.db` | One repository's decisions, gotchas, and procedures |
| Global | `~/.engram/memory.db` | Cross-project conventions and developer profile |

`$ENGRAM_GLOBAL_DIR` overrides the global location.

Memory is **primary data**, unlike the index. It is never rebuilt from source
and is never reset by `eg doctor --invalidate`. As proven by Zhou et al. (2026),
preserving raw human/agent notes avoids the destructive information loss of write-time
LLM summarization while maintaining Pareto-optimal query latency (< 2ms).

## Schema

[`schema/memory.sql`](../../schema/memory.sql) defines one `memories` table and one
`memories_fts` FTS5 table:

- `key` — caller-chosen stable identity; a rewrite appends a revision.
- `rev` — 1-based revision, unique per key; the current row is the highest
  non-superseded revision.
- `kind` — closed set: `decision`, `gotcha`, `fact`, `task`, `procedure`.
- `scope` — `durable`, or `session` with a TTL deadline in `expires_at`.
- `session`, `source`, `created_at`, `anchored_at` — `ENGRAM_SESSION` attribution, writer origin (`cli | mcp | import`), creation epoch, and last verification epoch (`0` = unverified).
- `body` — prose, capped at 8192 bytes; secrets are rejected at the trust
  boundary.
- `tags`, `refs` — bounded token lists (16 items each) used by retrieval.
- `content_hash` — FNV-1a 64 over kind, body, tags, refs, and scope, so an
  identical replay is idempotent instead of a new revision.
- `superseded_by`, `superseded_at` — cross-key and same-key replacement chain (a non-null value marks a superseded revision until GC retention expires).
- `memories_fts` — `unicode61 remove_diacritics 2` FTS5 over Unicode tokens, so Vietnamese tones fold and `đ` maps to `d`.

`refs` stay out of the FTS text; the reference signal covers them separately.

`PRAGMA user_version` is strictly gated against `MEMORY_SCHEMA_VERSION = 5`:
only `user_version == 5` opens (after `user_version == 0` initializes
`schema/memory.sql` on write open). Any other version exits `5` with restore
or reset guidance (`eg mem export` / remove `.engram/memory.db`).

Secondary indexes live in the same file (not in `schema/indexes.sql`): memory
writes are single-row transactions with no bulk-insert phase to post-index.

## Retrieval & Ranking

Grounded in [Zero-Mem](https://arxiv.org/abs/2607.29377), `eg mem query` consumes **0 LLM tokens**. Candidate notes are retrieved via `memories_fts` (and reference-token matching when `--ref` is set) and ranked by fusing min-max normalized features:

| Signal | Weight | Meaning |
|---|---|---|
| Lexical | 0.50 | Inverted FTS5 BM25 rank over key, tags, and body tokens |
| Reference | 0.30 | Token overlap between `--ref` and the note's `refs` |
| Recency | 0.20 | Bounded decay `1 / (1 + age_days)` |

Ties break on score, then `created_at`, `key`, and `rev`, so identical inputs
produce an identical order. `eg mem query` with no terms lists current notes by
recency instead of ranking.

Without `--global` the search covers the local store and the global store;
`--global` restricts it to the global store.

## Reference Currency & Citation Locks

Implementing the **Citation-Lock** and provenance model of [Agent Zero Memory](https://arxiv.org/abs/2608.29606), notes anchor to exact codebase entities through `--refs`. Every anchor represents an immutable provenance triple $\pi(x) = \langle \text{source}, \text{timestamp}, \text{raw evidence pointer} \rangle$.

At query time, anchors are dynamically verified against `.engram/index.db`:

- `[stale-ref]` — the anchor was modified or deleted after note creation.
- `[modified-ref]` — symbol modified at a later timestamp; re-auditing required.
- `[broken-ref]` — symbol no longer exists in the AST index.
- `eg mem touch <key>` refreshes the timestamp without creating a revision once
  the reader has re-audited the anchor.

## Lifecycle

- **Write** — append a revision, update `memories_fts`, and commit in one
  transaction. `--touch` refreshes `created_at` (the last assertion date) and
  re-asserts the invocation's TTL (`expires_at`: explicit `--ttl` wins; a
  session note without `--ttl` gets the 7-day default) when the content hash
  matches; `anchored_at` is untouched on this path.
- **Touch** — `eg mem touch <key>` refreshes `anchored_at` (the last
  verification date) after the reader re-audits the anchor, without a revision.
  Dead keys (superseded or expired) are unreachable by `mem touch` and `mem write --touch`;
  re-writing a dead key appends a revision instead of
  reporting a duplicate.
- **Supersede** — `--supersedes <key>` marks the older key's current row and
  records the replacement without deleting history.
- **GC** — `eg mem gc` purges expired session notes and superseded revisions
  older than the 30-day retention window, including `memories_fts` rows.
- **Query & Budget** — `eg mem query --max-bytes <N>` (clamped `128..=32768`) truncates rendered notes at note boundaries with `[budget capped: N of M notes]`.
- **Export** — `eg mem export` writes JSONL for the current notes using the
  expiry-filtered current-row query.
- **Import** — `eg mem import <path>` restores a JSONL export (or stdin, `-`) in
  one transaction. Imported rows carry `source=import`. A key whose local
  content differs is skipped (exits `2` when `imported == 0 && conflicts > 0`; mixed batches exit `0` with a stderr warning) unless `--force` opens a new revision.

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
- [Usage: project memory](../usage.md#project-memory)
- [Agent integration](../agent-integration.md)
