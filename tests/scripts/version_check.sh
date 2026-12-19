#!/usr/bin/env bash
# Release metadata must agree across Cargo.toml, Cargo.lock, CHANGELOG.md, and
# the pushed tag. A version that moves backwards (1.4.0 -> 1.3.4) is invisible
# to cargo, so this gate is the only place that catches it.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TAG="${1:-}"

python3 - "$ROOT" "$TAG" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
tag = sys.argv[2].strip()

lines = (root / "Cargo.toml").read_text(encoding="utf-8").splitlines()
try:
    start = lines.index("[package]") + 1
except ValueError:
    sys.exit("version_check: [package] table missing from Cargo.toml")
section = []
for line in lines[start:]:
    if line.startswith("["):
        break
    section.append(line)
version = re.search(r'(?m)^version\s*=\s*"([^"]+)"', "\n".join(section))
if not version:
    sys.exit("version_check: [package] version missing from Cargo.toml")
cargo_version = version.group(1)

lock = (root / "Cargo.lock").read_text(encoding="utf-8")
locked = re.search(
    r'(?ms)^\[\[package\]\]\s*\nname\s*=\s*"engram-index"\s*\nversion\s*=\s*"([^"]+)"',
    lock,
)
if not locked:
    sys.exit('version_check: package "engram-index" missing from Cargo.lock')
if locked.group(1) != cargo_version:
    sys.exit(
        f"version_check: Cargo.toml {cargo_version} != Cargo.lock {locked.group(1)}"
    )

changelog = (root / "CHANGELOG.md").read_text(encoding="utf-8")
released = re.findall(r"(?m)^##\s*\[(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\]", changelog)
if not released:
    sys.exit("version_check: CHANGELOG.md has no released [x.y.z] section")
if released[0] != cargo_version:
    sys.exit(
        f"version_check: Cargo.toml {cargo_version} != latest CHANGELOG {released[0]}"
        " (move [Unreleased] into a release section or bump the crate)"
    )

if tag and tag != f"v{cargo_version}":
    sys.exit(f"version_check: tag {tag} != v{cargo_version}")

print(f"version_check: ok {cargo_version}" + (f" (tag {tag})" if tag else ""))
PY
