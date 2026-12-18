# Architecture: Semantic Judge Integration

`engram` embeds `engram-judge-core` unconditionally (pure-Rust `f16` math, `syntax`, `veto`, `languages`) and links `engram-judge` in-process behind `--features judge` (default in `scripts/install.sh`). There is no `eg-judge serve` subprocess or IPC pipe. All inference stays 100% offline with zero network calls and zero writes outside `.engram/`.

---

## Anti-Reinvention & Deterministic Veto Sequence

```mermaid
sequenceDiagram
    participant Reuse as eg reuse --deep
    participant Cache as .engram/judge-cache.jsonl
    participant Engine as engram_judge::JudgeEngine
    participant Veto as engram_judge_core::veto

    Reuse->>Cache: lookup (model_stamp, text_a, text_b)
    alt cache miss
        Reuse->>Engine: score_precomputed / evaluate_pair
        Engine-->>Reuse: {decision, similarity, latency_ms}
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

## In-Process `JudgeSession` Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Cold: JudgeSession::new(Registry)
    Cold --> Loaded: JudgeEngine::load(lang)
    Loaded --> Loaded: embed / score_precomputed / evaluate_pair
    Loaded --> Cold: reap_loaded() after idle TTL (120 s)
    Loaded --> [*]: process exit
```

---

## Contracts

| Property | Contract |
|---|---|
| Feature Split | `engram-judge-core` is always linked (veto, syntax, `f16` dot/truncate); `engram-judge` (`candle` + `tokenizers`) is gated behind `--features judge` |
| Cache | `.engram/judge-cache.jsonl` keyed by `model_stamp` + normalized source texts |
| D5 Prefilter & Precomputed Scoring | `f16` cosine over `symbol_embeddings` (`SCHEMA_VERSION = 23`, with [Matryoshka](https://arxiv.org/abs/2205.13147) `128d` `f16` `search_vec`), `TOP_K_VERIFY = 6`, `PREFILTER_MARGIN = 0.02`; `score_precomputed` avoids re-embedding `target_vec` |
| Full vs Lazy Embedding | `eg build --embed` populates all missing symbol embeddings; `eg reuse --deep` lazily embeds up to `MAX_CLI_LAZY_EMBED = 64` symbols per CLI call |
| Graceful Degradation | `--no-default-features` or missing `$EG_ENGRAM_MODELS/index.json` degrades to static D1–D4, D_AST, YAGNI, and lexical BM25 |
| MCP Background Worker (`bg_embed`) | Runs in-process inside `eg mcp` ONLY for the main git repository (`is_main_git_repo`), streaming missing embeddings in 32-symbol batches under `BuildLock` + `BUILT_AT` snapshot guard and reaping idle weights (`reap_loaded()`) |
