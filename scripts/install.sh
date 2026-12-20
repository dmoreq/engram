#!/usr/bin/env bash
# install.sh — Production build, symlink installation, and multi-agent setup for engram (eg)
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
INSTALL_HOOKS=1
MINIMAL=0

usage() {
  cat <<EOF
Usage: ./scripts/install.sh [OPTIONS]

Options:
  --bin-only     Compile and install binary/scripts only; do not modify agent configurations.
  --skip-build   Use the existing release binary or eg on PATH.
  --minimal      Build without the in-process judge feature (--no-default-features).
  --no-hooks     Do not install the Antigravity PostToolUse auto-build hook.
  -h, --help     Show this help message.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin-only) BIN_ONLY=1; shift ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --minimal) MINIMAL=1; shift ;;
    --no-hooks) INSTALL_HOOKS=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) log_err "Unknown argument: $1"; usage >&2; exit 1 ;;
  esac
done

if [[ $BIN_ONLY -eq 0 ]] && ! command -v python3 >/dev/null 2>&1; then
  log_err "python3 is required to configure agents. Install Python 3 or use --bin-only."
  exit 1
fi

PATH_EG=""
if [[ $SKIP_BUILD -eq 1 ]] && PATH_EG="$(type -P eg)"; then
  [[ "$PATH_EG" = /* ]] || PATH_EG="$PWD/$PATH_EG"
fi

cd "$REPO_ROOT"

# 1. Compile release binary
if [[ $SKIP_BUILD -eq 0 ]]; then
  log_info "Compiling release binary with cargo..."
  if ! command -v cargo >/dev/null 2>&1; then
    log_err "cargo not found in PATH. Please install Rust 1.90+."
    exit 1
  fi
  if [[ $MINIMAL -eq 1 ]]; then
    cargo build --release --locked --no-default-features
  else
    cargo build --release --locked --features judge
  fi
fi

RELEASE_BIN="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/release/eg"
# 2. Install a local release build or use the packaged binary already on PATH.
if [[ -f "$RELEASE_BIN" ]]; then
  EG_BIN="$HOME/.cargo/bin/eg"
  log_info "Installing eg into ~/.cargo/bin and linking it from ~/.local/bin..."
  mkdir -p "$HOME/.cargo/bin" "$HOME/.local/bin"
  cp "$RELEASE_BIN" "$EG_BIN.tmp"
  chmod +x "$EG_BIN.tmp"
  rm -f "$EG_BIN"
  mv -f "$EG_BIN.tmp" "$EG_BIN"
  if command -v codesign >/dev/null 2>&1; then
    codesign -s - -f "$EG_BIN" >/dev/null 2>&1 || true
  fi
  ln -sf "$EG_BIN" "$HOME/.local/bin/eg"
elif [[ -n "$PATH_EG" ]]; then
  EG_BIN="$PATH_EG"
  log_info "Using existing eg on PATH: $EG_BIN"
else
  log_err "Release binary not found at $RELEASE_BIN. Build it or use --skip-build with eg on PATH."
  exit 1
fi

mkdir -p "$HOME/.local/bin"
DASHBOARD_SRC="$REPO_ROOT/scripts/eg-dashboard"
if [[ -f "$DASHBOARD_SRC" ]]; then
  chmod +x "$DASHBOARD_SRC"
  ln -sf "$DASHBOARD_SRC" "$HOME/.local/bin/eg-dashboard"
fi

mkdir -p "$HOME/.engram" "$HOME/.engram/judge/models"
chmod 700 "$HOME/.engram" "$HOME/.engram/judge" 2>/dev/null || true

if [[ -f "$HOME/.engram/judge/models/index.json" ]]; then
  log_ok "Detected in-process judge models at $HOME/.engram/judge/models/index.json"
else
  log_warn "No registry at ~/.engram/judge/models/index.json — eg reuse --deep and semantic search degrade to static/lexical output."
fi

if ! version="$("$EG_BIN" --version)"; then
  log_err "Could not run $EG_BIN --version"
  exit 1
fi
log_ok "Verified CLI: $version"

if [[ $BIN_ONLY -eq 1 ]]; then
  log_ok "Completed binary-only installation."
  exit 0
fi

for rc in "$HOME/.zshrc" "$HOME/.bashrc"; do
  if [[ -f "$rc" && ! -L "$rc" ]] && ! grep -q 'EG_ENGRAM_MODELS' "$rc"; then
    printf '\nexport EG_ENGRAM_MODELS="$HOME/.engram/judge/models"\n' >> "$rc"
  fi
done

# 3. Configure & verify active coding agents
log_info "Configuring and verifying active coding agents (MCP servers, skills, and routing rules)..."

EG_BIN="$EG_BIN" EG_INSTALL_HOOKS="$INSTALL_HOOKS" python3 - <<'PYEOF'
import json
import os
import shlex
import shutil
import subprocess
import sys

def _safe_abs_env(name, default_path):
    raw = os.environ.get(name) or default_path
    if not os.path.isabs(raw) or any(c in raw for c in ("\n", "\r", "\0")):
        return default_path
    return raw

eg_bin = os.environ["EG_BIN"]
toml_command = f"command = {json.dumps(eg_bin, ensure_ascii=False)}"
has_gemini = os.path.isdir(os.path.expanduser("~/.gemini"))
repo_root = os.getcwd()
skill_source = os.path.join(repo_root, "skills", "engram-first", "SKILL.md")

judge_models = _safe_abs_env("EG_ENGRAM_MODELS", os.path.expanduser("~/.engram/judge/models"))
judge_env = {}
if os.path.isfile(os.path.join(judge_models, "index.json")):
    judge_env["EG_ENGRAM_MODELS"] = judge_models

# Every MCP registration starts `eg mcp` with the lazy-build gate on, so a
# repository without an index is indexed by its first tool call. Judge values
# keep their resolved paths and ride in the same per-host env block.
mcp_env = {"EG_AUTO_BUILD": "1"}
mcp_env.update(judge_env)

def mcp_entry(base):
    entry = dict(base)
    entry["env"] = dict(mcp_env)
    return entry

RULE_MARKER = "- **Code Navigation Invariant**:"
RULE_TEXT = (
    "- **Code Navigation Invariant**:\n"
    "  When locating callers, callees, the impact of a change, a symbol's surroundings, "
    "a file's imports, or searching existing helpers, query `eg` (prefer MCP `engram` tools when configured, else CLI `eg`) "
    "first before reading entire source files or running broad greps. Pass `root` (repo path) on MCP calls if the host did not initialize `rootUri` or `roots/list`. "
    "Use `context` (`body: true`, `max_lines: 80`, `hops: 1|2`) or `path:line` slices instead of full-file reads, and `symbols` (`ranked: true`, `seed`, `diff`, `max_tokens: 1200`) for Turn-1 architectural orientation. On `--compact` MCP hosts, `mem_get`, `compact`, and `max_bytes` are built in; use CLI `eg callees`, `eg imports`, and `eg mem touch <key>` when needed.\n"
    "  - **Pillar 0 (Directives)**: When the user corrects behavior or states a lasting preference, persist it via `mem_write` (`kind: \"directive\"`, `global: true` or local, `tags` = `always` or `report`/`design`/`ui`/`code`/`test`/`benchmark`/`schema`/`docs`/`git`, `body` with `DO: ...` and `AVOID: ...` lines).\n"
    "  - **Pre-Task**: Call `mem_query` (`{\"terms\": \"...\", \"limit\": 5, \"max_bytes\": 2048, \"compact\": true}`, `{\"ref\": \"...\"}`, or `{\"all\": true, \"limit\": 10, \"max_bytes\": 2048}`; CLI: `eg mem query \"<terms>\" --limit 5 --max-bytes 2048`) first; cite matching decisions/gotchas/directives, and verify + `eg mem touch <key>` (`mem_touch` on full MCP) any `[stale-ref]` note before relying on it.\n"
    "  - **Pre-Write / Post-Edit**: Call `search` (`{\"terms\": \"...\"}`; CLI: `eg search '<terms>'`) before authoring helpers; after edits, call `reuse` (`{\"paths\": [\"<edited_files>\"], \"deep\": true}`; CLI: `eg reuse <edited_files> --deep`), record `reuse-allow/<target>-><canonical>` via `mem_write` (`confirm: true`) for intentional exceptions, and run `impact` (`{\"diff\": true, \"co_change\": true}`; CLI: `eg impact --diff --co-change`) to select affected tests and verify once before stopping.\n"
    "  - Verify matching helpers in source and call them from new code. Copy the full value after `key=` for memory follow-up calls.\n"
    "  - **Staleness & Post-Fix**: Call `build` (`{}`; CLI: `eg build`) immediately when a query warns about stale files; call `mem_write` (`{\"key\": \"...\", \"kind\": \"gotcha\", \"refs\": \"<code_path>\", \"body\": \"...\"}` where `kind` is `decision|gotcha|fact|procedure|directive`; CLI: `eg mem write <key> --kind gotcha --refs \"<code_path>\" --body ...`) before the task ends; reuse the same key to update.\n"
)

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
        elif c == '"':
            in_s = True
            final.append(c)
        elif c == ",":
            k = j + 1
            while k < m and cleaned[k] in " \t\r\n":
                k += 1
            if k < m and cleaned[k] in "}]":
                j += 1
                continue
            final.append(c)
        else:
            final.append(c)
        j += 1
    return "".join(final)

def load_json(path):
    with open(path, "r", encoding="utf-8") as f:
        return json.loads(strip_jsonc(f.read()))

def write_text_atomic(path, text):
    import tempfile
    parent = os.path.dirname(os.path.abspath(path)) or "."
    os.makedirs(parent, exist_ok=True)
    if os.path.exists(path) and os.path.getsize(path) > 0:
        bak = f"{path}.bak.{os.getpid()}"
        if not os.path.exists(bak):
            shutil.copy2(path, bak)
    fd, tmp = tempfile.mkstemp(prefix=".eg-tmp-", dir=parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(text)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)
    except Exception:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise

def update_json(path, updater):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    data = {}
    if os.path.exists(path) and os.path.getsize(path) > 0:
        try:
            data = load_json(path)
        except Exception as e:
            print(f"  [warn] Could not parse JSON at {path}: {e}")
            return False
    if updater(data):
        write_text_atomic(path, json.dumps(data, indent=2) + "\n")
        return True
    return False

def upsert_json_mcp(path, key_path, desired):
    def _upd(data):
        node = data
        for k in key_path:
            node = node.setdefault(k, {})
        if node.get("engram") != desired:
            node["engram"] = desired
            return True
        return False
    return update_json(path, _upd)

def deploy_skill(target_dir):
    if not os.path.exists(skill_source):
        return False
    os.makedirs(target_dir, exist_ok=True)
    with open(skill_source, "r", encoding="utf-8") as sf:
        content = sf.read()
    with open(os.path.join(target_dir, "SKILL.md"), "w", encoding="utf-8") as tf:
        tf.write(content)
    return True

def read_text(path):
    with open(path, "r", encoding="utf-8") as f:
        return f.read()

def inject_rule(rules_path):
    if not os.path.exists(rules_path):
        return False
    content = read_text(rules_path)
    if RULE_MARKER in content:
        lines = content.splitlines(keepends=True)
        out, idx = [], 0
        while idx < len(lines):
            if lines[idx].startswith(RULE_MARKER):
                out.append(RULE_TEXT)
                idx += 1
                while idx < len(lines) and (
                    lines[idx].startswith("  ")
                    or lines[idx].startswith("- Verify matching helpers in source")
                ):
                    idx += 1
                continue
            out.append(lines[idx])
            idx += 1
        new_content = "".join(out)
    else:
        section = "## 3. Code Quality & Verification\n"
        if section in content:
            head, tail = content.split(section, 1)
            new_content = head + section + RULE_TEXT + tail
        else:
            new_content = content + "\n" + RULE_TEXT
    if new_content != content:
        write_text_atomic(rules_path, new_content)
    return True

def upsert_toml_engram(toml_path):
    content = read_text(toml_path)
    out_lines, skip = [], False
    for line in content.splitlines(keepends=True):
        s = line.strip()
        if s.startswith("["):
            skip = s in ("[mcp_servers.engram]", "[mcp_servers.engram.env]")
        if not skip:
            out_lines.append(line)
    base = "".join(out_lines).rstrip()
    block = f'\n\n[mcp_servers.engram]\n{toml_command}\nargs = ["mcp", "--compact"]\nenabled = true\n'
    def _toml_escape(value):
        return json.dumps(str(value))[1:-1]

    block += "[mcp_servers.engram.env]\n" + "".join(
        f'{k} = "{_toml_escape(v)}"\n' for k, v in mcp_env.items()
    )
    updated = (base + block) if base else block.lstrip("\n")
    if updated != content:
        write_text_atomic(toml_path, updated)
        return True
    return False

# --- Configure JSON-based agents ---
default_mcp = mcp_entry({"command": eg_bin, "args": ["mcp"]})
compact_mcp = mcp_entry({"command": eg_bin, "args": ["mcp", "--compact"]})

gemini_cfg = os.path.expanduser("~/.gemini/config/mcp_config.json")
anti_mcp = os.path.expanduser("~/.gemini/antigravity/mcp_config.json")
install_hooks = os.environ.get("EG_INSTALL_HOOKS", "1") == "1"
hook_dst = os.path.expanduser("~/.gemini/config/hooks/eg-post-edit-build.sh")
hooks_json = os.path.expanduser("~/.gemini/config/hooks.json")
if has_gemini:
    upsert_json_mcp(gemini_cfg, ("mcpServers",), default_mcp)
    anti_plugins_dir = os.path.expanduser("~/.gemini/config/plugins")
    anti_sidebar_src = os.path.join(repo_root, "integrations", "antigravity", "engram-sidebar")
    if os.path.exists(os.path.dirname(gemini_cfg)) and os.path.isdir(anti_sidebar_src):
        os.makedirs(anti_plugins_dir, exist_ok=True)
        anti_sidebar_dst = os.path.join(anti_plugins_dir, "engram-sidebar")
        if not os.path.lexists(anti_sidebar_dst):
            os.symlink(anti_sidebar_src, anti_sidebar_dst)
    if os.path.exists(os.path.dirname(anti_mcp)):
        upsert_json_mcp(anti_mcp, ("mcpServers",), default_mcp)

    # Antigravity lazy schemas + permission grants
    anti_schemas = os.path.expanduser("~/.gemini/antigravity/mcp/engram")
    try:
        proc = subprocess.Popen([eg_bin, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        reqs = (
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "setup", "version": "1.0"}}}) + "\n"
            + json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}) + "\n"
        )
        out, _ = proc.communicate(reqs, timeout=10)
        tools_data = next((json.loads(l).get("result", {}).get("tools", []) for l in out.splitlines() if l.strip() and json.loads(l).get("id") == 2), [])
        if tools_data:
            os.makedirs(anti_schemas, exist_ok=True)
            expected = {f"{t['name']}.json" for t in tools_data}
            for old in os.listdir(anti_schemas):
                if old.endswith(".json") and old not in expected:
                    os.remove(os.path.join(anti_schemas, old))
            for t in tools_data:
                params = t.get("inputSchema", {})
                params.setdefault("$schema", "https://json-schema.org/draft/2020-12/schema")
                with open(os.path.join(anti_schemas, f"{t['name']}.json"), "w", encoding="utf-8") as f:
                    json.dump({"name": t["name"], "description": t.get("description", ""), "parameters": params}, f, indent=2)
            with open(os.path.join(anti_schemas, "instructions.md"), "w", encoding="utf-8") as f:
                f.write(
                    "# engram (eg) Best Practices\n\n"
                    "Prefer MCP `engram` tools over shell CLI calls (pass `root` with the repo path if the host did not initialize `rootUri` or `roots/list`):\n"
                    "- **Pre-Task**: `mem_query` with `terms`, `ref`, or `stale: true` (`limit: 5`, `max_bytes: 2048`, `compact: true`); verify `[stale-ref]` notes against source then `eg mem touch <key>` (`mem_touch` on full MCP) if valid or `mem_write` to update. Persist user corrections/preferences with `kind: \"directive\"` (`DO:` / `AVOID:` lines).\n"
                    "- **Navigation**: `context` (`name` or batch `names[]`, `body: true`, `max_lines: 80`, `max_bytes`, `hops`), `callers`, and `callees` take exact symbol names; `symbols` (`ranked: true`, `seed`, `diff`, `max_tokens`) and `imports` take repo-relative paths; `search` (`max_bytes`) handles keywords.\n"
                    "- **Post-Edit**: `reuse` scoped to edited `paths` with `deep: true`; `impact` with `diff: true` (`base` for branch diff, `co_change: true`) to select affected tests; run `build` when stale.\n"
                )
            anti_cfg_json = os.path.expanduser("~/.gemini/config/config.json")
            if os.path.exists(anti_cfg_json):
                def _grants(data):
                    grants = data.setdefault("userSettings", {}).setdefault("globalPermissionGrants", {}).setdefault("allow", [])
                    needed = ["mcp(engram/*)"] + [f"mcp(engram/{t['name']})" for t in tools_data]
                    mod = False
                    for g in needed:
                        if g not in grants:
                            grants.append(g)
                            mod = True
                    return mod
                update_json(anti_cfg_json, _grants)
            print(f"  ├─ Antigravity: configured MCP + {len(tools_data)} schemas")
    except Exception as e:
        print(f"  [warn] Could not generate Antigravity MCP schemas: {e}")

    deploy_skill(os.path.expanduser("~/.gemini/config/skills/engram-first"))
    inject_rule(os.path.expanduser("~/.gemini/GEMINI.md"))

    hook_src = os.path.join(os.getcwd(), "scripts", "eg-post-edit-build.sh")
    if install_hooks and os.path.exists(hook_src):
        os.makedirs(os.path.dirname(hook_dst), exist_ok=True)
        shebang, _, hook_body = read_text(hook_src).partition("\n")
        with open(hook_dst, "w", encoding="utf-8") as hook:
            hook.write(f"{shebang}\nEG_BIN={shlex.quote(eg_bin)}\n{hook_body}")
        os.chmod(hook_dst, 0o755)
        def _upd_hooks(data):
            desired = {
                "enabled": True,
                "PostToolUse": [
                    {
                        "matcher": "edit_file|write_file|replace_file_content|multi_replace_file_content",
                        "hooks": [
                            {
                                "type": "command",
                                "command": hook_dst,
                                "timeout": 10,
                            }
                        ],
                    }
                ],
            }
            if data.get("engram-auto-build") != desired:
                data["engram-auto-build"] = desired
                return True
            return False
        if update_json(hooks_json, _upd_hooks):
            print("  ├─ Antigravity: configured PostToolUse hook (engram-auto-build)")

# TOML agents (Grok, Codex)
for label, root_dir in [("Grok Build", "~/.grok"), ("OpenAI Codex", "~/.codex")]:
    d = os.path.expanduser(root_dir)
    if os.path.exists(d):
        toml_p = os.path.join(d, "config.toml")
        if os.path.exists(toml_p):
            upsert_toml_engram(toml_p)
        if os.path.exists(os.path.join(d, "skills")) or label == "OpenAI Codex":
            deploy_skill(os.path.join(d, "skills", "engram-first"))
        inject_rule(os.path.join(d, "AGENTS.md"))
        print(f"  ├─ {label}: configured")

# Zcode
zcode_dir = os.path.expanduser("~/.zcode")
if os.path.exists(zcode_dir):
    zcode_cfg = os.path.join(zcode_dir, "cli", "config.json")
    def _upd_zcode(data):
        servers = data.setdefault("mcp", {}).setdefault("servers", {})
        desired = mcp_entry({"type": "stdio", "command": eg_bin, "args": ["mcp", "--compact"]})
        changed = False
        if servers.get("engram") != desired:
            servers["engram"] = desired
            changed = True
        hooks = data.setdefault("hooks", {}).setdefault("events", {})
        cmd = f'test -f .engram/index.db && test -n "$(git status --porcelain 2>/dev/null)" && {shlex.quote(eg_bin)} build >/dev/null 2>&1 || true'
        if hooks.get("UserPromptSubmit") != [{"command": cmd}]:
            hooks["UserPromptSubmit"] = [{"command": cmd}]
            changed = True
        return changed
    if os.path.exists(os.path.dirname(zcode_cfg)):
        update_json(zcode_cfg, _upd_zcode)
    if os.path.exists(os.path.join(zcode_dir, "skills")):
        deploy_skill(os.path.join(zcode_dir, "skills", "engram-first"))
    inject_rule(os.path.join(zcode_dir, "AGENTS.md"))
    print("  ├─ Zcode: configured")

# OpenCode
oc_dir = os.path.expanduser("~/.config/opencode")
if os.path.exists(oc_dir):
    oc_json = os.path.join(oc_dir, "opencode.json")
    def _upd_oc(data):
        mcp = data.setdefault("mcp", {})
        desired = {
            "type": "local",
            "command": [eg_bin, "mcp", "--compact"],
            "environment": dict(mcp_env),
        }
        if mcp.get("engram") != desired:
            mcp["engram"] = desired
            return True
        return False
    update_json(oc_json, _upd_oc)
    deploy_skill(os.path.join(oc_dir, "skills", "engram-first"))
    inject_rule(os.path.join(oc_dir, "AGENTS.md"))
    print("  ├─ OpenCode: configured")

# Zed
zed_cfg = os.path.expanduser("~/.config/zed/settings.json")
if os.path.exists(zed_cfg):
    upsert_json_mcp(zed_cfg, ("context_servers",), compact_mcp)
    print("  ├─ Zed: configured")

# Claude Code CLI & Desktop
claude_json = os.path.expanduser("~/.claude.json")
if os.path.exists(claude_json):
    upsert_json_mcp(claude_json, ("mcpServers",), compact_mcp)
    claude_dir = os.path.expanduser("~/.claude")
    deploy_skill(os.path.join(claude_dir, "skills", "engram-first"))
    claude_md = os.path.join(claude_dir, "CLAUDE.md")
    if not os.path.exists(claude_md):
        with open(claude_md, "w", encoding="utf-8") as f:
            f.write("# Claude Code Global Rules\n")
    inject_rule(claude_md)
    print("  ├─ Claude Code: configured")

claude_desktop_dir = os.path.expanduser("~/Library/Application Support/Claude")
if os.path.exists(claude_desktop_dir):
    upsert_json_mcp(os.path.join(claude_desktop_dir, "claude_desktop_config.json"), ("mcpServers",), compact_mcp)
    print("  ├─ Claude Desktop: configured")

# Headless A4 lifecycle steering hooks for Claude Code & Codex (zero UI, copy bundle to ~/.engram/hooks/)
steer_src_dir = os.path.join(repo_root, "integrations", "hooks")
steer_dst_dir = os.path.expanduser("~/.engram/hooks")
steer_dst_mjs = os.path.join(steer_dst_dir, "steer-hook.mjs")
claude_settings_json = os.path.expanduser("~/.claude/settings.json")
codex_hooks_json = os.path.expanduser("~/.codex/hooks.json")
node_hooks_ok = False
if install_hooks and os.path.isfile(os.path.join(steer_src_dir, "steer-hook.mjs")):
    node_bin = shutil.which("node")
    if node_bin:
        try:
            ver_out = subprocess.check_output([node_bin, "-v"], text=True, timeout=5).strip().lstrip("v")
            major = int(ver_out.split(".", 1)[0])
            node_hooks_ok = major >= 18
            if not node_hooks_ok:
                print(f"  [warn] Node {ver_out} < 18; skipping Claude Code/Codex headless hooks")
        except Exception as e:
            print(f"  [warn] Could not check Node version; skipping headless hooks: {e}")
    else:
        print("  [warn] node not found; skipping Claude Code/Codex headless hooks")

if node_hooks_ok:
    shared_dst_dir = os.path.join(steer_dst_dir, "shared")
    os.makedirs(shared_dst_dir, exist_ok=True)
    for stale in os.listdir(shared_dst_dir):
        if stale.endswith(".ts"):
            os.remove(os.path.join(shared_dst_dir, stale))
    shutil.copyfile(os.path.join(steer_src_dir, "steer-hook.mjs"), steer_dst_mjs)
    os.chmod(steer_dst_mjs, 0o755)
    for mod in ("hook-core.mjs", "ledger.mjs", "steer.mjs"):
        shutil.copyfile(os.path.join(steer_src_dir, "shared", mod), os.path.join(shared_dst_dir, mod))

    def _upsert_steer_hooks(path, host, tool_matcher):
        cmd = f'node "{steer_dst_mjs}" --host {host}'
        desired_events = {
            "SessionStart": "",
            "UserPromptSubmit": "",
            "PreToolUse": tool_matcher,
            "PostToolUse": tool_matcher,
            "Stop": "",
        }
        def _upd(data):
            hooks_root = data.setdefault("hooks", {})
            changed = False
            for ev, matcher in desired_events.items():
                existing = hooks_root.get(ev, [])
                if not isinstance(existing, list):
                    existing = []
                filtered = []
                for grp in existing:
                    if not isinstance(grp, dict):
                        filtered.append(grp)
                        continue
                    subhooks = [
                        h for h in (grp.get("hooks") if isinstance(grp.get("hooks"), list) else [])
                        if not (isinstance(h, dict) and "steer-hook.mjs" in str(h.get("command", "")))
                    ]
                    if subhooks:
                        new_grp = dict(grp)
                        new_grp["hooks"] = subhooks
                        filtered.append(new_grp)
                new_grp = {
                    "matcher": matcher,
                    "hooks": [{"type": "command", "command": cmd, "timeout": 5}],
                }
                updated_list = filtered + [new_grp]
                if hooks_root.get(ev) != updated_list:
                    hooks_root[ev] = updated_list
                    changed = True
            return changed
        return update_json(path, _upd)

    if os.path.exists(os.path.expanduser("~/.claude")):
        _upsert_steer_hooks(
            claude_settings_json,
            "claude",
            "Bash|Grep|Glob|Edit|Write|MultiEdit|NotebookEdit|mcp__engram__.*",
        )
        print("  ├─ Claude Code: configured headless steering hooks (~/.claude/settings.json)")
    if os.path.exists(os.path.expanduser("~/.codex")):
        _upsert_steer_hooks(
            codex_hooks_json,
            "codex",
            "Bash|apply_patch|mcp__engram__.*",
        )
        print("  ├─ OpenAI Codex: configured headless steering hooks (~/.codex/hooks.json; run /hooks once in Codex to trust)")

# --- Post-Install Verification Gate ---
failures, checked = [], 0
def ok(m): print(f"  [ok]   {m}")
def fail(m): failures.append(m); print(f"  [fail] {m}", file=sys.stderr)

for mode_label, mcp_args, expected_count in [("default", ["mcp"], 15), ("compact", ["mcp", "--compact"], 10)]:
    try:
        proc = subprocess.Popen([eg_bin, *mcp_args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        reqs = (
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "install-verify", "version": "1.0"}}}) + "\n"
            + json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}) + "\n"
        )
        out, err = proc.communicate(reqs, timeout=10)
        lines = [json.loads(l) for l in out.splitlines() if l.strip()]
        srv = next((l.get("result", {}) for l in lines if l.get("id") == 1), {}).get("serverInfo", {}).get("name")
        tools = next((l.get("result", {}).get("tools", []) for l in lines if l.get("id") == 2), [])
        if srv == "engram" and len(tools) == expected_count:
            ok(f"MCP handshake {mode_label} ({srv}, {len(tools)} tools)")
        else:
            fail(f"MCP handshake {mode_label} failed: srv={srv}, tools={len(tools)}, err={err.strip()}")
    except Exception as e:
        fail(f"MCP handshake {mode_label} error: {e}")

for label, path, key_path, expected_args in [
    ("Antigravity", gemini_cfg, ("mcpServers", "engram"), ["mcp"]),
    ("Antigravity IDE", anti_mcp, ("mcpServers", "engram"), ["mcp"]),
    ("Zcode", os.path.expanduser("~/.zcode/cli/config.json"), ("mcp", "servers", "engram"), ["mcp", "--compact"]),
    ("Claude Code", claude_json, ("mcpServers", "engram"), ["mcp", "--compact"]),
    ("Zed", zed_cfg, ("context_servers", "engram"), ["mcp", "--compact"]),
]:
    if os.path.exists(path):
        checked += 1
        try:
            node = load_json(path)
            for k in key_path:
                node = node.get(k, {})
            if node.get("command") == eg_bin and node.get("args") == expected_args:
                if node.get("env", {}).get("EG_AUTO_BUILD") == "1":
                    ok(f"{label} {os.path.basename(path)}")
                else:
                    fail(f"{label} missing EG_AUTO_BUILD env: {node.get('env')}")
            else:
                fail(f"{label} invalid engram entry: {node}")
        except Exception as e:
            fail(f"{label} invalid JSON: {e}")

if os.path.exists(oc_dir):
    checked += 1
    try:
        oc = load_json(os.path.join(oc_dir, "opencode.json")).get("mcp", {})
        entry = oc.get("engram", {})
        if entry.get("type") == "local" and entry.get("command") == [eg_bin, "mcp", "--compact"] and entry.get("environment", {}).get("EG_AUTO_BUILD") == "1":
            ok("OpenCode opencode.json")
        else:
            fail(f"OpenCode invalid entry: {entry}")
    except Exception as e:
        fail(f"OpenCode invalid JSON: {e}")

for label, toml_p in [("Grok Build", "~/.grok/config.toml"), ("OpenAI Codex", "~/.codex/config.toml")]:
    p = os.path.expanduser(toml_p)
    if os.path.exists(p):
        checked += 1
        txt = read_text(p)
        if "[mcp_servers.engram]" in txt and 'EG_AUTO_BUILD = "1"' in txt and toml_command in txt:
            ok(f"{label} config.toml")
        else:
            fail(f"{label} missing [mcp_servers.engram] or EG_AUTO_BUILD env")

if install_hooks and os.path.exists(hooks_json):
    checked += 1
    try:
        hooks_data = load_json(hooks_json)
        if "engram-auto-build" in hooks_data and os.access(hook_dst, os.X_OK):
            smoke = subprocess.run(
                [hook_dst],
                input='{"cwd":"/tmp","toolCall":{"args":{"Path":"README.md"}}}',
                capture_output=True,
                text=True,
                timeout=5,
            )
            if smoke.returncode == 0 and smoke.stdout.strip() == "{}":
                ok("Antigravity hooks.json (engram-auto-build)")
            else:
                fail(f"Antigravity hook smoke failed: rc={smoke.returncode} out={smoke.stdout!r}")
        else:
            fail("Antigravity hooks.json missing engram-auto-build or executable script")
    except Exception as e:
        fail(f"Antigravity hooks.json invalid: {e}")

if node_hooks_ok:
    import tempfile
    for label, host, cfg_path in [
        ("Claude Code steer hooks", "claude", claude_settings_json),
        ("Codex steer hooks", "codex", codex_hooks_json),
    ]:
        if not os.path.exists(cfg_path):
            continue
        checked += 1
        try:
            cfg_txt = read_text(cfg_path)
            if "steer-hook.mjs" not in cfg_txt or not os.path.isfile(steer_dst_mjs):
                fail(f"{label} missing steer-hook.mjs registration in {cfg_path}")
                continue
            with tempfile.TemporaryDirectory(prefix="eg-hook-smoke-") as tmp_en:
                smoke_env = dict(os.environ)
                smoke_env["ENGRAM_GLOBAL_DIR"] = tmp_en
                smoke = subprocess.run(
                    ["node", steer_dst_mjs, "--host", host],
                    input='{"session_id":"install-smoke","cwd":"/tmp","hook_event_name":"SessionStart"}',
                    capture_output=True,
                    text=True,
                    timeout=5,
                    env=smoke_env,
                )
            if smoke.returncode == 0 and smoke.stdout.strip() == "{}":
                ok(f"{label} ({os.path.basename(cfg_path)})")
            else:
                fail(f"{label} smoke failed: rc={smoke.returncode} out={smoke.stdout!r} err={smoke.stderr!r}")
        except Exception as e:
            fail(f"{label} invalid config: {e}")

if failures:
    print(f"\nVerification failed ({len(failures)} error(s)) across {checked} agent(s).", file=sys.stderr)
    sys.exit(1)
print(f"All verification checks passed ({checked} agent(s) checked).")
PYEOF

# 4. Local Workspace Index & Telemetry Check
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  log_info "Building local repository index (.engram/index.db)..."
  "$EG_BIN" build
fi

log_info "Verifying global telemetry (~/.engram/usage.log)..."
"$EG_BIN" usage --global

if command -v pgrep >/dev/null 2>&1; then
  STALE_PIDS=$(pgrep -f "eg mcp" 2>/dev/null || true)
  if [ -n "$STALE_PIDS" ]; then
    log_warn "Detected running 'eg mcp' process(es): $(echo "$STALE_PIDS" | tr '\n' ' '). Restart your IDE/agent host to load the updated binary."
  fi
fi

log_ok "Installation and agent configuration completed successfully!"
