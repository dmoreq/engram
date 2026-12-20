//! EgError taxonomy: stable stderr prefix `eg: <class>: <detail>` and the
//! exit-code contract (0 ok; 1 no results / no index; 2 usage, ambiguous, or
//! security; 3 corrupt index; 4 locked; 5 schema mismatch; 6 internal;
//! 7 parse-quality).

use std::fmt;

/// Contract stderr text for a corrupt index (CUJ3, Amendment 11a). Single
/// source: open_for_query and the rusqlite corruption mapping both emit it.
pub const CORRUPT_INDEX_MSG: &str = "index.db failed integrity check — run eg build";

/// SQLite reports corruption as SQLITE_NOTADB (header unreadable at open) or
/// SQLITE_CORRUPT (malformed page hit during a statement). Either maps to the
/// exit-3 contract; everything else stays an internal error (exit 6).
pub(crate) fn is_sqlite_corruption(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(ffi, _)
            if matches!(
                ffi.code,
                rusqlite::ffi::ErrorCode::DatabaseCorrupt
                    | rusqlite::ffi::ErrorCode::NotADatabase
            )
    )
}

/// One resolved name candidate: (path, line, qualname). Distinct from
/// `memory::Candidate` (a fused search-signal row), so one name keeps one
/// meaning per module. Lives here beside the `Ambiguous` payload it fills,
/// so the error and the resolvers that construct it share one spelling.
pub type NameCandidate = (String, i64, String);

#[derive(Debug)]
pub enum EgError {
    NoResults(String),
    /// No `.engram/index.db` under the resolved root (exit 1). Kept distinct
    /// from the other no-result shapes because it is the only error the opt-in
    /// lazy build (`EG_AUTO_BUILD`) is allowed to satisfy; the rendered text is
    /// byte-identical to the previous message.
    NoIndex(String),
    /// Empty result for a tool whose contract requires a first-line caveat
    /// on stdout even when nothing is found (dead).
    NoResultsCaveated {
        caveat: &'static str,
        detail: String,
    },
    Usage(String),
    /// Ambiguous bare name: candidates print on stdout (CUJ4), message on
    /// stderr; exit 2. Carries the candidate list so non-CLI surfaces (MCP)
    /// can render the same contract without touching stdout directly.
    /// `role` names the failing endpoint for two-target queries (`path`,
    /// Amendment 13); `None` for single-name tools keeps their bytes
    /// unchanged.
    Ambiguous {
        name: String,
        /// Candidates rendered to the caller, capped for bounded output
        /// (R6f: a common method name could print megabytes on stdout).
        candidates: Vec<NameCandidate>,
        /// Total matches before the render cap.
        total: usize,
        role: Option<&'static str>,
    },
    CorruptIndex(String),
    /// Missing `.engram/memory.db` on a read path (companion design exit contract:
    /// 1 = no results / unknown key / no memory store).
    NoMemory(String),
    /// `memory.db` reported corruption (SQLITE_NOTADB / SQLITE_CORRUPT): exit 3,
    /// same class of failure as a corrupt index but memory is not rebuildable.
    CorruptMemory {
        detail: String,
        path: Option<std::path::PathBuf>,
    },
    /// `SQLITE_BUSY` after the memory `busy_timeout` expired: exit 4.
    MemoryLocked,
    /// Memory schema skew: `PRAGMA user_version != MEMORY_SCHEMA_VERSION`.
    /// `detail` carries the message body after the `eg: memory-schema-mismatch:`
    /// class prefix.
    MemorySchema {
        detail: String,
        have: i32,
        want: i32,
        path: Option<std::path::PathBuf>,
    },
    Locked(u32),
    SchemaMismatch {
        have: i32,
        want: i32,
    },
    ParseQuality {
        rate: f64,
        files: usize,
        threshold: f64,
    },
    /// Untrusted repo-local state: `.engram/` carries git-tracked files, so a
    /// repository could ship attacker-authored memories or index rows. Exit 2
    /// (`eg: security: ...`), never a silent read.
    Security(String),
    /// Write-time ref hygiene rejection on a durable memory note (exit 2).
    Hygiene {
        reason: &'static str,
        detail: String,
    },
    Internal(String),
}

/// The journal-facing classification of a raw process exit code (the 0-7
/// contract; [`EgError::code_class`] is the error-to-code direction). One
/// home for the thresholds so telemetry surfaces bucket outcomes identically:
/// 0 ok, 1 empty result, 2 ambiguous usage, 3+ operational errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitClass {
    Ok,
    Empty,
    Ambiguous,
    Error,
}

impl ExitClass {
    /// Bucket a journaled exit code.
    pub fn of(code: i64) -> Self {
        match code {
            0 => ExitClass::Ok,
            1 => ExitClass::Empty,
            2 => ExitClass::Ambiguous,
            _ => ExitClass::Error,
        }
    }
}

impl EgError {
    fn code_class(&self) -> (i32, &'static str) {
        match self {
            EgError::NoResults(_) | EgError::NoResultsCaveated { .. } => (1, "no-results"),
            EgError::NoIndex(_) => (1, "no-results"),
            EgError::Usage(_) => (2, "usage"),
            EgError::Ambiguous { .. } => (2, "usage"),
            EgError::CorruptIndex(_) => (3, "corrupt-index"),
            EgError::NoMemory(_) => (1, "no-memory"),
            EgError::CorruptMemory { .. } => (3, "corrupt-memory"),
            EgError::MemoryLocked => (4, "locked"),
            EgError::MemorySchema { .. } => (5, "memory-schema-mismatch"),
            EgError::Locked(_) => (4, "locked"),
            EgError::SchemaMismatch { .. } => (5, "schema-mismatch"),
            EgError::Security(_) => (2, "security"),
            EgError::Hygiene { .. } => (2, "hygiene"),
            EgError::Internal(_) => (6, "internal"),
            EgError::ParseQuality { .. } => (7, "parse-quality"),
        }
    }

