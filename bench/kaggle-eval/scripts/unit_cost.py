"""Cost per episode by suite, arm and model, including retry chats (read-only)."""
import json
import re
import sys
from collections import defaultdict
from pathlib import Path

RESULTS = Path(sys.argv[1])
META_RE = re.compile(r"meta=([^|\s]+)\|([^|\s]+)\|([^|\s]+)\|")
acc = defaultdict(lambda: [0.0, 0.0, 0, 0])  # cost, input tokens, episodes, tool calls
steer = defaultdict(lambda: [0.0, 0.0, 0, 0])
v2 = defaultdict(lambda: [0.0, 0.0, 0, 0])
for path in sorted((RESULTS / "v16-arch/engram-eval-arch-v16").rglob("*.run.json")):
    d = json.loads(path.read_text())
    exp = " ".join(str(a.get("expectation", "")) for a in d["assertions"])
    m = META_RE.search(exp)
    model = d["modelVersion"]["slug"].split("/")[-1]
    cost = sum((int((c.get("metrics") or {}).get("inputTokensCostNanodollars") or 0) + int((c.get("metrics") or {}).get("outputTokensCostNanodollars") or 0)) / 1e9 for c in d["conversations"] if "|" in str(c.get("id", "")))
    tok = sum(int((c.get("metrics") or {}).get("inputTokens") or 0) for c in d["conversations"] if "|" in str(c.get("id", "")))
    tools = int((re.search(r"tool_calls=(\d+)", exp) or [0, "0"])[1])
    a = acc[(m.group(2), m.group(3), model)]
    a[0] += cost; a[1] += tok; a[2] += 1; a[3] += tools
print(f"{'suite':5s} {'arm':12s} {'model':22s} {'n':>3s} {'$/episode':>10s} {'in_tok/ep':>10s} {'tools/ep':>8s}")
for key in sorted(acc):
    cost, tok, n, tools = acc[key]
    print(f"{key[0]:5s} {key[1]:12s} {key[2]:22s} {n:>3d} {cost / n:>10.5f} {tok / n:>10.0f} {tools / n:>8.2f}")
for suite in ("c1", "c2"):
    for models in (("haiku", "flash", "gpt"), ("haiku", "flash", "gpt", "argon", "grok")):
        base = sum(acc[(suite, "baseline-fs", f"claude-haiku-5-5" if mm == "haiku" else f"gemini-3.8-flash" if mm == "flash" else f"gpt-6.2-sol" if mm == "gpt" else f"gemini-4-argon-vertex" if mm == "argon" else f"grok-4.7")][0] / acc[(suite, "baseline-fs", f"claude-haiku-5-5" if mm == "haiku" else f"gemini-3.8-flash" if mm == "flash" else f"gpt-6.2-sol" if mm == "gpt" else f"gemini-4-argon-vertex" if mm == "argon" else f"grok-4.7")][2] for mm in models)
        arch = sum(acc[(suite, "engram-arch", f"claude-haiku-5-5" if mm == "haiku" else f"gemini-3.8-flash" if mm == "flash" else f"gpt-6.2-sol" if mm == "gpt" else f"gemini-4-argon-vertex" if mm == "argon" else f"grok-4.7")][0] / acc[(suite, "engram-arch", f"claude-haiku-5-5" if mm == "haiku" else f"gemini-3.8-flash" if mm == "flash" else f"gpt-6.2-sol" if mm == "gpt" else f"gemini-4-argon-vertex" if mm == "argon" else f"grok-4.7")][2] for mm in models)
        print(f"{suite} models={'+'.join(models)}: per task baseline-fs=${base:.4f} engram-arch=${arch:.4f} -> per task (baseline x1 + arch x2 versions)=${base + 2 * arch:.4f}")
