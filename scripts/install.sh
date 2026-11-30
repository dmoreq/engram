#!/usr/bin/env bash
# install.sh — Production build, symlink installation, and 5-agent configuration for engram (eg)
# Supports: Antigravity, Grok Build, Zcode, OpenCode, Zed, Claude Code CLI, Claude Desktop, Codex.
set -euo pipefail

SOURCE="${BASH_SOURCE[0]}"
while [ -h "$SOURCE" ]; do
  DIR="$( cd -P "$( dirname "$SOURCE" )" >/dev/null 2>&1 && pwd )"
  SOURCE="$(readlink "$SOURCE")"
  [[ $SOURCE != /* ]] && SOURCE="$DIR/$SOURCE"
done
SCRIPT_DIR="$( cd -P "$( dirname "$SOURCE" )" >/dev/null 2>&1 && pwd )"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

# ANSI formatting
BOLD="\033[1m"
GREEN="\033[0;32m"
YELLOW="\033[0;33m"
CYAN="\033[0;36m"
RED="\033[0;31m"
RESET="\033[0m"

log_info() { echo -e "${CYAN}[eg-install]${RESET} $1"; }
log_ok() { echo -e "${GREEN}[eg-install]${RESET} $1"; }
log_warn() { echo -e "${YELLOW}[eg-install]${RESET} $1"; }
log_err() { echo -e "${RED}[eg-install]${RESET} $1" >&2; }

BIN_ONLY=0
SKIP_BUILD=0

usage() {
  cat <<EOF
Usage: ./scripts/install.sh [OPTIONS]

Options:
  --bin-only     Compile and install binary/scripts only; do not modify agent configurations.
  --skip-build   Skip cargo release compilation (use existing target/release/eg).
  -h, --help     Show this help message.
EOF
  exit 0
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin-only)
      BIN_ONLY=1
      shift
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    -h|--help)
      usage
      ;;
    *)
      log_err "Unknown argument: $1"
      usage
      ;;
  esac
done

cd "$REPO_ROOT"

# 1. Compile release binary
if [[ $SKIP_BUILD -eq 0 ]]; then
  log_info "Compiling release binary with cargo..."
  if ! command -v cargo >/dev/null 2>&1; then
    log_err "cargo not found in PATH. Please install Rust 1.90+."
    exit 1
  fi
  cargo build --release --locked
fi

# Honour CARGO_TARGET_DIR: a custom target directory would otherwise leave a
# stale previous build behind at $REPO_ROOT/target/release/eg.
RELEASE_BIN="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/release/eg"
if [[ ! -f "$RELEASE_BIN" ]]; then
  log_err "Release binary not found at $RELEASE_BIN"
  exit 1
fi

# 2. Install binary & helper scripts
log_info "Installing binaries and scripts into ~/.cargo/bin and ~/.local/bin..."
mkdir -p "$HOME/.cargo/bin" "$HOME/.local/bin"

# Atomic replacement of binary to avoid macOS in-place inode execution kill (SIGKILL 9)
rm -f "$HOME/.cargo/bin/eg"
cp "$RELEASE_BIN" "$HOME/.cargo/bin/eg.tmp"
chmod +x "$HOME/.cargo/bin/eg.tmp"
mv -f "$HOME/.cargo/bin/eg.tmp" "$HOME/.cargo/bin/eg"
if command -v codesign >/dev/null 2>&1; then
  codesign -s - -f "$HOME/.cargo/bin/eg" >/dev/null 2>&1 || true
fi
ln -sf "$HOME/.cargo/bin/eg" "$HOME/.local/bin/eg"

# Clean up legacy transitional symlinks
rm -f "$HOME/.cargo/bin/aw" "$HOME/.local/bin/aw" "$HOME/.local/bin/aw-dashboard" "$HOME/.local/bin/eg-monitor"

# Symlink dashboard utility (native Rust launcher)
DASHBOARD_SRC="$REPO_ROOT/scripts/eg-dashboard"

if [[ -f "$DASHBOARD_SRC" ]]; then
  chmod +x "$DASHBOARD_SRC"
  ln -sf "$DASHBOARD_SRC" "$HOME/.local/bin/eg-dashboard"
fi

# Ensure ~/.engram exists for global telemetry and memory.
mkdir -p "$HOME/.engram"
chmod 700 "$HOME/.engram" 2>/dev/null || true

# Optional local semantic judge (eg reuse --judge). Everything stays local:
# a missing binary or checkpoint only disables the opt-in flag, never a
# command's result.
mkdir -p "$HOME/.engram/judge"
chmod 700 "$HOME/.engram/judge" 2>/dev/null || true
if [[ -x "$HOME/.cargo/bin/eg-judge" ]]; then
  log_ok "Detected eg-judge at $HOME/.cargo/bin/eg-judge"
  if [[ ! -f "$HOME/.engram/judge/model/lazy.json" ]]; then
    log_warn "No checkpoint at ~/.engram/judge/model/lazy.json — eg reuse --judge degrades to static output."
    log_warn "Point EG_JUDGE_MODEL at an exported checkpoint to enable it."
  fi
  if [[ -f "$HOME/.engram/judge/model/recipe.json" ]]; then
    log_ok "Judge calibration recipe found (recipe.json)"
  fi
  for rc in "$HOME/.zshrc" "$HOME/.bashrc"; do
    if [[ -f "$rc" ]] && ! grep -q 'EG_JUDGE_BIN' "$rc"; then
      printf '\nexport EG_JUDGE_BIN="%s"\nexport EG_JUDGE_MODEL="%s"\n' \
        "$HOME/.cargo/bin/eg-judge" "$HOME/.engram/judge/model" >> "$rc"
    fi
  done
else
  log_warn "eg-judge not installed at ~/.cargo/bin/eg-judge — eg reuse --judge stays disabled."
fi

log_ok "Binaries and scripts installed:"
echo "  ├─ ~/.cargo/bin/eg"
echo "  ├─ ~/.local/bin/eg -> ~/.cargo/bin/eg"
echo "  └─ ~/.local/bin/eg-dashboard -> $DASHBOARD_SRC"

# Check PATH
if [[ ":$PATH:" != *":$HOME/.local/bin:"* ]] && [[ ":$PATH:" != *":$HOME/.cargo/bin:"* ]]; then
  log_warn "Neither ~/.local/bin nor ~/.cargo/bin is in your current PATH."
  log_warn "Add this to your shell config (~/.zshrc or ~/.bashrc):"
  log_warn "  export PATH=\"\$HOME/.local/bin:\$HOME/.cargo/bin:\$PATH\""
fi

# Verify version
ENGRAM_VERSION="$("$HOME/.cargo/bin/eg" --version 2>/dev/null || echo 'eg unknown')"
log_ok "Verified CLI: $ENGRAM_VERSION"

if [[ $BIN_ONLY -eq 1 ]]; then
  log_ok "Completed binary-only installation."
  exit 0
fi

# 3. Configure Active Coding Agents
log_info "Configuring active coding agents (MCP servers, skills, and routing rules)..."

python3 - <<'PYEOF'
import os
import json
import re

eg_bin = os.path.expanduser("~/.cargo/bin/eg")
repo_root = os.getcwd()
skill_source = os.path.join(repo_root, "skills", "engram-first", "SKILL.md")

judge_bin = os.environ.get("EG_JUDGE_BIN") or os.path.expanduser("~/.cargo/bin/eg-judge")
judge_model = os.environ.get("EG_JUDGE_MODEL") or os.path.expanduser("~/.engram/judge/model")
judge_env = {}
if os.path.isfile(judge_bin) and os.access(judge_bin, os.X_OK):
    judge_env["EG_JUDGE_BIN"] = judge_bin
    if os.path.isdir(judge_model):
        judge_env["EG_JUDGE_MODEL"] = judge_model

def mcp_stdio_entry(base):
    entry = dict(base)
    if judge_env:
        entry["env"] = dict(judge_env)
    return entry

rule_marker = "- **Code Navigation Invariant**:"
rule_text = (
    "- **Code Navigation Invariant**:\n"
    "  When locating callers, callees, the impact of a change, a symbol's surroundings, "
    "a file's imports, or searching existing helpers, query `eg` (prefer MCP `engram` tools when configured, else CLI `eg`) "
    "first before reading entire source files or running broad greps. Pass `root` (repo path) on MCP calls if the host did not initialize `rootUri` or `roots/list`. "
    "Use `context` (`body: true`, `max_lines: 80`) or `path:line` slices instead of full-file reads. On `--compact` MCP hosts, use CLI `eg callees`, `eg imports`, and `eg mem get` when needed.\n"
    "  - **Pre-Task**: Call `mem_query` (`{\"terms\": \"...\", \"limit\": 5}`, `{\"ref\": \"...\"}`, or `{\"all\": true, \"limit\": 10, \"max_bytes\": 2048}`; CLI: `eg mem query \"<terms>\" --limit 5 --max-bytes 2048`) first; cite matching decisions/gotchas, and verify + `mem_touch` (`{\"key\": \"...\"}`; CLI: `eg mem touch <key>`) any `[stale-ref]` note before relying on it.\n"
    "  - **Pre-Write / Post-Edit**: Call `search` (`{\"terms\": \"...\"}`; CLI: `eg search '<terms>'`) and `reuse` (`{\"propose\": \"<signature>\", \"callees\": [...]}`; CLI: `eg reuse --propose \"<signature>\"`) before authoring helpers; after edits, call `reuse` (`{\"paths\": [\"<edited_files>\"], \"judge\": true}`; CLI: `eg reuse <edited_files> --judge`), record `reuse-allow/<target>-><canonical>` via `mem_write` (`confirm: true`) for intentional exceptions, and run `impact` (`{\"diff\": true, \"co_change\": true}`; CLI: `eg impact --diff --co-change`) to select affected tests and verify once before stopping.\n"
    "  - **Staleness & Post-Fix**: Call `build` (`{}`; CLI: `eg build`) immediately when a query warns about stale files; call `mem_write` (`{\"key\": \"...\", \"kind\": \"gotcha\", \"refs\": \"<code_path>\", \"body\": \"...\"}`; CLI: `eg mem write <key> --kind gotcha --refs \"<code_path>\" --body ...`) before the task ends; reuse the same key to supersede.\n"
)

def strip_jsonc_comments(text):
    out = []
    i = 0
    in_str = False
    esc = False
    n = len(text)
    while i < n:
        ch = text[i]
        if in_str:
            out.append(ch)
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
            i += 1
        elif ch == '"':
            in_str = True
            out.append(ch)
            i += 1
        elif ch == "/" and i + 1 < n and text[i + 1] == "/":
            i += 2
            while i < n and text[i] != "\n":
                i += 1
        elif ch == "/" and i + 1 < n and text[i + 1] == "*":
            i += 2
            while i + 1 < n and not (text[i] == "*" and text[i + 1] == "/"):
                i += 1
            i += 2
        else:
            out.append(ch)
            i += 1
    cleaned = "".join(out)
    # Strip JSONC trailing commas before `}` or `]` outside string literals.
    final, j, in_s, esc2, m = [], 0, False, False, len(cleaned)
    while j < m:
        c = cleaned[j]
        if in_s:
            final.append(c)
            if esc2:
                esc2 = False
            elif c == "\\":
                esc2 = True
            elif c == '"':
                in_s = False
            j += 1
        elif c == '"':
            in_s = True
            final.append(c)
            j += 1
        elif c == ",":
            k = j + 1
            while k < m and cleaned[k] in " \t\r\n":
                k += 1
            if k < m and cleaned[k] in "}]":
                j += 1
                continue
            final.append(c)
            j += 1
        else:
            final.append(c)
            j += 1
    return "".join(final)

def update_json_file(path, updater_fn):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    data = {}
    if os.path.exists(path) and os.path.getsize(path) > 0:
        try:
            with open(path, "r", encoding="utf-8") as f:
                raw = f.read()
            data = json.loads(strip_jsonc_comments(raw))
        except Exception as e:
            print(f"  [warn] Could not parse JSON at {path}: {e}")
            return False
    modified = updater_fn(data)
    if modified:
        with open(path, "w", encoding="utf-8") as f:
            json.dump(data, f, indent=2)
            f.write("\n")
        return True
    return False

def deploy_skill(target_dir):
    if not os.path.exists(skill_source):
        return False
    os.makedirs(target_dir, exist_ok=True)
    target_file = os.path.join(target_dir, "SKILL.md")
    with open(skill_source, "r", encoding="utf-8") as sf:
        content = sf.read()
    with open(target_file, "w", encoding="utf-8") as tf:
        tf.write(content)
    return True

def inject_rule(rules_path):
    if not os.path.exists(rules_path):
        return False
    with open(rules_path, "r", encoding="utf-8") as f:
        content = f.read()
    if rule_marker in content:
        # Replace the block already present. Skipping it as "already present"
        # meant an updated rule_text never reached a configured agent.
        lines = content.splitlines(keepends=True)
        out = []
        index = 0
        while index < len(lines):
            if lines[index].startswith(rule_marker):
                out.append(rule_text)
                index += 1
                # The block owns its indented sub-bullets; drop them with it.
                while index < len(lines) and lines[index].startswith("  "):
                    index += 1
                continue
            out.append(lines[index])
            index += 1
        new_content = "".join(out)
        if new_content == content:
            return True
    else:
        # Insert under Section 3 (Code Quality & Verification) if present
        target_section = "## 3. Code Quality & Verification\n"
        if target_section in content:
            parts = content.split(target_section, 1)
            new_content = parts[0] + target_section + rule_text + parts[1]
        else:
            new_content = content + "\n" + rule_text
    with open(rules_path, "w", encoding="utf-8") as f:
        f.write(new_content)
    return True

# --- 1. Antigravity ---
print("1. Antigravity:")
gemini_config = os.path.expanduser("~/.gemini/config/mcp_config.json")
def update_gemini(data):
    servers = data.setdefault("mcpServers", {})
    desired = mcp_stdio_entry({"command": eg_bin, "args": ["mcp"]})
    if servers.get("engram") != desired:
        servers["engram"] = desired
        return True
    return False
if update_json_file(gemini_config, update_gemini):
    print("  ├─ Updated ~/.gemini/config/mcp_config.json")
else:
    print("  ├─ ~/.gemini/config/mcp_config.json already up-to-date")

# Mirror to antigravity appDataDir mcp_config.json if dir exists
anti_mcp = os.path.expanduser("~/.gemini/antigravity/mcp_config.json")
if os.path.exists(os.path.dirname(anti_mcp)):
    update_json_file(anti_mcp, update_gemini)
    print("  ├─ Synced ~/.gemini/antigravity/mcp_config.json")

# Generate Antigravity lazy-loaded MCP schemas in ~/.gemini/antigravity/mcp/engram
anti_mcp_schemas = os.path.expanduser("~/.gemini/antigravity/mcp/engram")
try:
    import subprocess
    proc = subprocess.Popen(
        [eg_bin, "mcp"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True
    )
    init_req = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "setup", "version": "1.0"}}}) + "\n"
    list_req = json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}) + "\n"
    proc.stdin.write(init_req)
    proc.stdin.write(list_req)
    proc.stdin.flush()
    proc.stdout.readline()
    list_line = proc.stdout.readline()
    proc.terminate()
    tools_data = json.loads(list_line).get("result", {}).get("tools", [])
    if tools_data:
        os.makedirs(anti_mcp_schemas, exist_ok=True)
        expected_files = {f"{t['name']}.json" for t in tools_data}
        for existing in os.listdir(anti_mcp_schemas):
            if existing.endswith(".json") and existing not in expected_files:
                os.remove(os.path.join(anti_mcp_schemas, existing))
        for t in tools_data:
            params = t.get("inputSchema", {})
            if "$schema" not in params:
                params["$schema"] = "https://json-schema.org/draft/2020-12/schema"
            with open(os.path.join(anti_mcp_schemas, f"{t['name']}.json"), "w", encoding="utf-8") as f:
                json.dump({"name": t["name"], "description": t.get("description", ""), "parameters": params}, f, indent=2)
        with open(os.path.join(anti_mcp_schemas, "instructions.md"), "w", encoding="utf-8") as f:
            f.write(
                "# engram (eg) Best Practices\n\n"
                "Prefer MCP `engram` tools over shell CLI calls (pass `root` with the repo path if the host did not initialize `rootUri` or `roots/list`):\n"
                "- **Pre-Task**: `mem_query` with `terms` or `ref` (`limit: 5`, `max_bytes: 2048`); `mem_touch` verified `[modified-ref]` notes.\n"
                "- **Navigation**: `context` (`body: true`, `max_lines: 80`), `callers`, and `callees` take exact symbol names; `symbols` and `imports` take repo-relative paths; `search` handles keywords.\n"
                "- **Post-Edit**: `reuse` scoped to edited `paths` with `judge: true`; `impact` with `diff: true, co_change: true` to select affected tests; run `build` when stale.\n"
            )
        print(f"  ├─ Generated {len(tools_data)} MCP tool schemas in ~/.gemini/antigravity/mcp/engram/")

        # Grant Antigravity MCP execution permissions in ~/.gemini/config/config.json
        anti_config_json = os.path.expanduser("~/.gemini/config/config.json")
        if os.path.exists(anti_config_json):
            def update_grants(data):
                grants = data.setdefault("userSettings", {}).setdefault("globalPermissionGrants", {}).setdefault("allow", [])
                needed = ["mcp(engram/*)"] + [f"mcp(engram/{t['name']})" for t in tools_data]
                mod = False
                for g in needed:
                    if g not in grants:
                        grants.append(g)
                        mod = True
                return mod
            if update_json_file(anti_config_json, update_grants):
                print("  ├─ Granted MCP execution permissions in ~/.gemini/config/config.json")
except Exception as e:
    print(f"  [warn] Could not generate Antigravity MCP schemas: {e}")

if deploy_skill(os.path.expanduser("~/.gemini/config/skills/engram-first")):
    print("  ├─ Deployed engram-first skill to ~/.gemini/config/skills/engram-first/")

if inject_rule(os.path.expanduser("~/.gemini/GEMINI.md")):
    print("  └─ Injected Code Navigation Invariant into ~/.gemini/GEMINI.md")

def upsert_toml_engram(toml_path):
    content = open(toml_path, "r", encoding="utf-8").read()
    out_lines = []
    skip = False
    for line in content.splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("["):
            skip = stripped in ("[mcp_servers.engram]", "[mcp_servers.engram.env]")
        if not skip:
            out_lines.append(line)
    new_content = "".join(out_lines).rstrip()
    mcp_block = (
        "\n\n[mcp_servers.engram]\n"
        f'command = "{eg_bin}"\n'
        'args = ["mcp", "--compact"]\n'
        "enabled = true\n"
    )
    if judge_env:
        mcp_block += "[mcp_servers.engram.env]\n"
        for k, v in judge_env.items():
            mcp_block += f'{k} = "{v}"\n'
    updated = (new_content + mcp_block) if new_content else mcp_block.lstrip("\n")
    if updated != content:
        with open(toml_path, "w", encoding="utf-8") as f:
            f.write(updated)
        return True
    return False

# --- 2. Grok Build ---
grok_dir = os.path.expanduser("~/.grok")
if os.path.exists(grok_dir):
    print("2. Grok Build:")
    grok_toml = os.path.join(grok_dir, "config.toml")
    if os.path.exists(grok_toml):
        if upsert_toml_engram(grok_toml):
            print("  ├─ Updated engram in ~/.grok/config.toml")
        else:
            print("  ├─ ~/.grok/config.toml already up-to-date")
    if os.path.exists(os.path.join(grok_dir, "skills")):
        deploy_skill(os.path.join(grok_dir, "skills", "engram-first"))
        print("  ├─ Deployed engram-first skill to ~/.grok/skills/engram-first/")
    if inject_rule(os.path.join(grok_dir, "AGENTS.md")):
        print("  └─ Injected Code Navigation Invariant into ~/.grok/AGENTS.md")

# --- 3. Zcode ---
zcode_dir = os.path.expanduser("~/.zcode")
if os.path.exists(zcode_dir):
    print("3. Zcode:")
    zcode_cfg = os.path.join(zcode_dir, "cli", "config.json")
    def update_zcode(data):
        mcp = data.setdefault("mcp", {})
        servers = mcp.setdefault("servers", {})
        desired = mcp_stdio_entry({
            "type": "stdio",
            "command": eg_bin,
            "args": ["mcp", "--compact"],
        })
        changed = False
        if servers.get("engram") != desired:
            servers["engram"] = desired
            changed = True
        hooks = data.setdefault("hooks", {}).setdefault("events", {})
        zcode_hook_cmd = (
            f"test -f .engram/index.db && "
            f"test -n \"$(git status --porcelain 2>/dev/null)\" && "
            f"{eg_bin} build >/dev/null 2>&1 || true"
        )
        desired_hook = [{"command": zcode_hook_cmd}]
        if hooks.get("UserPromptSubmit") != desired_hook:
            hooks["UserPromptSubmit"] = desired_hook
            changed = True
        return changed
    if os.path.exists(os.path.dirname(zcode_cfg)):
        update_json_file(zcode_cfg, update_zcode)
        print("  ├─ Updated ~/.zcode/cli/config.json")
    if os.path.exists(os.path.join(zcode_dir, "skills")):
        deploy_skill(os.path.join(zcode_dir, "skills", "engram-first"))
        print("  ├─ Deployed engram-first skill to ~/.zcode/skills/engram-first/")
    if inject_rule(os.path.join(zcode_dir, "AGENTS.md")):
        print("  └─ Injected Code Navigation Invariant into ~/.zcode/AGENTS.md")

# --- 4. OpenCode ---
opencode_dir = os.path.expanduser("~/.config/opencode")
if os.path.exists(opencode_dir):
    print("4. OpenCode:")
    opencode_json = os.path.join(opencode_dir, "opencode.json")
    def update_opencode(data):
        mcp = data.setdefault("mcp", {})
        changed = False
        # OpenCode v2 expects mcp.<name> directly (not mcp.servers.<name>) and "environment".
        if isinstance(mcp.get("servers"), dict):
            legacy_servers = mcp.pop("servers")
            for k, v in legacy_servers.items():
                if k != "engram" and k not in mcp:
                    mcp[k] = v
            changed = True
        desired = {
            "type": "local",
            "command": [eg_bin, "mcp", "--compact"],
        }
        if judge_env:
            desired["environment"] = dict(judge_env)
        if mcp.get("engram") != desired:
            mcp["engram"] = desired
            changed = True
        return changed
    if update_json_file(opencode_json, update_opencode):
        print("  ├─ Updated ~/.config/opencode/opencode.json")
    else:
        print("  ├─ ~/.config/opencode/opencode.json already configured")
    if inject_rule(os.path.join(opencode_dir, "AGENTS.md")):
        print("  └─ Injected Code Navigation Invariant into ~/.config/opencode/AGENTS.md")

# --- 5. Zed ---
zed_dir = os.path.expanduser("~/.config/zed")
if os.path.exists(zed_dir):
    print("5. Zed:")
    zed_settings = os.path.join(zed_dir, "settings.json")
    if os.path.exists(zed_settings):
        def update_zed(data):
            ctx = data.setdefault("context_servers", {})
            desired = mcp_stdio_entry({"command": eg_bin, "args": ["mcp", "--compact"]})
            if ctx.get("engram") != desired:
                ctx["engram"] = desired
                return True
            return False
        if update_json_file(zed_settings, update_zed):
            print("  └─ Updated engram context_server in ~/.config/zed/settings.json")
        else:
            print("  └─ ~/.config/zed/settings.json already up-to-date")

# --- 6. Claude Code (CLI) & Claude Desktop ---
claude_json = os.path.expanduser("~/.claude.json")
if os.path.exists(claude_json):
    print("6. Claude Code (CLI):")
    def update_claude_cli(data):
        servers = data.setdefault("mcpServers", {})
        desired = mcp_stdio_entry({"command": eg_bin, "args": ["mcp", "--compact"]})
        if servers.get("engram") != desired:
            servers["engram"] = desired
            return True
        return False
    if update_json_file(claude_json, update_claude_cli):
        print("  ├─ Configured engram in ~/.claude.json")
    else:
        print("  ├─ ~/.claude.json already up-to-date")
    claude_dir = os.path.expanduser("~/.claude")
    deploy_skill(os.path.join(claude_dir, "skills", "engram-first"))
    print("  ├─ Deployed engram-first skill to ~/.claude/skills/engram-first/")
    claude_md = os.path.join(claude_dir, "CLAUDE.md")
    if not os.path.exists(claude_md):
        with open(claude_md, "w", encoding="utf-8") as cf:
            cf.write("# Claude Code Global Rules\n")
    inject_rule(claude_md)
    print("  └─ Injected Code Navigation Invariant into ~/.claude/CLAUDE.md")

claude_desktop_dir = os.path.expanduser("~/Library/Application Support/Claude")
if os.path.exists(claude_desktop_dir):
    claude_cfg = os.path.join(claude_desktop_dir, "claude_desktop_config.json")
    def update_claude_desktop(data):
        servers = data.setdefault("mcpServers", {})
        desired = mcp_stdio_entry({"command": eg_bin, "args": ["mcp", "--compact"]})
        if servers.get("engram") != desired:
            servers["engram"] = desired
            return True
        return False
    update_json_file(claude_cfg, update_claude_desktop)
    print("  └─ Configured Claude Desktop in claude_desktop_config.json")

# --- 7. OpenAI Codex ---
codex_dir = os.path.expanduser("~/.codex")
if os.path.exists(codex_dir):
    print("7. OpenAI Codex:")
    codex_toml = os.path.join(codex_dir, "config.toml")
    if os.path.exists(codex_toml):
        if upsert_toml_engram(codex_toml):
            print("  ├─ Updated engram in ~/.codex/config.toml")
        else:
            print("  ├─ ~/.codex/config.toml already up-to-date")
    deploy_skill(os.path.join(codex_dir, "skills", "engram-first"))
    print("  ├─ Deployed engram-first skill to ~/.codex/skills/engram-first/")
    inject_rule(os.path.join(codex_dir, "AGENTS.md"))
    print("  └─ Injected Code Navigation Invariant into ~/.codex/AGENTS.md")

# --- Purge legacy MCP entries ---
LEGACY_MCP_NAME = "agent-weave"

def _servers_node(data, path_keys):
    node = data
    for key in path_keys:
        if not isinstance(node, dict):
            return None
        node = node.get(key)
    return node if isinstance(node, dict) else None

def purge_legacy_json(path):
    if not os.path.exists(path) or os.path.getsize(path) == 0:
        return False
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.loads(strip_jsonc_comments(f.read()))
    except Exception:
        return False
    changed = False
    for path_keys in (("mcpServers",), ("mcp", "servers"), ("mcp",), ("context_servers",)):
        servers = _servers_node(data, path_keys)
        if servers is None:
            continue
        if LEGACY_MCP_NAME in servers:
            del servers[LEGACY_MCP_NAME]
            changed = True
    if changed:
        with open(path, "w", encoding="utf-8") as f:
            json.dump(data, f, indent=2)
            f.write("\n")
    return changed

for cfg in (
    gemini_config,
    anti_mcp,
    os.path.expanduser("~/.zcode/cli/config.json"),
    os.path.expanduser("~/.config/opencode/opencode.json"),
    os.path.expanduser("~/.config/zed/settings.json"),
    claude_json,
):
    if purge_legacy_json(cfg):
        print(f"  ├─ Purged legacy {LEGACY_MCP_NAME} entry from {cfg}")

def purge_legacy_toml(path):
    if not os.path.exists(path):
        return False
    try:
        with open(path, "r", encoding="utf-8") as f:
            lines = f.readlines()
    except Exception:
        return False
    new_lines = []
    skip = False
    changed = False
    for line in lines:
        if line.strip() == f"[mcp_servers.{LEGACY_MCP_NAME}]":
            skip = True
            changed = True
            continue
        if skip:
            if line.startswith("["):
                skip = False
                new_lines.append(line)
            continue
        new_lines.append(line)
    if changed:
        with open(path, "w", encoding="utf-8") as f:
            f.writelines(new_lines)
    return changed

for cfg in (os.path.expanduser("~/.grok/config.toml"), os.path.expanduser("~/.codex/config.toml")):
    if purge_legacy_toml(cfg):
        print(f"  ├─ Purged legacy {LEGACY_MCP_NAME} entry from {cfg}")
PYEOF

# 3b. Post-Install Verification Gate
log_info "Verifying MCP handshake and configured agent schemas..."
python3 - <<'VERIFY_EOF'
import json
import os
import shutil
import subprocess
import sys

eg_bin = os.path.expanduser("~/.cargo/bin/eg")
failures = []
checked = 0

def ok(msg):
    print(f"  [ok]   {msg}")

def fail(msg):
    failures.append(msg)
    print(f"  [fail] {msg}", file=sys.stderr)

def strip_jsonc(text):
    out, i, in_str, esc, n = [], 0, False, False, len(text)
    while i < n:
        ch = text[i]
        if in_str:
            out.append(ch)
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
            i += 1
        elif ch == '"':
            in_str = True
            out.append(ch)
            i += 1
        elif ch == "/" and i + 1 < n and text[i + 1] == "/":
            i += 2
            while i < n and text[i] != "\n":
                i += 1
        elif ch == "/" and i + 1 < n and text[i + 1] == "*":
            i += 2
            while i + 1 < n and not (text[i] == "*" and text[i + 1] == "/"):
                i += 1
            i += 2
        else:
            out.append(ch)
            i += 1
    cleaned = "".join(out)
    # Strip JSONC trailing commas before `}` or `]` outside string literals.
    final, j, in_s, esc2, m = [], 0, False, False, len(cleaned)
    while j < m:
        c = cleaned[j]
        if in_s:
            final.append(c)
            if esc2:
                esc2 = False
            elif c == "\\":
                esc2 = True
            elif c == '"':
                in_s = False
            j += 1
        elif c == '"':
            in_s = True
            final.append(c)
            j += 1
        elif c == ",":
            k = j + 1
            while k < m and cleaned[k] in " \t\r\n":
                k += 1
            if k < m and cleaned[k] in "}]":
                j += 1
                continue
            final.append(c)
            j += 1
        else:
            final.append(c)
            j += 1
    return "".join(final)

def load_json(path):
    with open(path, "r", encoding="utf-8") as f:
        return json.loads(strip_jsonc(f.read()))

def has_rule(path):
    if not os.path.exists(path):
        return False
    with open(path, "r", encoding="utf-8") as f:
        return "- **Code Navigation Invariant**:" in f.read()

# 1. MCP stdio handshake smoke test (default 13 core + --compact 10 tools)
for mode_label, mcp_args, expected_count in [("default", ["mcp"], 13), ("compact", ["mcp", "--compact"], 10)]:
    try:
        proc = subprocess.Popen(
            [eg_bin, *mcp_args],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        reqs = (
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "install-verify", "version": "1.0"}}}) + "\n"
            + json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}) + "\n"
        )
        out, err = proc.communicate(reqs, timeout=10)
        lines = [json.loads(l) for l in out.splitlines() if l.strip()]
        init_res = next((l.get("result", {}) for l in lines if l.get("id") == 1), {})
        tools_res = next((l.get("result", {}).get("tools", []) for l in lines if l.get("id") == 2), [])
        srv_name = init_res.get("serverInfo", {}).get("name")
        if srv_name == "engram" and len(tools_res) == expected_count:
            ok(f"MCP handshake {mode_label} ({srv_name}, {len(tools_res)} tools)")
        else:
            fail(f"MCP handshake {mode_label} unexpected response: server={srv_name}, tools={len(tools_res)}, err={err.strip()}")
    except Exception as e:
        fail(f"MCP handshake {mode_label} failed: {e}")

# 2. Antigravity
gemini_cfg = os.path.expanduser("~/.gemini/config/mcp_config.json")
if os.path.exists(os.path.dirname(gemini_cfg)):
    checked += 1
    try:
        d = load_json(gemini_cfg)
        entry = d.get("mcpServers", {}).get("engram", {})
        if entry.get("command") == eg_bin and entry.get("args") == ["mcp"]:
            ok("Antigravity mcp_config.json")
        else:
            fail(f"Antigravity mcp_config.json missing valid engram entry: {entry}")
    except Exception as e:
        fail(f"Antigravity mcp_config.json invalid JSON: {e}")
    anti_schemas = os.path.expanduser("~/.gemini/antigravity/mcp/engram")
    if os.path.isdir(anti_schemas):
        count = len([f for f in os.listdir(anti_schemas) if f.endswith(".json")])
        if count == 13:
            ok(f"Antigravity lazy schemas ({count} core tools)")
        else:
            fail(f"Antigravity lazy schemas unexpected count ({count} != 13)")

# 3. Zcode
zcode_dir = os.path.expanduser("~/.zcode")
if os.path.exists(zcode_dir):
    checked += 1
    zcode_cfg = os.path.join(zcode_dir, "cli", "config.json")
    try:
        d = load_json(zcode_cfg)
        entry = d.get("mcp", {}).get("servers", {}).get("engram", {})
        if entry.get("type") == "stdio" and entry.get("command") == eg_bin:
            ok("Zcode mcp.servers.engram (type=stdio)")
        else:
            fail(f"Zcode mcp.servers.engram invalid: {entry}")
        events = d.get("hooks", {}).get("events", {})
        if isinstance(events, dict):
            bad_events = [k for k, v in events.items() if not isinstance(v, list)]
            if bad_events:
                fail(f"Zcode hooks.events.{','.join(bad_events)} must be array")
            elif events:
                ok(f"Zcode hooks.events schema ({len(events)} event(s))")
    except Exception as e:
        fail(f"Zcode config.json invalid: {e}")
    if os.path.exists(os.path.join(zcode_dir, "AGENTS.md")) and not has_rule(os.path.join(zcode_dir, "AGENTS.md")):
        fail("Zcode ~/.zcode/AGENTS.md missing Code Navigation Invariant")

# 4. OpenCode
opencode_dir = os.path.expanduser("~/.config/opencode")
if os.path.exists(opencode_dir):
    checked += 1
    oc_cfg = os.path.join(opencode_dir, "opencode.json")
    try:
        d = load_json(oc_cfg)
        mcp = d.get("mcp", {})
        entry = mcp.get("engram", {})
        if "servers" in mcp and isinstance(mcp["servers"], dict) and "engram" in mcp["servers"]:
            fail("OpenCode opencode.json still nests engram under mcp.servers")
        elif entry.get("type") == "local" and entry.get("command") == [eg_bin, "mcp", "--compact"] and "env" not in entry:
            ok("OpenCode opencode.json schema")
        else:
            fail(f"OpenCode opencode.json invalid engram entry: {entry}")
    except Exception as e:
        fail(f"OpenCode opencode.json invalid JSON: {e}")
    if shutil.which("opencode"):
        try:
            res = subprocess.run(["opencode", "mcp", "list"], capture_output=True, text=True, timeout=15)
            combined = (res.stdout + res.stderr).strip()
            if "engram" in combined and "No MCP servers configured" not in combined:
                ok("OpenCode CLI: engram recognized by `opencode mcp list`")
            else:
                fail(f"OpenCode CLI `opencode mcp list` did not recognize engram: {combined}")
        except Exception as e:
            fail(f"OpenCode CLI check failed: {e}")
    if os.path.exists(os.path.join(opencode_dir, "AGENTS.md")) and not has_rule(os.path.join(opencode_dir, "AGENTS.md")):
        fail("OpenCode ~/.config/opencode/AGENTS.md missing Code Navigation Invariant")

# 5. Claude Code / Codex / Grok / Zed
claude_json = os.path.expanduser("~/.claude.json")
if os.path.exists(claude_json):
    checked += 1
    try:
        d = load_json(claude_json)
        if d.get("mcpServers", {}).get("engram", {}).get("command") == eg_bin:
            ok("Claude Code ~/.claude.json")
        else:
            fail("Claude Code ~/.claude.json missing engram entry")
    except Exception as e:
        fail(f"Claude Code ~/.claude.json invalid JSON: {e}")

for label, toml_path in [
    ("Grok Build", os.path.expanduser("~/.grok/config.toml")),
    ("OpenAI Codex", os.path.expanduser("~/.codex/config.toml")),
]:
    if os.path.exists(toml_path):
        checked += 1
        txt = open(toml_path, "r", encoding="utf-8").read()
        if "[mcp_servers.engram]" in txt and eg_bin in txt:
            ok(f"{label} {toml_path}")
        else:
            fail(f"{label} {toml_path} missing [mcp_servers.engram]")

zed_cfg = os.path.expanduser("~/.config/zed/settings.json")
if os.path.exists(zed_cfg):
    checked += 1
    try:
        d = load_json(zed_cfg)
        entry = d.get("context_servers", {}).get("engram", {})
        if entry.get("command") == eg_bin and entry.get("args") == ["mcp", "--compact"]:
            ok("Zed ~/.config/zed/settings.json")
        else:
            fail(f"Zed ~/.config/zed/settings.json invalid engram entry: {entry}")
    except Exception as e:
        fail(f"Zed ~/.config/zed/settings.json invalid JSON/JSONC: {e}")

if failures:
    print(f"\nVerification failed ({len(failures)} error(s)) across {checked} configured agent(s).", file=sys.stderr)
    sys.exit(1)
print(f"All verification checks passed ({checked} agent(s) checked).")
VERIFY_EOF

# 4. Local Workspace Index
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  log_info "Building local repository index (.engram/index.db)..."
  "$HOME/.cargo/bin/eg" build
fi

# 5. Global Telemetry Sanity Check
log_info "Verifying global telemetry (~/.engram/usage.log)..."
"$HOME/.cargo/bin/eg" usage --global

# 6. Warn on stale running `eg mcp` processes
if command -v pgrep >/dev/null 2>&1; then
  STALE_PIDS=$(pgrep -f "eg mcp" 2>/dev/null || true)
  if [ -n "$STALE_PIDS" ]; then
    log_warn "Detected running 'eg mcp' process(es): $(echo "$STALE_PIDS" | tr '\n' ' '). Restart your IDE/agent host to load the updated binary and schemas."
  fi
fi

echo ""
log_ok "Installation and agent configuration completed successfully!"
echo -e "${BOLD}Operational Commands:${RESET}"
echo "  • eg dashboard         Launch native live streaming Web SSE dashboard (http://localhost:7890)"
echo "  • eg monitor           Stream live query events in terminal (ANSI stream)"
echo "  • eg-dashboard         Shortcut to launch native web dashboard"
echo "  • eg usage --global    Print machine-wide telemetry & token savings summary"
