"""Recompute spend from raw run logs and compare with the four baseline totals (read-only)."""
import json
import sys
from collections import Counter, defaultdict
from pathlib import Path

RESULTS = Path(sys.argv[1])
TRACKS = {
    "arch": RESULTS / "v16-arch/engram-eval-arch-v16",
    "steering": RESULTS / "v16-steering/engram-eval-steering-v16",
    "v2-cattrs": RESULTS / "v16-v2-cattrs/engram-eval-v2",
    "v2-clap": RESULTS / "v16-v2-clap/engram-eval-scale",
}


def cost(metrics):
    metrics = metrics or {}
    return int(metrics.get("inputTokensCostNanodollars") or 0) + int(metrics.get("outputTokensCostNanodollars") or 0)


for track, directory in TRACKS.items():
    files = sorted(directory.rglob("*.run.json"))
    states = Counter()
    shapes = Counter()
    totals = defaultdict(int)
    chat_vs_requests_mismatch = 0
    first_chat_cost = 0
    all_chat_cost = 0
    all_requests_cost = 0
    non_bar_cost = 0
    starts = []
    by_model = defaultdict(int)
    by_suite = defaultdict(int)
    for path in files:
        payload = json.loads(path.read_text())
        states[payload.get("state")] += 1
        starts.append(payload["startTime"])
        model = payload["modelVersion"]["slug"]
        exp = " ".join(str(a.get("expectation", "")) for a in payload.get("assertions") or [])
        suite = exp.split("meta=", 1)[1].split("|")[1] if "meta=" in exp else "?"
        bars = []
        for chat in payload.get("conversations") or []:
            requests = chat.get("requests") or []
            chat_cost = cost(chat.get("metrics"))
            requests_cost = sum(cost(r.get("metrics")) for r in requests)
            shapes[(bool(requests), chat_cost == requests_cost)] += 1
            all_chat_cost += chat_cost
            all_requests_cost += requests_cost
            by_model[model] += max(chat_cost, requests_cost)
            if "|" in str(chat.get("id", "")):
                bars.append((chat, requests_cost, chat_cost))
            else:
                non_bar_cost += max(chat_cost, requests_cost)
        if bars:
            chat, requests_cost, chat_cost = bars[0]
            first_chat_cost += requests_cost
            # Summarizer variants: arch sums requests only; steering/v2 use chat metrics when requests are empty.
            totals["first_chat_requests_only"] += requests_cost
            totals["first_chat_requests_or_chat"] += requests_cost or chat_cost
            totals["all_bar_chats_requests_or_chat"] += sum(r or c for _, r, c in bars)
            by_suite[suite] += sum(r or c for _, r, c in bars)
        n_retry = sum(1 for chat in payload.get("conversations") or [] if "|retry" in str(chat.get("id", "")))
        totals["runs"] += 1
        totals["runs_with_retry"] += n_retry > 0
        totals["retry_cost"] += sum(
            (sum(cost(r.get("metrics")) for r in (chat.get("requests") or [])) or cost(chat.get("metrics")))
            for chat in payload.get("conversations") or [] if "|retry" in str(chat.get("id", ""))
        )
    print(f"=== {track}: files={len(files)} runs={totals['runs']} states={dict(states)}")
    print(f"  window(UTC): {min(starts)} .. {max(starts)}")
    print(f"  chat shapes (has_requests, chat_cost==sum_requests_cost) -> count: {dict(shapes)}")
    print(f"  runs with |retry chat: {totals['runs_with_retry']}  retry cost USD: {totals['retry_cost'] / 1e9:.4f}")
    print(f"  sum chat-level metrics, ALL conversations:        {all_chat_cost / 1e9:.4f}")
    print(f"  sum request-level metrics, ALL conversations:      {all_requests_cost / 1e9:.4f}")
    print(f"  cost in conversations without '|':                 {non_bar_cost / 1e9:.4f}")
    print(f"  first '|'-chat, requests only (arch summarizer):   {totals['first_chat_requests_only'] / 1e9:.4f}")
    print(f"  first '|'-chat, requests or chat (old v2):         {totals['first_chat_requests_or_chat'] / 1e9:.4f}")
    print(f"  ALL '|'-chats, requests or chat (new v2/steering): {totals['all_bar_chats_requests_or_chat'] / 1e9:.4f}")
    for suite, value in sorted(by_suite.items()):
        print(f"    suite {suite}: {value / 1e9:.4f}")
    for model, value in sorted(by_model.items()):
        print(f"    model {model}: {value / 1e9:.4f}")
