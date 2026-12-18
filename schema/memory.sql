-- eg memory schema (user_version 7) — the project-memory store `.engram/memory.db`
-- (companion design: docs/architecture/memory-store.md). Separate
-- file from index.db on purpose: memory is primary data, the index is derived.
-- The binary gates this store strictly on MEMORY_SCHEMA_VERSION: any
-- PRAGMA user_version != MEMORY_SCHEMA_VERSION exits 5 (reset `.engram/memory.db`
-- or restore from `eg mem export`).
-- (src/db/memory_store.rs stamps PRAGMA user_version; this file declares no PRAGMA).

CREATE TABLE memories(
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,              -- caller-chosen stable identity, <= 200 chars, no control chars
    rev INTEGER NOT NULL,                  -- 1-based; new rev = old rev + 1 under one transaction
    kind TEXT NOT NULL,                    -- closed set: decision | gotcha | fact | procedure | directive
    session TEXT NOT NULL DEFAULT '',      -- ENGRAM_SESSION attribution (env, trimmed/capped 64)
    body TEXT NOT NULL,                    -- agent-authored prose, hard cap 8192 bytes
    tags TEXT NOT NULL DEFAULT '',         -- whitespace-separated lowercase tokens, <= 16 tags x 32 chars
    refs TEXT NOT NULL DEFAULT '',         -- whitespace-separated qualnames / repo paths, <= 16 x 256 chars
    content_hash INTEGER NOT NULL,         -- FNV-1a 64 over (kind, body, tags, refs) — idempotent replay
    source TEXT NOT NULL,                  -- cli | mcp
    created_at INTEGER NOT NULL,           -- unix seconds
    updated_at INTEGER NOT NULL,           -- unix seconds
    anchored_at INTEGER NOT NULL DEFAULT 0 -- unix secs of the last verify; 0 = never (readers fall back to updated_at/created_at)
);

CREATE TABLE memory_refs(
    memory_id INTEGER NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    ref_raw TEXT NOT NULL,
    file_path TEXT NOT NULL DEFAULT '',
    symbol_name TEXT NOT NULL DEFAULT '',
    anchor_hash INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (memory_id, ref_raw)
);

CREATE INDEX memories_updated ON memories(updated_at DESC, key ASC);
CREATE INDEX memories_kind ON memories(kind, updated_at DESC, key ASC);
CREATE INDEX memory_refs_file ON memory_refs(file_path) WHERE file_path != '';
CREATE INDEX memory_refs_symbol ON memory_refs(symbol_name) WHERE symbol_name != '';

CREATE VIRTUAL TABLE memories_fts USING fts5(text, tokenize='unicode61 remove_diacritics 2');
-- Single Unicode FTS5 index: rowid = memories.id; text = mem_fts_text(key, tags, body).
-- The SQLite tokenizer folds Vietnamese tones; mem_tokens maps đ -> d.

CREATE TABLE memory_embeddings(
    memory_id INTEGER PRIMARY KEY REFERENCES memories(id) ON DELETE CASCADE,
    model_stamp TEXT NOT NULL,
    content_hash INTEGER NOT NULL,
    dim INTEGER NOT NULL,
    vec BLOB NOT NULL
);
