# Feature Value Evaluation & Sunset Guideline

## TL;DR

Evaluate live agent adoption of `engram` (`v1.3.0`) and `engram-judge` (`v1.1.0`) after a **14-day minimum post-release window** starting `2026-11-30`. The first scheduled review runs on **`2026-12-14`**, then monthly on the 14th.

Every review enforces a minimum sample gate of **`>= 300` calls across `>= 5` active days** filtered to `engram_version >= 1.3.0`. If the sample gate is not met, defer removal decisions and extend the window.

---

## 1. 2026-11-30 Baseline Snapshot

Pre-window baseline measured from `~/.engram/usage.log` (`4,252` total calls: `3,990` CLI, `262` MCP):

### Core High-Volume Surfaces (`88.6%` of calls)

| Tool | Calls | Share | Empty Rate | Live Latency / Notes |
|---|---:|---:|---:|---|
| `callers` | `1,088` | `25.6%` | `25.9%` | Median `13.0ms` |
| `search` | `832` | `19.6%` | `2.5%` | Median `13.9ms` |
| `mem_query` | `694` | `16.3%` | `5.9%` | `19.4ms` on `v1.3.0` (`371–601ms` legacy `v1.2.3`) |
| `symbols` | `325` | `7.6%` | `2.5%` | Median `14.3ms` |
| `reuse` | `301` | `7.1%` | `14.0%` | Median `61.3ms` |
| `context` | `273` | `6.4%` | `26.0%` | #1 MCP tool (`74/262` MCP calls) |
| `build` | `254` | `6.0%` | `0.0%` | `25–39ms` noop |
| `mem_write` | `109` | `2.6%` | `0.0%` | Median `24.9ms` |

### Watchlist & Newly Shipped `v1.3.0` Features

| Feature | Pre-Window Live Calls | Empirical / A/B Evidence | Watch Focus |
|---|---:|---|---|
| `context --body` | `0` | `15.3%` median full-file bytes in A/B | Agent adoption via `SKILL.md` |
| `impact --diff` | `0` | `-96.5%` test fan-out in A/B | Post-edit targeted test routing |
| `impact --co-change` | `0` | `33.3%` Hit@5 on non-AST holdout | Co-change adoption |
| `mem_query --max-bytes` | `0` | Part of `-53.4%` effective-token pack | Budget-capped memory retrieval |
| `mcp --compact` | Deployed `2026-11-30` | `-44.7%` `tools/list` bytes (`9` tools) | MCP call share vs CLI fallback |
| `reuse --judge` | `24` (`0.56%`) | `17/40` rejected on unscoped scan | Scoped agent ROI vs `~1.6 GB` RSS |
| `reuse --propose` | `12` (`0.28%`) | Pre-write signature check | Agent adoption |
| `reuse --coverage` | `5` (`0.12%`) | Opt-in class/unresolved/test detectors | Candidate for removal if `< 5` |
| `reuse --deep-callee` | `3` (`0.07%`) | Second-hop forwarding wrapper scan | Candidate for removal if `< 5` |
| `path` | `16` (`0.4%`) | `62.5%` empty rate | Worst hit rate among nav commands |
| `mem reindex --embed` | `0` active | Requires `EG_JUDGE_TEXT_MODEL`; unused | Candidate for removal if unused |

---

## 2. Executable Harvesting Commands

Run these read-only commands before applying the decision rubric:

```bash
eg --no-journal audit --global --days 14 --all-checks
eg --no-journal usage --global --quality
```

Harvest `engram_version >= 1.3.0` metrics over the trailing 14-day window:

