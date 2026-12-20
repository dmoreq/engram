"""Replay the eg_arch calls agents made in cycle_real tasks with two binaries (offline, $0).

Usage: repro.py <bundle_dir> <scratch_dir> <old_eg> <new_eg>
Each corpus pack is extracted into its own fresh directory per binary.
"""
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import tarfile
import time
from contextlib import closing
from pathlib import Path

BUNDLE, SCRATCH, OLD, NEW = (Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4])
MAX_TOOL_CHARS = 3500
TASKS = {
    "tc_01_zod_cycle_parse_schemas": ("zod", "packages/zod/src/v4/core", ["packages/zod/src/v4/core/parse.ts", "packages/zod/src/v4/core/schemas.ts"], "both"),
    "tc_02_zod_cycle_errors_util": ("zod", "packages/zod/src/v4/core", ["packages/zod/src/v4/core/errors.ts", "packages/zod/src/v4/core/util.ts"], "both"),
    "tc_03_engram_cycle_db_repo": ("engram", "src/db", ["src/db/memory_store.rs", "src/repo.rs"], "both"),
    "tc_04_clap_cycle_builder_derive": ("clap", "clap_builder/src", ["clap_builder/src/derive.rs", "clap_builder/src/builder/command.rs", "clap_builder/src/lib.rs", "clap_builder/src/error/mod.rs"], "any"),
}


def env_for(home: Path) -> dict:
    return {"PATH": os.environ["PATH"], "HOME": str(home), "ENGRAM_GLOBAL_DIR": str(home / "eg-global"), "EG_AUTO_BUILD": "0"}


def extract(pack: Path, dest: Path) -> None:
    dest.mkdir(parents=True)
    with tarfile.open(pack, "r:gz") as tf:
        members = [m for m in tf if (m.isfile() or m.isdir()) and not any(p == ".git" or p.startswith(".env") for p in Path(m.name).parts)]
        tf.extractall(dest, members=members, filter="data")


def build(eg: str, root: Path, env: dict) -> float:
    started = time.perf_counter()
    proc = subprocess.run([eg, "--no-journal", "--root", str(root), "build"], cwd=str(SCRATCH), env=env, capture_output=True, text=True, timeout=600)
    if proc.returncode != 0:
        raise SystemExit(f"build failed in {root}: rc={proc.returncode} {proc.stderr[-300:]}")
    return time.perf_counter() - started


def arch(eg: str, root: Path, env: dict, args: list[str]) -> str:
    proc = subprocess.run([eg, "--no-journal", "--root", str(root), "arch", *args, "--max-bytes", "4096"], cwd=str(SCRATCH), env=env, capture_output=True, text=True, timeout=120)
    out = proc.stdout if proc.stdout.strip() else proc.stderr
    return out[:MAX_TOOL_CHARS]


def name_in(name: str, text: str) -> bool:
    return re.search(r"(?<![A-Za-z0-9_])" + re.escape(name) + r"(?![A-Za-z0-9_.])", text) is not None


def visible(mode: str, names: list[str], out: str) -> bool:
    lines = [line for line in out.splitlines() if "SCC(" in line]
    if mode == "both":
        return any(all(name_in(n, line) for n in names) for line in lines)
    return any(any(name_in(n, line) for n in names) for line in lines)


def first_scc(names: list[str], out: str) -> str:
    for line in out.splitlines():
        if "SCC(" in line and any(name_in(n, line) for n in names):
            return line.strip()[:230]
    return ""


def mutual_edges(root: Path, files: list[str]) -> dict:
    db_path = root / ".engram/index.db"
    if not db_path.is_file():
        return {}
    with closing(sqlite3.connect(db_path.as_uri() + "?mode=ro", uri=True)) as db:
        out = {}
        for a in files:
            for b in files:
                if a >= b:
                    continue
                ab = db.execute(
                    "SELECT COUNT(*) FROM edges e JOIN symbols s ON s.id=e.src_id JOIN symbols d ON d.id=e.dst_id WHERE s.file_path=? AND d.file_path=? AND e.dst_id IS NOT NULL",
                    (a, b),
                ).fetchone()[0]
                ba = db.execute(
                    "SELECT COUNT(*) FROM edges e JOIN symbols s ON s.id=e.src_id JOIN symbols d ON d.id=e.dst_id WHERE s.file_path=? AND d.file_path=? AND e.dst_id IS NOT NULL",
                    (b, a),
                ).fetchone()[0]
                out[f"{Path(a).name}->{Path(b).name}"] = ab
                out[f"{Path(b).name}->{Path(a).name}"] = ba
        return out


def probes(task_id: str, scope: str, files: list[str]) -> list[tuple[str, list[str]]]:
    return [
        ("A cycles path=dir (auto level)", ["--focus", "cycles", "--path", scope]),
        ("B cycles path=dir level=package", ["--focus", "cycles", "--path", scope, "--level", "package"]),
        ("C cycles path=dir level=file", ["--focus", "cycles", "--path", scope, "--level", "file"]),
        ("D cycles path=file1 level=file", ["--focus", "cycles", "--path", files[0], "--level", "file"]),
        ("E all level=file no path", ["--focus", "all", "--level", "file"]),
        ("F cycles path=dir level=file limit=20", ["--focus", "cycles", "--path", scope, "--level", "file", "--limit", "20"]),
    ]


results = {}
for task_id, (repo, scope, files, mode) in TASKS.items():
    names = [Path(f).name for f in files]
    results[task_id] = {}
    for label, eg in (("old", OLD), ("new", NEW)):
        root = SCRATCH / f"{repo}-{label}"
        home = SCRATCH / f"home-{repo}-{label}"
        home.mkdir(parents=True, exist_ok=True)
        env = env_for(home)
        if not (root / ".engram/index.db").is_file():
            if root.exists():
                shutil.rmtree(root)
            extract(BUNDLE / f"corpus_{repo}.pack", root)
            build(eg, root, env)
        edges = mutual_edges(root, files) if label == "old" else {}
        row = {"edges": edges, "probes": {}}
        for pname, args in probes(task_id, scope, files):
            out = arch(eg, root, env, args)
            row["probes"][pname] = {
                "visible": visible(mode, names, out),
                "truncated": len(out) >= MAX_TOOL_CHARS,
                "scc_lines": sum("SCC(" in l for l in out.splitlines()),
                "first": first_scc(names, out),
            }
        results[task_id][label] = row

for task_id, per in results.items():
    print(f"##### {task_id}  mode={TASKS[task_id][3]}  names={[Path(f).name for f in TASKS[task_id][2]]}")
    print("   file-level symbol edges (old index):", json.dumps(per["old"]["edges"]))
    for pname in per["old"]["probes"]:
        o, n = per["old"]["probes"][pname], per["new"]["probes"][pname]
        print(f"   {pname:38s} old={'V' if o['visible'] else '-'}{'T' if o['truncated'] else ' '} scc={o['scc_lines']:2d} | new={'V' if n['visible'] else '-'}{'T' if n['truncated'] else ' '} scc={n['scc_lines']:2d}")
        if o["visible"] or n["visible"]:
            print(f"        old: {o['first']}")
            print(f"        new: {n['first']}")
json.dump(results, open(SCRATCH / "repro.json", "w"), indent=1)
