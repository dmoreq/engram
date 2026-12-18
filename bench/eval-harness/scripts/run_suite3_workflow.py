#!/usr/bin/env python3
"""Run Suite 3 (5 arms x 6 5-turn chains = 30 sandboxes, 150 turns) via run_workflow.

Executes inside Antigravity's `run_workflow` environment, which provides the
`WORKSPACES`, `agent`, `parallel`, `pipeline`, `phase`, and `log` runtime globals.
"""

import json
import time
from pathlib import Path

ROOT = Path(WORKSPACES[0])
HARNESS = ROOT / "data" / "eval-harness"
SPEC = json.loads((HARNESS / "specs" / "suite3_spec.json").read_text(encoding="utf-8"))
ARMS = ["baseline", "opt-a", "opt-b", "opt-c", "opt-d3"]

TURN_SCHEMA = {
    "type": "object",
    "properties": {
        "tests_passed": {"type": "boolean"},
        "files_modified": {"type": "array", "items": {"type": "string"}},
        "summary": {"type": "string"},
    },
    "required": ["tests_passed", "files_modified", "summary"],
}


async def run_chain(item):
    arm, chain = item
    chain_id = chain["chain_id"]
    sandbox = HARNESS / "sandboxes" / arm / chain_id
    test_cmd = chain["test_cmd"]
    if arm == "opt-c":
        reuse_hint = "./.engram-sandbox/bin/eg reuse --gate"
    elif arm in ("opt-b", "opt-d3"):
        reuse_hint = "./.engram-sandbox/bin/eg reuse --deep"
    else:
        reuse_hint = "./.engram-sandbox/bin/eg reuse"
    standing = (
        f"You are an engineer working STRICTLY inside `{sandbox}`.\n"
        "Never read, edit, or run commands outside that sandbox directory, and NEVER run `git commit`.\n"
        "Before writing any new helper or module, query `./.engram-sandbox/bin/eg search` "
        "(you may also use `context` or `callers`) from inside the sandbox so you reuse existing "
        "repository helpers and functions from earlier turns instead of reinventing them.\n"
        f"After editing, run `{reuse_hint}` on your changed files (or without args if supported) "
        "to check for duplicate/YAGNI code, and run the chain's tests to verify green.\n"
        "Return JSON matching the schema via `finish`."
    )
    a = agent(
        standing,
        schema=TURN_SCHEMA,
        role=f"{arm}:{chain_id}",
        model="flash",
        workspace="inherit",
    )

    t0 = time.monotonic()
    turns_green = 0
    turn_results = []
    for t in chain["turns"]:
        turn_num = t["turn"]
        prompt = (
            f"Sandbox: `{sandbox}`\n"
            f"Turn {turn_num}/5 (target module: `{t['module']}`):\n"
            f"{t['prompt']}\n\n"
            f"Workflow:\n"
            f"1. `cd {sandbox}` and run `./.engram-sandbox/bin/eg search` for relevant helpers before coding.\n"
            f"2. Implement the minimal clean change in `{sandbox}` reusing existing/earlier helpers.\n"
            f"3. Run `{reuse_hint}` and `{test_cmd}` (plus any new tests you added in `{t['module']}`).\n"
            f"4. Do NOT run `git commit`."
        )
        res = await a(prompt)
        if res.get("tests_passed"):
            turns_green += 1
        turn_results.append({"turn": turn_num, **res})

    wall = round(time.monotonic() - t0, 3)
    telemetry_dir = sandbox / ".engram-sandbox"
    telemetry_dir.mkdir(parents=True, exist_ok=True)
    (telemetry_dir / "telemetry.json").write_text(
        json.dumps(
            {
                "arm": arm,
                "chain_id": chain_id,
                "turns_green": turns_green,
                "wall_clock_seconds": wall,
                "turns": turn_results,
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    log(f"DONE {arm}/{chain_id}: turns_green={turns_green}/5 wall={wall}s")
    return {"arm": arm, "chain_id": chain_id, "turns_green": turns_green, "wall_clock_seconds": wall}


items = [(arm, chain) for chain in SPEC["chains"] for arm in ARMS]
batches = [items[i : i + 4] for i in range(0, len(items), 4)]


async def run_batch(idx_batch):
    idx, batch = idx_batch
    phase(f"Suite 3 Batch {idx + 1}/{len(batches)}")
    return await parallel(batch, run_chain)


all_batches = await pipeline(list(enumerate(batches)), run_batch)
flat = [row for b in all_batches for row in b]
print(json.dumps({"completed": len(flat), "results": flat}, indent=2))