```bash
python3 - <<'PY'
import datetime, json, pathlib, time
from collections import Counter, defaultdict

def ver_tuple(v: str):
    parts = []
    for p in str(v).split("."):
        digits = "".join(ch for ch in p if ch.isdigit())
        parts.append(int(digits) if digits else 0)
    return tuple((parts + [0, 0, 0])[:3])

def pct(vals, p):
    if not vals:
        return 0.0
    s = sorted(vals)
    idx = min(len(s) - 1, max(0, int((len(s) - 1) * p)))
    return s[idx]

cutoff = int(time.time()) - 14 * 86400
log = pathlib.Path.home() / ".engram" / "usage.log"
total = 0
days = set()
by_tool = Counter()
by_surf = defaultdict(Counter)
empty_cnt = Counter()
exit2_cnt = Counter()
lat_ms = defaultdict(list)
flags = Counter()

for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
    if not line.strip():
        continue
    try:
        d = json.loads(line)
    except Exception:
        continue
    ts = int(d.get("ts") or 0)
    ver = d.get("engram_version") or d.get("ver") or "0.0.0"
    if ts < cutoff or ver_tuple(ver) < (1, 3, 0):
        continue
    total += 1
    days.add(datetime.datetime.fromtimestamp(ts, datetime.timezone.utc).strftime("%Y-%m-%d"))
    tool = d.get("tool", "?")
    surf = d.get("surface", "?")
    by_tool[tool] += 1
    by_surf[tool][surf] += 1
    if d.get("result_count", 0) == 0 and d.get("exit_code", 0) in (0, 1):
        empty_cnt[tool] += 1
    if d.get("exit_code", 0) == 2:
        exit2_cnt[tool] += 1
    if "latency_us" in d:
        lat_ms[tool].append(d["latency_us"] / 1000.0)
    args = d.get("args") or {}
    if tool == "context" and str(args.get("body")).lower() == "true":
        flags["context.body"] += 1
    if tool == "impact" and str(args.get("diff")).lower() == "true":
        flags["impact.diff"] += 1
    if tool == "impact" and str(args.get("co_change")).lower() == "true":
        flags["impact.co_change"] += 1
    if tool == "mem_query" and args.get("max_bytes"):
        flags["mem_query.max_bytes"] += 1
    if tool == "reuse" and str(args.get("judge")).lower() == "true":
        flags["reuse.judge"] += 1
    if tool == "reuse" and args.get("propose"):
        flags["reuse.propose"] += 1
    if tool == "reuse" and str(args.get("deep_callee")).lower() == "true":
        flags["reuse.deep_callee"] += 1
    if tool == "reuse" and args.get("coverage"):
        flags["reuse.coverage"] += 1

print(f"Window calls (ver>=1.3.0): {total} | Active days: {len(days)}")
print(f"Sample gate (>=300 calls, >=5 days): {'PASS' if total >= 300 and len(days) >= 5 else 'DEFER'}")
print(f"{'Tool':16s} {'Total':>6s} {'Share':>7s} {'CLI':>5s} {'MCP':>5s} {'Empty%':>7s} {'Exit2':>5s} {'p50ms':>7s} {'p95ms':>7s}")
for tool, cnt in by_tool.most_common():
    emp = 100.0 * empty_cnt[tool] / cnt if cnt else 0.0
    print(f"{tool:16s} {cnt:6d} {100*cnt/max(1,total):6.1f}% {by_surf[tool]['cli']:5d} {by_surf[tool]['mcp']:5d} {emp:6.1f}% {exit2_cnt[tool]:5d} {pct(lat_ms[tool],0.5):7.1f} {pct(lat_ms[tool],0.95):7.1f}")
print("Flags:", dict(sorted(flags.items())))
PY
```

---

## 3. Fixed Keep / Fix-Routing / Sunset Rubric

Do not relax or adjust these thresholds during evaluation to rescue a low-usage feature.

| Verdict | Criteria (when `total >= 300` and `active_days >= 5`) | Action |
|---|---|---|
| **KEEP** | `>= 1.5%` call share (or `>= 10` calls/14d for post-edit/refactor flags: `impact --diff`, `impact --co-change`, `context --body`, `mem_query --max-bytes`) **AND** empty rate `< 40%` **AND** p95 within `eg audit` latency budget. | Retain feature and document in release notes. |
| **FIX ROUTING ONCE** | A/B-proven token savings (`context --body`, `impact --diff`, `impact --co-change`, `mem_query --max-bytes`) but `< 5` live calls in the first 14d window. | Audit [SKILL.md](../skills/engram-first/SKILL.md) and MCP tool descriptions once; grant one 14-day probation window. If still `< 5` calls after probation, **SUNSET**. |
| **SUNSET / REMOVE** | Non-core tool or optional flag with `< 5` calls in 14d **OR** empty rate `>= 55%` (`path`, `reuse --deep-callee`, `reuse --coverage`, `mem reindex --embed`) **OR** `eg-judge` integration at `< 1%` share with `< 20%` actionable reject rate on scoped scans. | Remove feature across all surfaces in the next release. |

Human-operator tools (`audit`, `usage`, `dashboard`, `monitor`, `doctor`, `stats`, `unresolved`) are excluded from agent call-share pruning.

---

## 4. Sunset Execution Checklist

When a feature receives a **SUNSET / REMOVE** verdict and user approval, remove it cleanly across every surface required by [AGENTS.md](../AGENTS.md) §5:

1. **CLI & Service**: Remove flags/subcommands from `src/cli.rs`, `src/main.rs`, and `src/service.rs`.
2. **MCP**: Update `src/service/tools.rs` (`TOOL_SPECS`), `src/service/args.rs` (`from_tool_args`), `src/mcp.rs`, and `tests/mcp/`.
3. **Agent Routing & Installer**: Update [SKILL.md](../skills/engram-first/SKILL.md) and [install.sh](../scripts/install.sh).
4. **Docs & Changelog**: Update [cli-reference.md](cli-reference.md), [usage.md](usage.md), [agent-integration.md](agent-integration.md), [README.md](../README.md), and [CHANGELOG.md](../CHANGELOG.md).
5. **Verification Gates**:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
```

---

## 5. Academic References

- **Termination Lag** ([arXiv:2611.14960](https://arxiv.org/abs/2611.14960), *M. Cim, B. Topcu, M. T. Kandemir, 2026*): motivates `eg impact --diff`, `eg mcp --compact`, `eg context --body`, and `eg audit` process-waste checks.
- **RepoReuse** ([arXiv:2609.35357](https://arxiv.org/abs/2609.35357), *D. Ma et al., 2026*): motivates `eg search` zero-body Interface Cards and `eg reuse` structural anti-reinvention detectors.
- **Zero-Mem** ([arXiv:2607.29377](https://arxiv.org/abs/2607.29377), *Y. Xiao et al., 2026*): motivates zero-token `eg mem` retrieval and bounded graph expansion.
- **Agent Zero Memory** ([arXiv:2608.29606](https://arxiv.org/abs/2608.29606), *M. Wu & P. Zhu, 2026*): motivates `--refs` citation locks and `[stale-ref]` / `eg mem triage` healing.
