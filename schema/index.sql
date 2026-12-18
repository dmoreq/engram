-- eg schema v23 — code index, FTS5 symbols, churn/test flags, cyclomatic complexity, public visibility flags, and opt-in `symbol_embeddings`.
-- The binary opens a DB only when PRAGMA user_version equals its own
-- compiled schema version; older AND newer both exit 5. The DB is never
-- migrated in place.
-- Tables and the FTS table live here; secondary indexes live in
-- schema/indexes.sql and are created after the bulk insert of a fresh build
-- (the final schema is unchanged).
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT);
-- meta rows: eg_version, grammar_version, built_at, source_rev, co_change_head,
-- file_count, symbol_count, edge_count, parse_error_count, unresolved_callee_count
CREATE TABLE files(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    -- Nanosecond-precision stat mtime (fast-path and staleness key).
    mtime INTEGER NOT NULL,
    content_hash INTEGER NOT NULL,
    parse_status TEXT NOT NULL,
    error_nodes INTEGER NOT NULL,
    -- Unresolved-callee count for this file (authoritative per-file split of
    -- the meta unresolved_callee_count total; stable across incremental builds).
    unresolved INTEGER NOT NULL DEFAULT 0,
    -- Test file classification (v22): 1 when path is test-shaped or 100% of
    -- non-module symbols are test items.
    is_test INTEGER NOT NULL DEFAULT 0,
    -- Commit touch count in the git co-change window (v22).
    churn INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE symbols(
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    qualname TEXT NOT NULL,
    file_id INTEGER NOT NULL REFERENCES files(id),
    file_path TEXT NOT NULL DEFAULT '',
    line_start INTEGER NOT NULL,
    line_end INTEGER NOT NULL,
    -- One-line signature (Amendments 12a and 18): declaration header with
    -- line-wrapped parameters, whitespace collapsed, hard cap 160 chars.
    -- Empty for module symbols. No bodies.
    signature TEXT NOT NULL DEFAULT '',
    -- Bounded first-sentence doc summary (v15): Python docstring, attached
    -- Rust doc lines, or leading JSDoc. Whitespace-collapsed, cap 160 chars.
    -- Feeds symbols_fts so conceptual queries reach prose-named symbols.
    doc_summary TEXT NOT NULL DEFAULT '',
    -- Test classification (v8): 1 when the symbol came from a test path or
    -- test-shaped name, or sits under Rust #[test]/#[cfg(test)] or a TS
    -- describe/it callback. Classification happens once at extraction; the
    -- column is authoritative for anti-reinvention test filtering.
    is_test INTEGER NOT NULL DEFAULT 0,
    -- Resolved return-type class qualname (v11), empty when absent/unresolved.
    return_type TEXT NOT NULL DEFAULT '',
    -- Structural AST MinHash (16 x u32 LE, v17), empty when ast_nodes < 6.
    ast_minhash BLOB NOT NULL DEFAULT X'',
    -- Winnowed 6-statement body hashes (<= 16 x u64 LE, v17).
    stmt_hashes BLOB NOT NULL DEFAULT X'',
    -- Non-trivia AST node count (v17).
    ast_nodes INTEGER NOT NULL DEFAULT 0,
    -- Structural AST flags bitmask (v17+, v23 adds AST_FLAG_PUBLIC_VIS).
    ast_flags INTEGER NOT NULL DEFAULT 0,
    -- Precomputed static PageRank normalized by N (v19).
    pagerank REAL NOT NULL DEFAULT 0.0,
    -- Cyclomatic branching complexity (v22).
    cyclomatic INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE class_fields(
    file_id INTEGER NOT NULL REFERENCES files(id),
    class_qualname TEXT NOT NULL,
    field TEXT NOT NULL,
    target_qualname TEXT NOT NULL
);
CREATE TABLE edges(
    id INTEGER PRIMARY KEY,
    src_id INTEGER NOT NULL REFERENCES symbols(id),
    dst_id INTEGER REFERENCES symbols(id),
    dst_name TEXT NOT NULL,
    kind TEXT NOT NULL,
    confidence TEXT NOT NULL,
    site_line INTEGER NOT NULL DEFAULT 0
);
-- Symbol search (Amendment 12b): standalone FTS5 over split identifier
-- tokens; repopulated by one pass from symbols at the end of every build
-- (the build replaces the whole DB, so no incremental maintenance exists).
CREATE VIRTUAL TABLE symbols_fts USING fts5(text);
-- Unresolved edge sites per file (Amendment 15/19): kind is call|import|inherit;
-- site_line is 1-based. The fast path re-extracts a carried file when a newly
-- added symbol/name matches one of its unresolved rows.
CREATE TABLE unresolved_calls(
    file_id INTEGER NOT NULL REFERENCES files(id),
    dst_name TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'call',
    site_line INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE module_exports(
    file_id INTEGER NOT NULL REFERENCES files(id),
    module_qualname TEXT NOT NULL,
    exported_name TEXT NOT NULL,
    target_sym_id INTEGER NOT NULL REFERENCES symbols(id)
);
CREATE TABLE module_stars(
    file_id INTEGER NOT NULL REFERENCES files(id),
    module_qualname TEXT NOT NULL,
    star_module TEXT NOT NULL
);
CREATE TABLE co_changes(
    src_path TEXT NOT NULL,
    dst_path TEXT NOT NULL,
    co_count INTEGER NOT NULL,
    src_commits INTEGER NOT NULL,
    prob REAL NOT NULL
);
CREATE TABLE symbol_embeddings(
    symbol_id INTEGER PRIMARY KEY REFERENCES symbols(id),
    lang TEXT NOT NULL,
    model_stamp TEXT NOT NULL,
    body_hash INTEGER NOT NULL,
    dim INTEGER NOT NULL,
    vec BLOB NOT NULL,
    search_vec BLOB NOT NULL DEFAULT X''
);
