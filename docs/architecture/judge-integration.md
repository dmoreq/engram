# Architecture: Semantic Judge Integration (`eg-judge`)

`engram` delegates gray-zone code similarity and on-demand symbol embedding (`eg reuse --deep`) to a local `eg-judge` binary over newline-delimited JSON-RPC (`eg-judge serve`). All inference stays 100% offline with zero network calls and zero writes outside `.engram/`.

---

## Anti-Reinvention & Deterministic Veto Sequence

```mermaid
sequenceDiagram
    participant Reuse as eg reuse --deep
    participant Cache as .engram/judge-cache.jsonl
    participant Pipe as ServeProcess (eg-judge serve)
    participant Veto as veto::is_single_site_veto

    Reuse->>Cache: lookup (model_stamp, text_a, text_b)
    alt cache miss
        Reuse->>Pipe: NDJSON {"text_a","text_b"}
        Pipe-->>Reuse: {"decision","similarity","latency_ms"}
        Reuse->>Cache: append cached verdict
    end
    Reuse->>Veto: check 1..=3 operator/literal/negation edits
    alt single-site behavioral difference
        Veto-->>Reuse: distinct (vetoed)
    else semantic clone confirmed
        Veto-->>Reuse: surface candidate
    end
```

---

## `ServeProcess` Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Cold: JudgeSession::new
    Cold --> Warm: ServeProcess::spawn + first verdict
    Warm --> Warm: request() within timeout
    Warm --> DesyncOrTimeout: unsolicited stdout / deadline
    DesyncOrTimeout --> ForceKill: close channel + kill_group
    ForceKill --> Respawn: retry once
    Respawn --> Warm: healthy
    Respawn --> Failed: double death degrades gracefully
    Warm --> [*]: EOF clean shutdown
```

---

## Contracts

| Property | Contract |
|---|---|
| Transport | Persistent NDJSON stdio pipe (`256 KiB` line cap, `20 s` cold / `5 s` warm deadline) |
| Cache | `.engram/judge-cache.jsonl` keyed by `model_stamp` + normalized source texts |
| D5 Prefilter | `f16` cosine over lazily populated `symbol_embeddings` (`SCHEMA_VERSION = 18`), `TOP_K_VERIFY = 6`, `PREFILTER_MARGIN = 0.02` |
| Graceful Degradation | Missing binary, missing registry, timeout, or double respawn failure logs `eg: judge unavailable:` and preserves static D1–D4, D_AST, and YAGNI results |
| MCP Background Worker (`bg_embed`) | Runs in-process inside `eg mcp` ONLY for the main git repository (`is_main_git_repo`), streaming missing embeddings in 32-symbol batches under `BuildLock` + `BUILT_AT` snapshot guard; linked git worktrees stay on pure-Rust Layer 1 unless `--deep` is requested |

---

## Background Embedding & Diff-Scoped Reuse

- **`bg_embed` Main-Repo Scope**: Inside `eg mcp`, the background embedding worker (`bg_embed`) executes in-process ONLY when the target root is the main git repository (`is_main_git_repo`). Linked git worktrees skip background embedding and stay on pure-Rust Layer 1 (`D1–D4`, `D_AST`, `YAGNI-*`) unless a caller explicitly requests `--deep`.
- **Diff-Scoped `eg reuse`**: `eg reuse` executes diff-scoped YAGNI (`YAGNI-ORPHAN`, `YAGNI-SINGLE-IMPL`) alongside structural Layer 1 checks automatically whether `paths` are omitted (git-diff mode) or scoped to edited files.
