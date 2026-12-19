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

Install the released binary from the Homebrew tap.

```bash
brew trust dmoreq/tap        # Homebrew 7 and later: trust a third-party tap once
brew install dmoreq/tap/eg
eg --version
```

To install from a tarball, use the tag from [GitHub Releases](https://github.com/dmoreq/engram/releases/latest). Set the target to `aarch64-apple-darwin` for Apple Silicon, `x86_64-apple-darwin` for Intel Mac, or `x86_64-unknown-linux-gnu` for Linux x86_64. Linux requires glibc 2.39 or later.

```bash
(
  set -e
  version=v1.6.1
  target=aarch64-apple-darwin
  asset="eg-$version-$target"
  url="https://github.com/dmoreq/engram/releases/download/$version/$asset.tar.gz"
  download_dir="$(mktemp -d)"
  trap 'rm -rf -- "$download_dir"' EXIT
  cd "$download_dir"
  curl -fsSL "$url" -o "$asset.tar.gz"
  curl -fsSL "$url.sha256" -o "$asset.tar.gz.sha256"
  shasum -a 256 -c "$asset.tar.gz.sha256"
  tar -xzf "$asset.tar.gz"
  mkdir -p "$HOME/.local/bin"
  install -m 755 "$asset/eg" "$HOME/.local/bin/eg"
  "$HOME/.local/bin/eg" --version
)
```

Add `$HOME/.local/bin` to your `PATH` if needed.

### Requirements for Building from Source

- **Rust** 1.90 or later (`rustc --version`)
- **Cargo** bundled with the Rust toolchain
- **Git** for repository discovery
- **C compiler** (`cc` or `clang`) for bundled SQLite and tree-sitter parsers

### Automated Setup

Run the installer to compile `eg`, install the binary, and configure detected coding agents. Agent configuration requires Python 3 (`python3`). See [Agent Integration](agent-integration.md#1-click-automated-setup) for the supported hosts.

```bash
git clone https://github.com/dmoreq/engram.git
cd engram
bash scripts/install.sh
```

With a prebuilt `eg` on `PATH`, run this from the checkout to configure detected agents.

```bash
bash scripts/install.sh --skip-build
```

### Manual Install from Source

Install the CLI binary with the in-process judge.

```bash
cargo install --path . --locked --features judge
eg --version
eg --help
```

### Judge models

Release binaries and builds from `scripts/install.sh` include the in-process judge. Download the local v3 models once to enable semantic reuse for Python, Rust, and TypeScript. The installer and release packages leave model downloads to this step. Engram runs offline afterward.

The commands use `EG_ENGRAM_MODELS` when set and default to `$HOME/.engram/judge/models`. If that directory already contains a registry, the commands leave it and its checkpoints in place. Set `EG_ENGRAM_MODELS` to a new directory to install a separate registry.

```bash
(
  set -e
  root="${EG_ENGRAM_MODELS:-$HOME/.engram/judge/models}"
  if [ -e "$root/index.json" ]; then
    printf 'Using existing judge registry at %s\n' "$root/index.json"
    exit 0
  fi

  for lang in python rust typescript; do
    model_dir="$root/$lang-6l-v3"
    base="https://huggingface.co/DMoreQ/engram-judge-$lang/resolve/v3"
    mkdir -p "$model_dir/encoder" "$model_dir/tokenizer"
    for file in encoder/config.json lazy.json model.safetensors recipe.json tokenizer/tokenizer.json; do
      curl -fsSL "$base/$file" -o "$model_dir/$file"
    done
    if [ "$lang" != typescript ]; then
      curl -fsSL "$base/tokenizer/tokenizer_config.json" -o "$model_dir/tokenizer/tokenizer_config.json"
    fi
  done

  set -C
  cat > "$root/index.json" <<'JSON'
{
  "schema": 1,
  "default": "python",
  "languages": {
    "python": {
      "dir": "python-6l-v3",
      "checkpoint": "engram/python-6l-v3",
      "threshold": 0.5702,
      "max_len": 512
    },
    "rust": {
      "dir": "rust-6l-v3",
      "checkpoint": "engram/rust-6l-v3",
      "threshold": 0.666,
      "max_len": 2048
    },
    "typescript": {
      "dir": "typescript-6l-v3",
      "checkpoint": "engram/typescript-6l-v3",
      "threshold": 0.65,
      "max_len": 1024
    }
  }
}
JSON
)
```

From an indexed repository, run `eg doctor` and check the `judge: in-process` line for registry status. Run `eg build` first if the repository has no index.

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
