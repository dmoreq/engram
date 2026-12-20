#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
HIST_DIR="$ROOT/corpus-history"
mkdir -p "$HIST_DIR"

fetch_repo() {
  local name="$1"
  local url="$2"
  local sha="$3"
  local target="$HIST_DIR/$name"

  if [ -d "$target/.git" ]; then
    local cur
    cur="$(git -C "$target" rev-parse HEAD 2>/dev/null || true)"
    local cnt
    cnt="$(git -C "$target" rev-list --count HEAD 2>/dev/null || echo 0)"
    if [ "$cur" = "$sha" ] && [ "$cnt" -ge 300 ]; then
      echo "$name: already at $sha ($cnt commits)"
      return 0
    fi
    rm -rf "$target"
  fi

  echo "Fetching $name ($sha, depth=500)..."
  git init -q "$target"
  git -C "$target" remote add origin "$url"
  git -C "$target" fetch --depth 500 origin "$sha"
  git -C "$target" checkout -q "$sha"
  local cnt
  cnt="$(git -C "$target" rev-list --count HEAD)"
  local actual
  actual="$(git -C "$target" rev-parse HEAD)"
  if [ "$actual" != "$sha" ]; then
    echo "ERROR: $name HEAD $actual != expected $sha" >&2
    exit 1
  fi
  if [ "$cnt" -lt 300 ]; then
    echo "ERROR: $name commit count $cnt < 300" >&2
    exit 1
  fi
  echo "$name: OK ($actual, $cnt commits)"
}

fetch_repo "cattrs" "https://github.com/python-attrs/cattrs.git" "150d96fa9ed27bafd5e7be744e236e6e1efc214d"
fetch_repo "clap" "https://github.com/clap-rs/clap.git" "275db34ea9ac56b0f07bba784ab77a535bb492cc"
fetch_repo "zod" "https://github.com/colinhacks/zod.git" "4690a905c2364ec0be6293ff663bc61a903b6184"
