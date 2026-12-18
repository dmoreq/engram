# eg skills

Agent skills for the eg code index, stored in this repository. Registration
is manual and owner-controlled. eg does not install skills or write host configuration.

## Available skills

| skill | file | purpose |
|-------|------|---------|
| engram-first | [`engram-first/SKILL.md`](engram-first/SKILL.md) | Query-first navigation, ambiguity handling, result caps, staleness, and grep fallback rules |

## Register the skill

1. Install eg and build the target repository's index using [Getting started](../docs/guides/getting-started.md).
2. Read the skill and confirm that its routing policy fits your workflow.
3. Check your host version's documentation for its supported skill discovery or registration mechanism.
4. Manually register the `engram-first/` directory through that mechanism, preserving `SKILL.md` and its frontmatter.
5. Start or reload a session as your host requires. Confirm that `engram-first` is available and loaded for navigation.
6. Ask about a known symbol. Confirm that the agent queries eg and opens the returned source location.

No host-specific installation path or configuration syntax is verified here.
See [Agent integration](../docs/guides/agent-integration.md) for verification status, MCP setup, fallback, and removal.

## Skill routing is not MCP access

The skill tells an agent **when** to query eg and how to interpret results.
It does not provide an executable or register MCP tools. An agent can use it with CLI access alone.

MCP exposes eg operations as tools through `eg mcp`. Registering MCP does not load the skill or enforce its routing policy.

## Keep instructions aligned

Check command names and flags against the [CLI reference](../docs/reference/cli-reference.md)
and the installed binary's `eg --help` and relevant subcommand help.
For source-only documentation review, compare `src/cli.rs` and `src/mcp.rs`; state that runtime compatibility remains unverified.

Keep routing decisions separate from metric wording changes. Read [Evaluation](../docs/benchmarks/evaluation.md)
for measurement scope and limitations; do not interpret benchmark results as complete repository coverage.
