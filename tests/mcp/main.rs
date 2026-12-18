//! MCP-vs-CLI parity conformance: the same fixture must produce byte-identical
//! result text through the MCP server and the CLI. The default registry is the
//! 14 core navigation and memory tools; `--compact` exposes the 10 essential tools. Every
//! tool call must journal with surface "mcp".

mod autobuild;
mod bg_embed;
mod bg_embed_status;
mod build_telemetry;
mod common;
mod impact_diff;
mod impact_symbol;
mod memory;
mod memory_directives_session;
mod memory_healing;
mod memory_touch;
mod memory_window;
mod parity;
mod protocol;
mod reuse_phase;
mod root_inference;
