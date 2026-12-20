#!/usr/bin/env python3
"""Build the Track 1 (C1 + C2) Kaggle dataset bundle for engram v1.6.0."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tarfile
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
RESULTS = ROOT / "results"
WORK = RESULTS / "work-arch-v16"
BUNDLE = RESULTS / "arch-v16.kaggle-dataset"
EG_BIN = os.environ.get("EG_BIN", str(REPO / "target" / "release" / "eg"))
LINUX_EG = RESULTS / "eg-linux-x86_64"
KAGGLE_USER = os.environ.get("KAGGLE_USER", "kaggle-user")


def pack_repo(name: str, src: Path, env: dict[str, str]) -> None:
    dst = WORK / name
    if dst.exists():
        shutil.rmtree(dst, ignore_errors=True)
    ignore = shutil.ignore_patterns(
        ".engram",
        ".env*",
        "target",
        "__pycache__",
        ".venv",
        "node_modules",
        ".tmp",
        "corpus",
        "corpus-history",
        "results",
    )
    # Never dereference a link to a private file while preparing the index.
    shutil.copytree(src, dst, ignore=ignore, symlinks=True)

    # Extract independent 500-commit churn counts before stripping .git
    out = subprocess.check_output(
        ["git", "-C", str(dst), "log", "-n", "500", "--format=", "--name-only"],
        text=True,
    )
    counts = Counter(ln.strip() for ln in out.splitlines() if ln.strip())
    (BUNDLE / f"churn_{name}.json").write_text(
        json.dumps(dict(counts.most_common(200)), indent=1), encoding="utf-8"
    )

    subprocess.run([EG_BIN, "--no-journal", "--root", str(dst), "build"], env=env, check=True, capture_output=True)

    tar_path = BUNDLE / f"corpus_{name}.pack"

    def skip_noise(ti: tarfile.TarInfo) -> tarfile.TarInfo | None:
        parts = ti.name.split("/")
        if ti.issym() or ti.islnk() or any(p.startswith(".env") for p in parts):
            return None
        if any(p in {".git", ".tmp", "target", "__pycache__", ".pytest_cache", "node_modules", ".venv"} for p in parts):
            return None
        return ti

    with tarfile.open(tar_path, "w:gz") as tf:
        for item in sorted(dst.iterdir()):
            if item.name in {".git", "target", "node_modules", ".venv", ".tmp"}:
                continue
            tf.add(item, arcname=item.name, filter=skip_noise)
    print(f"Packed {name}: {tar_path.stat().st_size / (1024*1024):.2f} MB", flush=True)


def main() -> int:
    if not Path(EG_BIN).exists():
        raise SystemExit(f"missing EG_BIN: {EG_BIN}")
    if not LINUX_EG.exists():
        raise SystemExit(f"missing LINUX_EG: {LINUX_EG}")

    WORK.mkdir(parents=True, exist_ok=True)
    BUNDLE.mkdir(parents=True, exist_ok=True)

    env = {
        "PATH": os.environ.get("PATH", ""),
        "HOME": str(WORK),
        "ENGRAM_GLOBAL_DIR": str(WORK / "global"),
        "EG_AUTO_BUILD": "0",
    }

    repos = {
        "cattrs": ROOT / "corpus-history" / "cattrs",
        "clap": ROOT / "corpus-history" / "clap",
        "zod": ROOT / "corpus-history" / "zod",
        "engram": REPO,
    }
    for name, src in repos.items():
        if not src.is_dir():
            raise SystemExit(f"missing repo source: {src}")
        pack_repo(name, src, env)

    shutil.copy2(LINUX_EG, BUNDLE / "eg-linux-x86_64")
    (BUNDLE / "eg-linux-x86_64").chmod(0o755)
    shutil.copy2(ROOT / "groundtruth" / "parts" / "arch_smells.json", BUNDLE / "arch_smells.json")
    shutil.copy2(ROOT / "groundtruth" / "parts" / "arch_v16_features.json", BUNDLE / "arch_v16_features.json")

    (BUNDLE / "dataset-metadata.json").write_text(
        json.dumps(
            {
                "title": "engram-eval-arch-v16-bundle",
                "id": f"{KAGGLE_USER}/engram-eval-arch-v16-bundle",
                "isPrivate": True,
                "licenses": [{"name": "CC0-1.0"}],
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    total_mb = sum(p.stat().st_size for p in BUNDLE.iterdir() if p.is_file()) / (1024 * 1024)
    print(f"Built {BUNDLE} (total={total_mb:.2f} MB)", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
