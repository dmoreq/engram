use crate::db::SymbolEmbeddingRow;

/// Outcome of `upsert_symbol_embeddings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpsertEmbeddingsOutcome {
    Written(usize),
    LockBusy,
    StaleSnapshot,
}

/// Embedding row paired with its symbol span for in-transaction identity verification.
#[derive(Debug, Clone)]
pub struct VerifiedEmbeddingRow {
    pub row: SymbolEmbeddingRow,
    pub file_path: String,
    pub line_start: i64,
    pub line_end: i64,
}
