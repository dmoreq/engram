# Getting Started with engram (`eg`)

Get up and running with `engram` in under 5 minutes. Learn how to index a repository, navigate code relationships deterministically, prevent duplicate code, and carry zero-token memory across sessions.

```mermaid
flowchart LR
    I[1. bash scripts/install.sh] --> B[2. eg build]
    B --> N[3. eg search / context]
    N --> R[4. eg reuse --deep]
    R --> M[5. eg mem write / query]
```

---

## 1. Installation

### Prebuilt Binary (No Rust Toolchain)
Install the released binary from the Homebrew tap, or download a tarball from [GitHub Releases](https://github.com/dmoreq/engram/releases/latest) (macOS arm64/x86_64, Linux x86_64 with glibc 2.39 or later) and put `eg` on your `PATH`:

```bash
brew trust dmoreq/tap        # Homebrew 7 and later: trust a third-party tap once
brew install dmoreq/tap/eg
eg --version
```

### Requirements for Building from Source
- **Rust**: 1.90 or later (`rustc --version`)
- **Cargo**: Bundled with Rust toolchain
- **Git**: For repository discovery
- **C Compiler**: `cc` or `clang` for bundled SQLite and tree-sitter parsers

### 1-Click Automated Setup (Binary + All Agents)
Run the automated installer to compile `eg`, install the `eg` binary, and configure detected coding agents (Antigravity, Grok, Zcode, OpenCode, Zed, Claude, Cursor):

```bash
git clone https://github.com/dmoreq/engram.git
cd engram
bash scripts/install.sh
```

### Manual Install from Source
Alternatively, compile and install the CLI binary only:

```bash
cargo install --path . --locked
```

Confirm that the binary is available in your `$PATH` (typically in `~/.cargo/bin`):

```bash
eg --version
eg --help
```

*Note*: `eg` is built entirely with offline-capable bundled sources. Runtime execution requires zero network access.

---

## 2. The First 5 Minutes: Core USPs in Action

Navigate to any supported code repository (Python, TypeScript, JavaScript, Rust, HTML, CSS, or SVG). You can also run these commands directly inside the `engram` checkout.

### Step 1: Build the Local Index (USP 1)

Generate the local SQLite AST graph:

```bash
eg build
```

`eg` indexes source files into `.engram/index.db`. Initial and clean rebuilds complete in a few hundred milliseconds; no-op rebuilds take **~0.02s**.

Verify index health and coverage:

```bash
eg doctor
```

`eg doctor` checks database integrity, parser health, and changed file ratios.

---

### Step 2: Deterministic Code Navigation (USP 1)

Traditional agent navigation burns thousands of tokens reading entire files to locate references. `eg` gives you exact, sub-2ms pointers:

#### Inspect Symbol Surroundings
Get definition ranges, signatures, callers, and callees in a single query:

```bash
eg context run_build
```

#### Find Incoming Callers
Trace direct and transitive callers without grepping:

```bash
# Direct callers
eg callers run_build

# Transitive callers up to 2 hops away
eg callers run_build --depth 2
```

Outputs list exact `path:line qualname [depth=N]` pointers. Open only the specific lines in your editor.

#### Assess Change Impact
Identify every file that calls into a target file before you edit it:

```bash
eg impact src/build.rs
```

#### Map Subsystems & Audit Architecture
Generate a query-seeded Personalized PageRank (PPR) outline, inspect 2-hop ego-graph neighborhoods, or run deterministic architectural health checks:

```bash
# Token-budgeted PPR map seeded by terms or diff
eg symbols . --ranked --seed "resolver"

# 2-hop ego-graph with Adamic-Adar hub damping and related types/traits
eg context run_build --hops 2

# Subsystem cycles, coupling hubs, hotspots, largest files, and slimming candidates
eg arch
eg arch --diff
```

Launch the 5-tab terminal dashboard (`1 Pulse`, `2 Efficiency`, `3 Reuse`, `4 Memories`, `5 Arch`) at any time:

```bash
eg dashboard
```

---

### Step 3: Anti-Reinvention Discovery & Verification (USP 2)

Unguided AI agents frequently reinvent existing helpers because they cannot easily find canonical functions. `eg` provides two-moment protection:

#### Pre-Write Discovery
Search for existing helpers before implementing new utility functions:

```bash
eg search "read bounded"
```

Output delivers **Concise Interface Cards** ranked by caller popularity:
```text
src/walk.rs:250 fn read_bounded(path: &Path) -> Result<Vec<u8>> [callers=8]
```
The `[callers=8]` tag signals that `read_bounded` is an established, canonical helper that you should reuse.

#### Post-Edit Verification
Verify that your changes did not introduce duplicate logic or bypass existing helpers:

```bash
eg reuse
```

`eg reuse` analyzes callee footprints, AST fingerprints, and interface similarities across Layer 1 detectors (D1–D4, D_AST, diff-scoped YAGNI) and optional `--deep` D5 semantic clone recall.

---

### Step 4: Zero-Token Layered Memory (USP 3)

Avoid the token overhead of external memory servers. Persist durable decisions, gotchas, and preferences using SQLite FTS5 in under 2ms:

#### Save a Code-Anchored Repository Decision
Anchor architectural decisions directly to source files:

```bash
eg mem write resolver-strategy --kind decision \
  --body "Resolver maintains explicit confidence tiers. Ambiguous calls remain dst_id NULL." \
  --refs src/extract/resolve.rs
```

If `src/extract/resolve.rs` is renamed or refactored, `eg` flags `[stale-ref]` alerts automatically.

#### Save Cross-Project Developer Preferences
Use `--global` to persist global habits and profile settings in `~/.engram/memory.db`:

```bash
eg mem write dev-profile --kind decision --global \
  --body "Preferred stack: Rust. Coding style: Minimalist. Reject unrequested abstractions."
```

#### Layered Retrieval
Query across both local repository decisions and global profile preferences:

```bash
eg mem query resolver
eg mem query profile
```

Local repository notes automatically shadow global notes with the same key. Global notes are labeled with `[global]`.

---

## 3. What is Indexed

`eg` indexes code using AST grammars for the following file extensions:

| Language | Extensions |
|---|---|
| **Rust** | `.rs` |
| **Python** | `.py` |
| **TypeScript** | `.ts`, `.tsx`, `.mts`, `.cts` |
| **JavaScript** | `.js`, `.jsx`, `.mjs`, `.cjs` |
| **HTML / SVG** | `.html`, `.htm`, `.svg` |
| **CSS** | `.css` |

### Index Boundaries
- **Size Cap**: Individual files larger than 1 MiB are skipped to avoid indexing large generated assets.
- **Git Awareness**: Automatically respects `.gitignore` rules and excludes untracked ignored paths.
- **Confinement**: `.engram/` directories and external build artifacts are excluded.

---

## 4. Resetting Local Data

Derived data (the SQLite AST index and usage journals) can be cleaned up at any time:

```bash
eg doctor --invalidate
```

`--invalidate` removes `.engram/index.db` and temporary locks, but safely **preserves** your agent-authored project memory (`.engram/memory.db`). To back up memory notes before a full cleanup, run:

```bash
eg mem export > memory_backup.jsonl
```

Restore a backup with `eg mem import memory_backup.jsonl` (or pipe `eg mem export | eg mem import -`).

---

## Next Steps

- **[Usage Guide](usage.md)**: Master real-world developer and agent scenarios.
- **[CLI Reference](../reference/cli-reference.md)**: Explore the complete 10-command syntax and exit codes.
- **[Agent Integration](agent-integration.md)**: Connect `eg` to Claude Desktop, Cursor, or Antigravity via MCP.