    /// Shared not-indexed error (exit 1). Single source of the CLI-asserted
    /// `path '<file>' not indexed` string: the file gate in `query::indexed_file`
    /// and the `symbols` fall-through both construct it here, so the contract
    /// text cannot drift between surfaces.
    pub(crate) fn not_indexed(file: &str) -> EgError {
        EgError::NoResults(format!("path '{file}' not indexed"))
    }

    /// The missing-index shape that [`crate::autobuild`] creates on demand.
    pub(crate) fn is_no_index(&self) -> bool {
        matches!(self, EgError::NoIndex(_))
    }

    /// Schema skew on `.engram/index.db` (disposable; never `MemorySchema`).
    pub(crate) fn is_schema_mismatch(&self) -> bool {
        matches!(self, EgError::SchemaMismatch { .. })
    }

    /// Corrupt `.engram/index.db` (disposable; never `CorruptMemory`).
    pub(crate) fn is_corrupt_index(&self) -> bool {
        matches!(self, EgError::CorruptIndex(_))
    }

    /// Path to a corrupt or older-schema `memory.db` eligible for safe
    /// archive-and-reinit under agent self-healing. Newer-schema `memory.db`
    /// (`have > want`) is never overwritten.
    pub(crate) fn repairable_memory_path(&self) -> Option<&std::path::Path> {
        match self {
            EgError::MemorySchema {
                have,
                want,
                path: Some(p),
                ..
            } if have < want => Some(p.as_path()),
            EgError::CorruptMemory { path: Some(p), .. } => Some(p.as_path()),
            _ => None,
        }
    }

    pub fn exit_code(&self) -> i32 {
        self.code_class().0
    }

    /// Granular outcome label for `usage.jsonl`.
    pub fn outcome_label(&self) -> &'static str {
        match self {
            EgError::CorruptIndex(_) | EgError::CorruptMemory { .. } => "corrupt_db",
            EgError::SchemaMismatch { .. } | EgError::MemorySchema { .. } => "schema_skew",
            EgError::Security(_) => "security_blocked",
            EgError::Hygiene { .. } => "hygiene_blocked",
            EgError::Locked(_) | EgError::MemoryLocked => "lock_busy",
            EgError::ParseQuality { .. } => "parse_abort",
            EgError::Ambiguous { .. } => "ambiguous",
            EgError::Usage(_) => "usage_error",
            EgError::NoIndex(_)
            | EgError::NoMemory(_)
            | EgError::NoResults(_)
            | EgError::NoResultsCaveated { .. } => "miss",
            EgError::Internal(_) => "internal_error",
        }
    }

    fn class(&self) -> &'static str {
        self.code_class().1
    }
}

/// Pointer format that can actually resolve the candidate set. Conditional
/// definitions share one qualname, so the `Class.method` form stays ambiguous
/// and only the printed `path:line` locator separates them.
fn ambiguous_hint(candidates: &[NameCandidate]) -> &'static str {
    match candidates.first() {
        Some(first) if candidates.iter().all(|c| c.2 == first.2) => "use the path:line form",
        _ => "use the Class.method qualname form",
    }
}

impl fmt::Display for EgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EgError::NoResults(detail)
            | EgError::NoIndex(detail)
            | EgError::NoResultsCaveated { detail, .. }
            | EgError::Usage(detail)
            | EgError::CorruptIndex(detail)
            | EgError::NoMemory(detail)
            | EgError::CorruptMemory { detail, .. }
            | EgError::MemorySchema { detail, .. }
            | EgError::Security(detail)
            | EgError::Internal(detail) => write!(f, "eg: {}: {}", self.class(), detail),
            EgError::Hygiene { reason, detail } => {
                write!(f, "eg: hygiene ({reason}): {detail}")
            }
            EgError::Ambiguous {
                name,
                total,
                role,
                candidates,
            } => write!(
                f,
                "eg: {}: ambiguous name '{name}' — {total} candidates{}; {}",
                self.class(),
                match role {
                    Some(r) => format!(" as the {r} endpoint"),
                    None => String::new(),
                },
                ambiguous_hint(candidates)
            ),
            EgError::MemoryLocked => write!(
                f,
                "eg: locked: memory write in progress — retry"
            ),
            EgError::Locked(pid) => {
                write!(f, "eg: locked: build in progress (pid {pid}) — retry after it exits")
            }
            EgError::SchemaMismatch { have, want } => write!(
                f,
                "eg: schema-mismatch: index schema v{have}, binary expects v{want} — run eg build"
            ),
            EgError::ParseQuality { rate, files, threshold } => write!(
                f,
                "eg: parse-quality: {:.0}% of {files} files failed to parse (threshold {:.0}%) — inspect with eg doctor or override with --force",
                rate * 100.0,
                threshold * 100.0
            ),
        }
    }
}

impl std::error::Error for EgError {}

impl From<rusqlite::Error> for EgError {
    fn from(e: rusqlite::Error) -> Self {
        if is_sqlite_corruption(&e) {
            EgError::CorruptIndex(CORRUPT_INDEX_MSG.to_string())
        } else if let rusqlite::Error::SqliteFailure(err, _) = &e {
            if matches!(
                err.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            ) {
                return EgError::Locked(0);
            }
            EgError::Internal(format!("database error: {e}"))
        } else {
            EgError::Internal(format!("database error: {e}"))
        }
    }
}

impl From<std::io::Error> for EgError {
    fn from(e: std::io::Error) -> Self {
        EgError::Internal(format!("io error: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, EgError>;
