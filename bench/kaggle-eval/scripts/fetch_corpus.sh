#!/usr/bin/env bash
# Clone the pinned evaluation corpus. Offline tooling only: not part of the eg build.
set -euo pipefail

REPO_URL="https://github.com/python-attrs/cattrs.git"
REPO_SHA="150d96fa9ed27bafd5e7be744e236e6e1efc214d"
DEST="${1:-corpus/cattrs}"

if [ -d "$DEST/.git" ]; then
  echo "corpus already present: $DEST ($(git -C "$DEST" rev-parse --short HEAD))"
  exit 0
fi

mkdir -p "$(dirname "$DEST")"
git clone --depth 50 "$REPO_URL" "$DEST"
git -C "$DEST" checkout --detach "$REPO_SHA"
echo "pinned: $REPO_URL@$REPO_SHA"
