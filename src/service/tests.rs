use super::*;

fn all_commands() -> Vec<Cmd> {
    vec![
        Cmd::Build {
            force: false,
            max_parse_error_rate: 0.05,
            embed: false,
        },
        Cmd::Callers {
            name: "x".into(),
            limit: 50,
            depth: 1,
        },
        Cmd::Callees {
            name: "x".into(),
            limit: 50,
            depth: 1,
        },
        Cmd::Context {
            names: vec!["x".into()],
            limit: 10,
            body: false,
            max_lines: 80,
            max_bytes: None,
        },
        Cmd::Imports {
            file: "f".into(),
            limit: 50,
        },
        Cmd::Impact {
            file: Some("f".into()),
            diff: false,
            staged: false,
            base: None,
            symbol: None,
            sites: false,
            depth: 1,
            edges: "calls".into(),
            co_change: false,
            split_tests: false,
            limit: 50,
        },
        Cmd::Unresolved {
            names: false,
            internal: false,
            path: None,
            limit: 50,
        },
        Cmd::Symbols {
            file: "f".into(),
            outline: false,
            limit: 50,
        },
        Cmd::Reuse {
            paths: vec!["f".into()],
            limit: 10,
            min_confidence: "low".into(),
            explain: false,
            show_suppressed: false,
            judge: false,
        },
        Cmd::Search {
            terms: "x".into(),
            limit: 50,
            max_bytes: None,
        },
        Cmd::Stats { path: None },
        Cmd::Usage {
            quality: false,
            global: false,
        },
        Cmd::Session {
            json: false,
            since: None,
            compare: false,
            session: None,
            agent: None,
        },
        Cmd::Mem {
            action: MemAction::Write {
                key: "k".into(),
                body: "b".into(),
                kind: "fact".into(),
                tags: vec![],
                refs: vec![],
                scope: "durable".into(),
                ttl: None,
                supersedes: None,
                global: false,
                touch: false,
                confirm: false,
            },
        },
        Cmd::Mem {
            action: MemAction::Query {
                terms: vec!["x".into()],
                all: false,
                kind: None,
                scope: None,
                limit: 10,
                include_superseded: false,
                global: false,
                reference: None,
                since: None,
                until: None,
                local: false,
                explain: false,
                max_bytes: None,
                stale: false,
            },
        },
        Cmd::Mem {
            action: MemAction::Touch {
                key: "k".into(),
                global: false,
            },
        },
        Cmd::Mem {
            action: MemAction::Get {
                key: "k".into(),
                global: false,
                include_superseded: false,
            },
        },
        Cmd::Mem {
            action: MemAction::Delete {
                key: "k".into(),
                global: false,
            },
        },
        Cmd::Mem {
            action: MemAction::Gc { global: false },
        },
        Cmd::Mem {
            action: MemAction::Export {
                limit: None,
                global: false,
                since: None,
                until: None,
                scan: false,
            },
        },
        Cmd::Mem {
            action: MemAction::Import {
                path: "memory.jsonl".into(),
                force: false,
                global: false,
            },
        },
    ]
}

#[test]
fn tool_specs_cover_every_request_shape() {
    let dispatchable: Vec<&str> = all_commands()
        .iter()
        .filter(|c| {
            !matches!(
                c,
                Cmd::Stats { .. }
                    | Cmd::Usage { .. }
                    | Cmd::Session { .. }
                    | Cmd::Unresolved { .. }
                    | Cmd::Mem {
                        action: MemAction::Delete { .. }
                            | MemAction::Gc { .. }
                            | MemAction::Export { .. }
                            | MemAction::Import { .. }
                    }
            )
        })
        .map(tool_name)
        .collect();
    for name in dispatchable {
        assert!(
            TOOL_SPECS.iter().any(|t| t.name == name),
            "no tool spec for '{name}'"
        );
    }
}

#[test]
fn estimated_tokens_saved_covers_every_journaled_tool() {
    for cmd in all_commands() {
        let name = tool_name(&cmd);
        if crate::journal::UNPRICED_TOOLS.contains(&name) {
            continue;
        }
        assert!(
            crate::journal::estimated_tokens_saved(name, 1, 1, 1) > 0,
            "journaled tool '{name}' is neither priced nor in UNPRICED_TOOLS"
        );
    }
}

#[test]
fn journal_args_and_family_cover_every_request_shape() {
    for cmd in all_commands() {
        let _ = tool_name(&cmd);
        let args = journal_args(&cmd);
        assert!(!args.is_empty(), "no journal args for {cmd:?}");
    }
}
