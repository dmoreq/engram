#!/usr/bin/env python3
"""Build the v2 multi-turn Kaggle dataset bundle (static eg + corpus + v2_tasks.json).

Offline builder: captures real pytest tracebacks for the 10 mutated rootcause
samples (scrubbed of absolute paths and production source lines), builds the
pristine `.engram/` index + 46-note memory store, and packages everything into
`results/v2.kaggle-dataset/`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RESULTS = ROOT / "results"
WORK = RESULTS / "work"
CATEGORIES = ("impact", "rootcause", "reuse", "memory")
EG_BIN = os.environ.get("EG_BIN", str(ROOT.parents[1] / "target" / "release" / "eg"))
LINUX_EG = RESULTS / "eg-linux-x86_64"
KAGGLE_USER = os.environ.get("KAGGLE_USER", "kaggle-user")

# Defaults describe the cattrs v2 corpus; `--config <json>` overrides them for
# another repository (see groundtruth/scale/clap/config.json).
CONFIG: dict = {}
CORPUS = ROOT / "corpus" / "cattrs"
PARTS = ROOT / "groundtruth" / "parts"
MEMORY_NOTES = ROOT / "groundtruth" / "v2_memory_notes.json"
DECISIONS = ROOT / "groundtruth" / "V2_DECISIONS.md"
BUNDLE = RESULTS / "v2.kaggle-dataset"
BUNDLE_TITLE = "engram-eval-v2-bundle"
BUNDLE_ID = ""
TEST_RUNNER = "pytest"
PACK_PATHS = ("src", "tests", "docs/DECISIONS.md", ".engram/index.db", ".engram/memory.db")


def apply_config(config_path: Path) -> None:
    """Point the builder at another pinned corpus and its ground truth."""
    global CONFIG, CORPUS, PARTS, MEMORY_NOTES, DECISIONS, BUNDLE, BUNDLE_TITLE, BUNDLE_ID
    global TEST_RUNNER, PACK_PATHS
    CONFIG = json.loads(config_path.read_text(encoding="utf-8"))
    CORPUS = ROOT / CONFIG["corpus_dir"]
    PARTS = ROOT / CONFIG["parts_dir"]
    MEMORY_NOTES = ROOT / CONFIG["memory_notes"]
    DECISIONS = ROOT / CONFIG["decisions_md"]
    BUNDLE = ROOT / CONFIG["bundle_dir"]
    BUNDLE_TITLE = CONFIG["bundle_title"]
    BUNDLE_ID = CONFIG["bundle_id"]
    TEST_RUNNER = CONFIG.get("test_runner", "pytest")
    PACK_PATHS = tuple(CONFIG.get("pack_paths", PACK_PATHS))


def run(cmd: list[str], cwd: Path, env: dict[str, str] | None = None) -> tuple[int, str]:
    proc = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    return proc.returncode, (proc.stdout or "") + (proc.stderr or "")


def eg_env(global_dir: Path) -> dict[str, str]:
    return {
        "PATH": os.environ["PATH"],
        "HOME": os.environ.get("HOME", str(ROOT)),
        "ENGRAM_GLOBAL_DIR": str(global_dir),
        "EG_AUTO_BUILD": "0",
    }


def copy_pristine(dest: Path) -> Path:
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(
        CORPUS,
        dest,
        ignore=shutil.ignore_patterns(".engram", ".git", ".env*", "__pycache__", ".pytest_cache"),
        symlinks=True,
    )
    subprocess.run(["git", "init", "-q"], cwd=dest, check=True)
    decisions = DECISIONS
    target = dest / "docs" / "DECISIONS.md"
    target.parent.mkdir(parents=True, exist_ok=True)
    if decisions.is_file():
        shutil.copyfile(decisions, target)
    else:
        # Flat baseline mirror for corpora without an authored decisions doc:
        # every note (including superseded revisions) with no active marker, so
        # the filesystem arm must reason about staleness itself.
        notes = json.loads(MEMORY_NOTES.read_text(encoding="utf-8"))
        blocks = ["# Architectural decisions (flat mirror; stale entries may remain)", ""]
        for note in notes:
            blocks += [f"## {note['key']}", "", note["body"].strip(), ""]
        target.write_text("\n".join(blocks), encoding="utf-8")
    return dest


def load_v2_memory(workdir: Path, env: dict[str, str]) -> None:
    notes = json.loads(MEMORY_NOTES.read_text(encoding="utf-8"))
    pending = list(notes)
    done: set[str] = set()
    while pending:
        progressed = False
        for note in list(pending):
            sup = note.get("supersedes")
            if sup and sup not in done:
                continue
            cmd = [
                EG_BIN,
                "--no-journal",
                "mem",
                "write",
                note["key"],
                "--kind",
                note.get("kind", "gotcha"),
                "--body",
                note["body"],
                "--confirm",
            ]
            if note.get("refs"):
                refs: list[str] = []
                last_file: str | None = None
                for tok in str(note["refs"]).split():
                    if "/" in tok or tok.endswith((".py", ".rs", ".ts", ".js", ".toml", ".md")):
                        last_file = tok
                        refs.append(tok)
                    elif last_file and "#" not in tok:
                        short = tok.split("::")[-1].split(".")[-1]
                        fpath = workdir / last_file
                        if fpath.is_file() and re.search(
                            rf"\b(?:fn|struct|enum|trait|def|class)\s+{re.escape(short)}\b",
                            fpath.read_text(encoding="utf-8", errors="ignore"),
                        ):
                            refs.append(f"{last_file}#{tok}")
                    else:
                        refs.append(tok)
                if refs:
                    cmd += ["--refs", *refs]
            code, out = run(cmd, workdir, env)
            if code != 0:
                raise SystemExit(f"mem write failed for {note['key']}: {out[-300:]}")
            if sup:
                del_code, del_out = run([EG_BIN, "--no-journal", "mem", "delete", sup], workdir, env)
                if del_code != 0:
                    raise SystemExit(f"mem delete failed for {sup}: {del_out[-300:]}")
            done.add(note["key"])
            pending.remove(note)
            progressed = True
        if not progressed:
            raise SystemExit("unsatisfiable supersedes chain")


def capture_pytest_excerpt(sample: dict) -> str:
    """Run the corpus test suite on a mutated copy and extract a failure excerpt."""
    dest = WORK / f"v2-tb-{sample['sample_id']}"
    copy_pristine(dest)
    mut = sample["mutation"]
    for edit in mut["edits"]:
        target = dest / edit["file"]
        text = target.read_text(encoding="utf-8")
        if text.count(edit["old"]) != 1:
            raise SystemExit(f"mutation mismatch in {sample['sample_id']}: {edit['file']}")
        target.write_text(text.replace(edit["old"], edit["new"]), encoding="utf-8")
    if TEST_RUNNER == "cargo":
        # A per-sample target dir: cargo keys artifacts by package/target, so a
        # shared dir can run a binary built from another mutated copy.
        target_dir = ROOT / CONFIG.get("cargo_target_dir", ".tmp/scale-cargo") / sample["sample_id"]
        env = {**os.environ, "CARGO_TARGET_DIR": str(target_dir)}
        argv = ["cargo", "test", *mut["test_cmd"].split()]
        code, out = run(argv, dest, env)
    else:
        py = str(ROOT / ".venv" / "bin" / "python")
        env = {**os.environ, "PYTHONPATH": str(dest / "src")}
        code, out = run([py, "-m", "pytest", mut["test_cmd"], "-q", "--tb=short"], dest, env)
    shutil.rmtree(dest, ignore_errors=True)
    if code == 0:
        raise SystemExit(f"mutated test unexpectedly passed for {sample['sample_id']}")
    # Scrub absolute paths and keep only the test failure summary (up to 700 chars).
    cleaned = out.replace(str(dest) + "/", "").replace(str(dest), "")
    cleaned = re.sub(r"/[^\s:]+/(src|tests)/", r"\1/", cleaned)
    lines = [ln for ln in cleaned.splitlines() if not ln.startswith(("=", "_"))]
    excerpt = "\n".join(lines[:18])
    return excerpt[:700]


def pack_judge_model(model: Path, output: Path) -> None:
    # The registry validates every listed directory, including unused languages.
    index = json.loads((model.parent / "index.json").read_text(encoding="utf-8"))
    selected = {k: v for k, v in index["languages"].items() if v["dir"] == model.name}
    if len(selected) != 1 or not model.is_dir() or model.is_symlink():
        raise ValueError("expected one registered model directory")
    index.update(default=next(iter(selected)), languages=selected)
    with tempfile.TemporaryDirectory() as scratch, tarfile.open(output, "w:gz") as archive:
        manifest = Path(scratch) / "index.json"
        manifest.write_text(json.dumps(index), encoding="utf-8")
        archive.add(manifest, arcname="index.json")
        for rel in ("encoder/config.json", "tokenizer/tokenizer.json", "model.safetensors", "recipe.json"):
            file = model / rel
            if not file.is_file() or file.resolve() != model.resolve() / rel:
                raise ValueError(f"missing or linked model component: {rel}")
            archive.add(file, arcname=f"{model.name}/{rel}")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--config", default="", help="corpus config JSON (default: cattrs v2)")
    parser.add_argument("--git-history-dir", default="", help="optional 500-commit git repo dir to supply .git for co_changes/churn during eg build")
    parser.add_argument("--embed", action="store_true", help="run eg build --embed for search_vec + memory_embeddings")
    parser.add_argument("--pack-judge-model", default="", help="optional ~/.engram/judge/models/<lang>-6l-v4 dir to pack into judge_models.pack")
    args = parser.parse_args()
    if args.config:
        apply_config(Path(args.config))
    if not CORPUS.exists():
        raise SystemExit(f"missing corpus: {CORPUS}")
    if not Path(EG_BIN).exists():
        raise SystemExit(f"missing EG_BIN: {EG_BIN}")
    if not LINUX_EG.exists():
        raise SystemExit(f"missing static Linux eg binary: {LINUX_EG}")

    WORK.mkdir(parents=True, exist_ok=True)
    BUNDLE.mkdir(parents=True, exist_ok=True)
    global_dir = Path(tempfile.mkdtemp(prefix="eg-v2-global-"))
    env = eg_env(global_dir)

    base = copy_pristine(WORK / "v2-base")
    if args.git_history_dir:
        hist_git = Path(args.git_history_dir) / ".git"
        if not hist_git.is_dir():
            raise SystemExit(f"missing .git in --git-history-dir: {hist_git}")
        shutil.rmtree(base / ".git", ignore_errors=True)
        shutil.copytree(hist_git, base / ".git")
    build_cmd = [EG_BIN, "--no-journal", "build"] + (["--embed"] if args.embed else [])
    code, out = run(build_cmd, base, env)
    if code != 0:
        raise SystemExit(f"eg build failed: {out[-400:]}")
    load_v2_memory(base, env)

    # Package corpus.pack (gzip-tar; non-.tar.gz extension prevents Kaggle from auto-extracting on upload)
    tar_path = BUNDLE / "corpus.pack"
    def skip_noise(tarinfo: tarfile.TarInfo) -> tarfile.TarInfo | None:
        parts = tarinfo.name.split("/")
        if tarinfo.issym() or tarinfo.islnk() or any(p.startswith(".env") for p in parts):
            return None
        if any(p in {".git", ".tmp", "target", "__pycache__", ".pytest_cache"} for p in parts):
            return None
        return tarinfo

    with tarfile.open(tar_path, "w:gz") as tf:
        for rel in PACK_PATHS:
            if (base / rel).exists():
                tf.add(base / rel, arcname=rel, filter=skip_noise)

    prev_questions: dict[str, str] = {}
    if (BUNDLE / "v2_tasks.json").is_file():
        prev_doc = json.loads((BUNDLE / "v2_tasks.json").read_text(encoding="utf-8"))
        prev_questions = {
            s["sample_id"]: s["question"]
            for s in prev_doc.get("samples", [])
            if isinstance(s, dict) and "sample_id" in s and "question" in s
        }

    samples: list[dict] = []
    for cat in CATEGORIES:
        payload = json.loads((PARTS / f"{cat}.json").read_text(encoding="utf-8"))
        for s in payload["samples"]:
            row = {
                "sample_id": s["sample_id"],
                "category": s["category"],
                "question": s["question"],
                "gt": s["gt"],
            }
            if cat == "rootcause":
                row["mutation"] = s["mutation"]
                prev_q = prev_questions.get(s["sample_id"], "")
                if "Pytest failure excerpt:" in prev_q:
                    row["question"] = prev_q
                else:
                    tb = capture_pytest_excerpt(s)
                    row["question"] = f"{s['question']}\n\nPytest failure excerpt:\n```\n{tb}\n```"
                    print(f"captured traceback for {s['sample_id']} ({len(tb)} chars)", flush=True)
            samples.append(row)

    shutil.copy2(LINUX_EG, BUNDLE / "eg-linux-x86_64")
    (BUNDLE / "eg-linux-x86_64").chmod(0o755)
    judge_pack = BUNDLE / "judge_models.pack"
    if args.pack_judge_model:
        pack_judge_model(Path(args.pack_judge_model), judge_pack)
    elif judge_pack.exists():
        judge_pack.unlink()

    eg_ver = run([EG_BIN, "--version"], base, env)[1].strip()
    eg_sha = run(["git", "rev-parse", "--short", "HEAD"], ROOT.parents[1])[1].strip()
    tasks_doc = {
        "meta": {
            "repo": CONFIG.get("repo", "https://github.com/python-attrs/cattrs"),
            "name": CONFIG.get("name", "cattrs"),
            "reuse_scoring": "text" if TEST_RUNNER == "cargo" else "python-ast",
            "commit": CONFIG.get("commit", "150d96fa9ed27bafd5e7be744e236e6e1efc214d"),
            "eg_version": eg_ver,
            "eg_git_sha": eg_sha,
            "generated_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "memory_notes_count": len(json.loads(MEMORY_NOTES.read_text())),
        },
        "samples": samples,
    }
    tasks_bytes = json.dumps(tasks_doc, indent=1, sort_keys=True).encode("utf-8")
    (BUNDLE / "v2_tasks.json").write_bytes(tasks_bytes)
    (BUNDLE / "bundle.sha256").write_text(hashlib.sha256(tasks_bytes).hexdigest() + "\n")
    (BUNDLE / "dataset-metadata.json").write_text(
        json.dumps(
            {
                "title": BUNDLE_TITLE,
                "id": BUNDLE_ID or f"{KAGGLE_USER}/{BUNDLE_TITLE}",
                "isPrivate": True,
                "licenses": [{"name": "CC0-1.0"}],
            },
            indent=2,
        )
        + "\n"
    )
    shutil.rmtree(global_dir, ignore_errors=True)
    print(f"Built v2 bundle in {BUNDLE}: tar={tar_path.stat().st_size}B tasks={len(tasks_bytes)}B", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
