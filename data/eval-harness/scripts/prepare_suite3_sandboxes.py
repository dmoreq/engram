#!/usr/bin/env python3
"""Prepare 24 isolated git-committed sandboxes (4 arms x 6 chains) for Suite 3."""

from __future__ import annotations

import argparse
import json
import os
import shutil
import stat
import subprocess
import sys
from pathlib import Path
from typing import Any

from harness_common import CORPORA_DIR, DEFAULT_ARMS, HARNESS_ROOT, arm_binary, run_eg

SANDBOXES_DIR = HARNESS_ROOT / "sandboxes"
SPEC_PATH = HARNESS_ROOT / "specs" / "suite3_spec.json"


def _write_wrapper(sandbox: Path, binary: Path) -> None:
    bin_dir = sandbox / ".engram-sandbox" / "bin"
    global_dir = sandbox / ".engram-sandbox" / "global"
    bin_dir.mkdir(parents=True, exist_ok=True)
    global_dir.mkdir(parents=True, exist_ok=True)
    wrapper = bin_dir / "eg"
    wrapper.write_text(
        "#!/usr/bin/env bash\n"
        "set -euo pipefail\n"
        f'export ENGRAM_GLOBAL_DIR="{global_dir}"\n'
        'export EG_AUTO_BUILD="${EG_AUTO_BUILD:-1}"\n'
        f'exec "{binary}" "$@"\n',
        encoding="utf-8",
    )
    wrapper.chmod(wrapper.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def _write_readme(sandbox: Path, arm: str, chain: dict[str, Any]) -> None:
    readme = sandbox / "SANDBOX_README.md"
    lines = [
        f"# Suite 3 Sandbox: {chain['chain_id']} (arm={arm})",
        "",
        f"- Language: `{chain['language']}`",
        f"- Test command: `{chain['test_cmd']}`",
        f"- Arm `eg` wrapper: `./.engram-sandbox/bin/eg` (`EG_AUTO_BUILD=1`, isolated `ENGRAM_GLOBAL_DIR`)",
        "",
        "## Turns",
    ]
    for t in chain["turns"]:
        lines.append(f"{t['turn']}. `{t['module']}`: {t['prompt']}")
    readme.write_text("\n".join(lines) + "\n", encoding="utf-8")


def prepare_sandbox(arm: str, chain: dict[str, Any]) -> dict[str, Any]:
    binary = arm_binary(arm)
    if not binary.exists():
        raise FileNotFoundError(f"missing binary for arm '{arm}': {binary}")

    src = CORPORA_DIR / chain["repo"]
    dst = SANDBOXES_DIR / arm / chain["chain_id"]
    if dst.exists():
        shutil.rmtree(dst)
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(src, dst, symlinks=True)

    engram_dir = dst / ".engram"
    if engram_dir.exists():
        shutil.rmtree(engram_dir)

    _write_wrapper(dst, binary)
    _write_readme(dst, arm, chain)

    # Ensure gitignore ignores .engram-sandbox and .engram, then commit clean baseline
    gitignore = dst / ".gitignore"
    gi_text = gitignore.read_text(encoding="utf-8") if gitignore.exists() else ""
    additions = []
    for entry in (".engram-sandbox/", ".engram/"):
        if entry not in gi_text:
            additions.append(entry)
    if additions:
        gitignore.write_text(gi_text.rstrip() + "\n" + "\n".join(additions) + "\n", encoding="utf-8")

    subprocess.run(["git", "-C", str(dst), "add", "-A"], check=True, capture_output=True)
    subprocess.run(
        ["git", "-C", str(dst), "commit", "-m", f"suite3 baseline ({arm}/{chain['chain_id']})"],
        check=True,
        capture_output=True,
    )
    base_sha = subprocess.check_output(["git", "-C", str(dst), "rev-parse", "HEAD"], text=True).strip()

    env = os.environ.copy()
    env["ENGRAM_GLOBAL_DIR"] = str(dst / ".engram-sandbox" / "global")
    env["EG_AUTO_BUILD"] = "1"
    build_args = ["build", "--root", str(dst)]
    if arm == "opt-b":
        build_args.append("--embed")
    res = run_eg(binary, build_args, env=env)
    if res.returncode != 0:
        raise RuntimeError(f"pre-index failed for {arm}/{chain['chain_id']}: {res.stderr}")

    return {
        "arm": arm,
        "chain_id": chain["chain_id"],
        "path": str(dst),
        "base_sha": base_sha,
        "build_ms": res.wall_ms,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--arms", default=",".join(DEFAULT_ARMS))
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    spec = json.loads(SPEC_PATH.read_text(encoding="utf-8"))
    arms = [a.strip() for a in args.arms.split(",") if a.strip()]
    chains = spec["chains"]

    if args.dry_run:
        print(
            json.dumps(
                {
                    "dry_run": True,
                    "arms": arms,
                    "chains": [c["chain_id"] for c in chains],
                    "sandboxes_planned": len(arms) * len(chains),
                },
                indent=2,
            )
        )
        return 0

    created = []
    for arm in arms:
        for chain in chains:
            created.append(prepare_sandbox(arm, chain))
    print(json.dumps({"created": len(created), "sandboxes": created}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
