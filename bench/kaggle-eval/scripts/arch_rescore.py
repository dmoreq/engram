"""Re-score architecture episodes with the working-tree grader and compare with run-time scores (read-only)."""
import ast
import json
import re
import sys
from collections import Counter
from pathlib import Path

RESULTS, TASK_FILE = Path(sys.argv[1]), Path(sys.argv[2])
PARTS = TASK_FILE.parents[1] / "groundtruth" / "parts"
TASKS = {}
for name in ("arch_smells.json", "arch_v16_features.json"):
    TASKS.update({t["id"]: t for t in json.loads((PARTS / name).read_text())["tasks"]})
tree = ast.parse(TASK_FILE.read_text())
namespace = {"re": re}
for node in tree.body:
    if isinstance(node, ast.FunctionDef) and node.name in ("grade_answer", "norm_path"):
        exec(compile(ast.Module(body=[node], type_ignores=[]), "grade", "exec"), namespace)
grade_answer, norm_path = namespace["grade_answer"], namespace["norm_path"]
THINK_RE = re.compile(r"<(think|thinking)>.*?</\1>", re.S | re.I)
FENCE_RE = re.compile(r"```(?:json|JSON)?\s*(.*?)```", re.S)
META_RE = re.compile(r"meta=([^|\s]+)\|([^|\s]+)\|([^|\s]+)\|([^\s]+) score=([\d.]+) parse_ok=(True|False)")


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
    cleaned = THINK_RE.sub("", text or "").strip()
    fence = FENCE_RE.search(cleaned)
    if fence:
        cleaned = fence.group(1).strip()
    start, end = cleaned.find("{"), cleaned.rfind("}")
    if start == -1 or end <= start:
        return None
    try:
        obj = json.loads(cleaned[start : end + 1])
        return obj if isinstance(obj, dict) else None
    except json.JSONDecodeError:
        return None


drift = Counter()
invalid_focus = Counter()
eg_arch_calls = Counter()
changed = []
for path in sorted((RESULTS / "v16-arch/engram-eval-arch-v16").rglob("*.run.json")):
    payload = json.loads(path.read_text())
    exp = " ".join(str(a.get("expectation", "")) for a in payload["assertions"])
    meta = META_RE.search(exp)
    if not meta:
        continue
    task_id, suite, arm, category, score, parse_ok = meta.groups()
    task = TASKS[task_id]
    model = payload["modelVersion"]["slug"].split("/")[-1]
    conv = messages(payload)
    answer = None
    for index, (role, text) in enumerate(conv):
        if role != "CONTENT_ROLE_ASSISTANT":
            continue
        obj = parse_json(text)
        if obj and "verdict" in obj:
            answer = obj
        elif obj and obj.get("tool") == "eg_arch":
            eg_arch_calls[suite] += 1
            output = conv[index + 1][1] if index + 1 < len(conv) else ""
            if "invalid value" in output:
                invalid_focus[(suite, arm, str((obj.get("args") or {}).get("focus")))] += 1
    runtime = float(score) >= 1.0
    current = grade_answer(task, answer) if parse_ok == "True" else False
    drift[(suite, arm, "runtime_correct" if runtime else "runtime_wrong", "current_correct" if current else "current_wrong")] += 1
    if runtime != current:
        changed.append((task_id, suite, arm, model, runtime, current, (answer or {}).get("target_files"), (answer or {}).get("target_symbol")))
print("=== run-time score vs working-tree grader ===")
for key, value in sorted(drift.items()):
    print(f"  {key}: {value}")
print(f"mismatched episodes: {len(changed)}")
for row in changed:
    print("   ", row)
print("=== eg_arch calls rejected for an invalid --focus value ===")
print("  total eg_arch calls by suite:", dict(eg_arch_calls))
for key, value in sorted(invalid_focus.items(), key=str):
    print(f"  {key}: {value}")
