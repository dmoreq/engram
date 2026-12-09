-- eg memory schema (user_version 5) — the project-memory store `.engram/memory.db`
-- (companion design: docs/architecture/memory-store.md). Separate
-- file from index.db on purpose: memory is primary data, the index is derived.
-- The binary gates this store strictly on MEMORY_SCHEMA_VERSION: any
-- PRAGMA user_version != MEMORY_SCHEMA_VERSION exits 5 (reset `.engram/memory.db`
-- or restore from `eg mem export`).
-- (src/db/memory_store.rs stamps PRAGMA user_version; this file declares no PRAGMA).

CREATE TABLE memories(
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL,              -- caller-chosen stable identity, <= 200 chars, no control chars
    rev INTEGER NOT NULL,           -- 1-based; new rev = old rev + 1 under one transaction
    kind TEXT NOT NULL,             -- closed set: decision | gotcha | fact | task | procedure
    scope TEXT NOT NULL DEFAULT 'durable',   -- durable | session
    session TEXT NOT NULL DEFAULT '',        -- ENGRAM_SESSION attribution (env, trimmed/capped 64)
    body TEXT NOT NULL,             -- agent-authored prose, hard cap 8192 bytes
    tags TEXT NOT NULL DEFAULT '',  -- whitespace-separated lowercase tokens, <= 16 tags x 32 chars
    refs TEXT NOT NULL DEFAULT '',  -- whitespace-separated qualnames / repo paths, <= 16 x 256 chars
    content_hash INTEGER NOT NULL,  -- FNV-1a 64 over (kind, body, tags, refs, scope) — idempotent replay
    source TEXT NOT NULL,           -- cli | mcp
    created_at INTEGER NOT NULL,    -- unix seconds
    anchored_at INTEGER NOT NULL DEFAULT 0, -- unix secs of the last verify; 0 = never (readers fall back to created_at)
    expires_at INTEGER NOT NULL DEFAULT 0,   -- 0 = never; session rows carry the TTL deadline
    superseded_by INTEGER,          -- id of the replacing rev; NULL = current row
    superseded_at INTEGER NOT NULL DEFAULT 0 -- unix secs when superseded; 0 = current; the gc retention clock
);

CREATE UNIQUE INDEX memories_key_rev ON memories(key, rev);
CREATE INDEX memories_current ON memories(key, rev DESC) WHERE superseded_by IS NULL;
CREATE INDEX memories_expiry ON memories(expires_at) WHERE expires_at > 0;
CREATE INDEX memories_created ON memories(created_at);
CREATE INDEX memories_superseded ON memories(superseded_at) WHERE superseded_by IS NOT NULL;
CREATE INDEX IF NOT EXISTS memories_active_refs ON memories(kind, created_at DESC) WHERE superseded_by IS NULL AND refs != '';

CREATE VIRTUAL TABLE memories_fts USING fts5(text, tokenize='unicode61 remove_diacritics 2');
-- Single Unicode FTS5 index: rowid = memories.id; text = mem_fts_text(key, tags, body).
-- The SQLite tokenizer folds Vietnamese tones; mem_tokens maps đ -> d.
