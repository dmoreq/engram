//! CLI-to-request conversion for the memory family. Kept in a submodule so
//! the parent mapper stays under the 500-line hygiene cap.

use crate::cli::MemAction;
use crate::error::Result;
use crate::journal::JournalArgs;
use crate::service::scope::StoreScope;
use crate::service::{mem_query_args, mem_write_args, CommandRequest};

impl CommandRequest {
    /// Memory subcommands. `write`/`query`/`export` destructure through their
    /// own request helpers (the same surface-boundary split `impact_request`
    /// uses).
    pub(super) fn from_cli_memory(cmd: crate::cli::Cmd) -> Result<CommandRequest> {
        let crate::cli::Cmd::Mem { action } = cmd else {
            unreachable!("from_cli_memory called with a non-matching command")
        };
        match action {
            MemAction::Write { .. } => Self::mem_write_request(action),
            MemAction::Touch { key, global } => Ok(CommandRequest::MemTouch { key, global }),
            MemAction::Query { .. } => Self::mem_query_request(action),
            MemAction::Get {
                key,
                global,
                include_superseded,
            } => Ok(CommandRequest::MemGet {
                key,
                global,
                include_superseded,
            }),
            MemAction::Delete { key, global } => Ok(CommandRequest::MemDelete { key, global }),
            MemAction::Export { .. } => Self::mem_export_request(action),
            MemAction::Import {
                path,
                force,
                global,
            } => Ok(CommandRequest::MemImport {
                path,
                force,
                global,
            }),
            MemAction::Gc { global } => Ok(CommandRequest::MemGc { global }),
        }
    }

    /// The `mem write` request shape, destructured from the CLI variant.
    fn mem_write_request(action: MemAction) -> Result<CommandRequest> {
        let MemAction::Write {
            key,
            body,
            kind,
            tags,
            refs,
            scope,
            ttl,
            supersedes,
            global,
            touch,
            confirm,
        } = action
        else {
            unreachable!("mem_write_request called with a non-write action")
        };
        Ok(CommandRequest::MemWrite {
            key,
            body,
            kind,
            tags: Self::join_list(tags),
            refs: Self::join_list(refs),
            scope,
            ttl,
            supersedes,
            global,
            touch,
            confirm,
        })
    }

    /// Collapse `--tags a b` and `--tags a --tags b` into the one
    /// space-separated string the request carries.
    fn join_list(values: Vec<String>) -> Option<String> {
        let joined = values.join(" ");
        (!joined.is_empty()).then_some(joined)
    }

    /// The `mem query` request shape, destructured from the CLI variant.
    fn mem_query_request(action: MemAction) -> Result<CommandRequest> {
        let MemAction::Query {
            terms,
            all,
            reference,
            kind,
            scope,
            limit,
            include_superseded,
            global,
            since,
            until,
            local,
            explain,
            max_bytes,
        } = action
        else {
            unreachable!("mem_query_request called with a non-query action")
        };
        StoreScope::from_flags(local, global)?;
        let window = crate::memory::time::parse_time_window(
            since.as_deref(),
            until.as_deref(),
            "mem query",
        )?;
        Ok(CommandRequest::MemQuery {
            terms,
            all,
            kind: crate::memory::parse_kind_filter("mem query", kind.as_deref())?,
            scope: crate::memory::parse_scope_filter("mem query", scope.as_deref())?,
            limit,
            include_superseded,
            global,
            reference,
            since: window.since,
            until: window.until,
            local,
            explain,
            max_bytes,
        })
    }

    /// The `mem export` request shape, destructured from the CLI variant.
    fn mem_export_request(action: MemAction) -> Result<CommandRequest> {
        let MemAction::Export {
            limit,
            global,
            since,
            until,
            scan,
        } = action
        else {
            unreachable!("mem_export_request called with a non-export action")
        };
        let window = crate::memory::time::parse_time_window(
            since.as_deref(),
            until.as_deref(),
            "mem export",
        )?;
        Ok(CommandRequest::MemExport {
            limit,
            global,
            since: window.since,
            until: window.until,
            scan,
        })
    }

    pub(super) fn mem_journal_args(&self) -> JournalArgs {
        match self {
            CommandRequest::MemWrite { .. } => mem_write_args(self),
            CommandRequest::MemQuery { .. } => mem_query_args(self),
            CommandRequest::MemTouch { key, global }
            | CommandRequest::MemDelete { key, global } => {
                vec![("key", key.clone()), ("global", global.to_string())]
            }
            CommandRequest::MemGet {
                key,
                global,
                include_superseded,
            } => vec![
                ("key", key.clone()),
                ("global", global.to_string()),
                ("include_superseded", include_superseded.to_string()),
            ],
            CommandRequest::MemGc { global } => vec![("global", global.to_string())],
            CommandRequest::MemExport {
                limit,
                global,
                since,
                until,
                scan,
            } => vec![
                ("limit", limit.map_or_else(String::new, |n| n.to_string())),
                ("global", global.to_string()),
                ("since", since.map_or_else(String::new, |n| n.to_string())),
                ("until", until.map_or_else(String::new, |n| n.to_string())),
                ("scan", scan.to_string()),
            ],
            CommandRequest::MemImport { force, global, .. } => {
                vec![("force", force.to_string()), ("global", global.to_string())]
            }
            _ => unreachable!("mem_journal_args called with a non-memory request"),
        }
    }
}
