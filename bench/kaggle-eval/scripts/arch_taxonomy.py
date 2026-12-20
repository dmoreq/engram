"""Failure taxonomy for an architecture suite, all arms (read-only).

Usage: arch_taxonomy.py <results> <tasks_json> <suite> [detail]
Separates answer-format failures (no parsable answer, empty completion, turn budget
exhausted) from diagnosis failures (wrong verdict, wrong files).
"""
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

RESULTS, TASKS_PATH, SUITE = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
DETAIL = len(sys.argv) > 4
TASKS = {t["id"]: t for t in json.loads(TASKS_PATH.read_text())["tasks"]}
META_RE = re.compile(r"meta=([^|\s]+)\|([^|\s]+)\|([^|\s]+)\|([^\s]+)")
SCORE_RE = re.compile(r"score=([\d.]+)")
TURN_RE = re.compile(r"turns=(\d+)")
SEQ_RE = re.compile(r"seq=(\S+)")
MAX_TURNS = 6


def messages(payload):
    out = []
    for chat in payload["conversations"]:
        if "|" not in str(chat.get("id", "")):
            continue
        for request in chat.get("requests") or []:
            for message in request.get("contents") or []:
                out.append((message.get("role"), "".join(p.get("text", "") for p in message.get("parts", []))))
    return out


def parse_json(text):
    text = re.sub(r"<(think|thinking)>.*?</\1>", "", text, flags=re.S | re.I).strip()
    fence = re.search(r"```(?:json)?\s*(.*?)```", text, flags=re.S)
    if fence:
        text = fence.group(1).strip()
    start, end = text.find("{"), text.rfind("}")
    if start == -1 or end <= start:
        return None
    try:
        obj = json.loads(text[start : end + 1])
        return obj if isinstance(obj, dict) else None
    except json.JSONDecodeError:
        return None


taxonomy = defaultdict(Counter)
git_use = defaultdict(Counter)
rows = []
for path in sorted((RESULTS / "v16-arch/engram-eval-arch-v16").rglob("*.run.json")):
    payload = json.loads(path.read_text())
    exp = " ".join(str(a.get("expectation", "")) for a in payload["assertions"])
    meta = META_RE.search(exp)
    if not meta or meta.group(2) != SUITE:
        continue
    task_id, _, arm, category = meta.groups()
    task = TASKS[task_id]
    model = payload["modelVersion"]["slug"].split("/")[-1]
    score = float(SCORE_RE.search(exp)[1])
    turns = int(TURN_RE.search(exp)[1])
    seq = [t for t in (SEQ_RE.search(exp)[1] if SEQ_RE.search(exp) else "").split(",") if t]
    conv = messages(payload)
    events = []
    for index, (role, text) in enumerate(conv):
        if role != "CONTENT_ROLE_ASSISTANT":
            continue
        obj = parse_json(text)
        if obj and "tool" in obj:
            events.append(("tool", obj["tool"], obj.get("args") or {}))
        elif obj and "verdict" in obj:
            events.append(("answer", obj, None))
        else:
            events.append(("unparsed" if text.strip() else "empty", text[:60], None))
    last = events[-1] if events else ("none", None, None)
    answer = next((e[1] for e in reversed(events) if e[0] == "answer"), None)
    files = [str(f) for f in (answer or {}).get("target_files", [])]
    expected = task.get("expected_file_pairs", task.get("expected_files_any", []))
    correct = score >= 1.0
    if correct:
        reason = "correct"
    elif answer is None and last[0] in ("tool",):
        reason = "format:no_answer_turns_exhausted" if turns >= MAX_TURNS else "format:no_answer"
    elif answer is None and last[0] == "empty":
        reason = "format:empty_completion"
    elif answer is None:
        reason = "format:unparsable_text"
    elif str(answer.get("verdict", "")).strip().lower() != task["expected_verdict"]:
        reason = "diagnosis:wrong_verdict"
    else:
        reason = "diagnosis:wrong_files"
    taxonomy[(arm, category)]["correct" if correct else reason] += 1
    taxonomy[(arm, "ALL")]["correct" if correct else reason] += 1
    for tool in seq:
        if tool.startswith("git_") or tool.startswith("eg_arch"):
            git_use[(arm, tool)]["episodes"] += 1
    rows.append((task_id, model, arm, category, score, turns, reason, seq, (answer or {}).get("verdict"), files, expected, task.get("is_decoy")))

arms = sorted({k[0] for k in taxonomy})
cats = sorted({k[1] for k in taxonomy})
reasons = ["correct", "diagnosis:wrong_verdict", "diagnosis:wrong_files", "format:no_answer_turns_exhausted", "format:empty_completion", "format:unparsable_text", "format:no_answer"]
print(f"=== suite {SUITE}: episodes={len(rows)} ===")
for cat in cats + ["ALL"]:
    print(f"-- {cat}")
    print(f"   {'reason':38s}" + "".join(f"{arm:>12s}" for arm in arms))
    for reason in reasons:
        values = [taxonomy[(arm, cat)][reason] for arm in arms]
        if any(values):
            print(f"   {reason:38s}" + "".join(f"{v:>12d}" for v in values))
print("-- tool use (episodes) --")
for (arm, tool), counter in sorted(git_use.items()):
    print(f"   {arm:12s} {tool:16s} {dict(counter)}")
if DETAIL:
    print("-- wrong episodes --")
    for row in rows:
        task_id, model, arm, category, score, turns, reason, seq, verdict, files, expected, decoy = row
        if score >= 1.0:
            continue
        print(f"- {task_id} | {arm} | {model} | {category} decoy={decoy} turns={turns} | {reason}")
        print(f"    seq={seq}")
        print(f"    verdict={verdict} files={files}")
        print(f"    expected={expected}")
