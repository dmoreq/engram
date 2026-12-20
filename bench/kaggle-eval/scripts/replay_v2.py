#!/usr/bin/env python3
"""Rescore saved v1.6.0 answers offline and count observed formatting errors.

Run from any directory with Python 3.10+. No Kaggle SDK, model, or network required.
"""

import json
import os
import re
import runpy
import sys
from collections import Counter, defaultdict
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
RESULTS = ROOT / "results"


def load_task(bundle: Path):
    # Run the self-contained task's real scorers without invoking the Kaggle SDK.
    kaggle = SimpleNamespace(task=lambda **kwargs: lambda function: function)
    with (
        patch.dict(sys.modules, kaggle_benchmarks=kaggle),
        patch.dict(os.environ, V2_BUNDLE_DIR=str(bundle), EG_BIN="eg"),
    ):
        return SimpleNamespace(**runpy.run_path(str(ROOT / "tasks" / "engram_eval_v2.py")))


def final_answer(task, payload):
    chats = [c for c in payload["conversations"] if "|" in c["id"]]
    chat = next((c for c in chats if "|retry" in c["id"]), chats[0])
    arm, category, sample = chat["id"].split("|")[:3]
    sample_id = re.match(r"[a-z]+-\d+", sample).group()
    last = chat["requests"][-1]["contents"][-1]
    if last["role"] != "CONTENT_ROLE_ASSISTANT":
        raise ValueError(f"missing assistant turn for {chat['id']}")
    obj, parsed = task.extract_json("".join(part.get("text", "") for part in last["parts"]))
    if parsed != any("parse_ok=True" in entry["expectation"] for entry in payload["assertions"]):
        raise ValueError(f"parse mismatch for {chat['id']}")
    answer = obj["final"] if parsed and isinstance(obj.get("final"), dict) else obj
    return arm, category, sample_id, answer, len(chats) > 1


def diagnostics(category, truth, answer, detail):
    if answer is None:
        return "unparsed"
    if category == "memory":
        if truth["rule_key"] == "mem." + str(answer.get("rule_key")):
            return "missing_mem_prefix"
    if category == "reuse" and answer.get("reused_symbol") and detail.get("called_helper") is False:
        if str(answer["reused_symbol"]).split(".")[-1] == truth["expected_call"]:
            return "declared_without_call"
        return "wrong_helper"
    if category == "impact":
        files = set(answer.get("affected_files", []))
        tests = set(answer.get("affected_tests", []))
        if tests - files:
            return "tests_missing_from_files"
        if any(not path.startswith("tests/") for path in tests):
            return "tests_outside_top_level"
    return None


def replay(directory: Path, task):
    samples = {s["sample_id"]: s for s in task.BUNDLE_DOC["samples"]}
    totals = defaultdict(Counter)
    seen = defaultdict(set)
    for path in sorted(directory.rglob("*.run.json")):
        payload = json.loads(path.read_text())
        model = payload["modelVersion"]["slug"]
        arm, category, sample_id, answer, retry = final_answer(task, payload)
        row = samples[sample_id]
        if row["category"] != category or sample_id in seen[model, arm]:
            raise ValueError(f"duplicate or inconsistent sample in {path}")
        seen[model, arm].add(sample_id)
        old = payload["results"][0]["numericResult"].get("value", 0)
        score, detail = task.SCORERS[category](row, answer) if answer is not None else (0, {})
        original = round(score, 4)
        if category == "rootcause" and answer is not None:
            old_file = task.normalize(answer.get("root_file", "")) == row["gt"]["root_file"]
            original = float(old_file and detail["symbol"] and detail["cause"])
        if original != old:
            raise ValueError(f"original score mismatch in {path}: {original} != {old}")
        counts = totals[model, arm, category]
        counts.update(
            n=1,
            retries=int(retry),
            old=old,
            corrected=round(score, 4),
            losses=int(score < old and category == "rootcause"),
        )
        issue = diagnostics(category, row["gt"], answer, detail)
        if issue:
            counts[issue] += 1
    if not totals or any(ids != samples.keys() for ids in seen.values()):
        raise ValueError(f"incomplete cohort in {directory}")
    return totals


def main():
    for repo, bundle in (("clap", "v2-scale-clap"), ("cattrs", "v2")):
        print(f"Replaying {repo}", file=sys.stderr, flush=True)
        bundle_dir = RESULTS / f"{bundle}.kaggle-dataset"
        if not (bundle_dir / "v2_tasks.json").is_file():
            raise FileNotFoundError(bundle_dir / "v2_tasks.json")
        task = load_task(bundle_dir)
        totals = replay(RESULTS / f"v16-v2-{repo}", task)
        for (model, arm, category), counts in sorted(totals.items()):
            for field in ("old", "corrected"):
                counts[field] = round(counts[field], 4)
            print(json.dumps(dict(repo=repo, model=model, arm=arm, category=category, **counts)))


if __name__ == "__main__":
    main()
