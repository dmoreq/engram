# Feature Value Evaluation Audit (2026-12-14)

**Audit Date**: `2026-12-14`
**Window**: Trailing 14 days (`2026-11-30` to `2026-12-14`), filtered to `engram_version >= 1.3.0`
**Repository Baseline**: Tag `v1.3.9` (`2ba7b4c`, plus uncommitted working-tree additions for `build --embed`)
**Installed CLI**: `eg 1.3.8` (repo release binary `target/release/eg`: `eg 1.3.9`)
**Authorization**: Read-only evaluation; zero source edits or feature deletions executed pending user approval.

## TL;DR

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/feature-usage-split-dark.svg" />
    <img src="../../assets/feature-usage-split-light.svg" width="100%" alt="engram 14-day production telemetry split" />
  </picture>
</p>

The 14-day `engram_version >= 1.3.0` window recorded **717 calls across 14 active UTC days** (`63.7%` CLI, `36.3%` MCP), passing the `>= 300` calls / `>= 5` days sample gate. Core navigation, search, and memory tools (`mem_query`, `mem_write`, `build`, `context`, `search`, `symbols`, `callers`, `impact`, `mem_get`) plus `context --body` (`66` calls) and `mem_query --max-bytes` (`74` calls) clear **KEEP** thresholds, while `impact --co-change` (`2` calls) requires **FIX ROUTING ONCE**. Under the strict non-relaxed rubric, **6 non-operator subcommands** (`imports`, `callees`, `mem touch`, `mem delete`, `mem export`, `mem gc`) and **48 logged optional flags** (`44` non-operator, `4` operator-subcommand) with `< 5` calls in 14 days meet **SUNSET / REMOVE** criteria; operational caveats (new `v1.3.7`–`v1.3.9` features with `< 14` days exposure, schema-reset `mem export` pairing, and unlogged `journal_args` flags) are itemized separately.

---

## 1. Sample Gate & Probe Verification

Every metric below comes from the read-only harvesting commands in [feature-value-evaluation.md](../feature-value-evaluation.md) against `$HOME/.engram/usage.log` (`4,969` total lines; `4,873` lifetime parsed records across `24` repositories).

| Probe | Scope | Observed Result | Notes |
|---|---|---|---|
| `eg --no-journal audit --global --days 14 --all-checks` | CLI (`1.3.8` & `1.3.9`) | `exit 2` (`unrecognized subcommand 'audit'`) | `eg audit` was removed in `v1.3.1` ([CHANGELOG.md](../../../CHANGELOG.md)). |
| `eg --no-journal usage --global --quality` | Lifetime all-version (`24` repos) | `4,873` calls, `99.4%` clean (`31` errors), `p50=16.1ms`, `p95=312.6ms` | `~23,801,150` raw tokens avoided (`~1,190,058–2,380,115` cache-weighted); `reuse` lifetime `judge_reviewed=168`, `judge_rejected=29` (`17.3%`), `judge_failed=0`. |
| Python harvest (`ver >= 1.3.0`, trailing `14d`) | `2026-11-30T02:32:47Z` to `2026-12-14T01:20:26Z` | **`717` calls across `14` active UTC days** (`457` CLI, `260` MCP) | **Sample Gate: PASS** (`717 >= 300`, `14 >= 5`). |
| Sensitivity check (`1.3.x` excluding synthetic/canary test runs) | Production `1.3.x` subset | **`551` calls across `14` active UTC days** | **Sample Gate: PASS** even after excluding `166` synthetic/canary rows (`1.4.0`/`1.5.0` and temp verification dirs). |

Version distribution inside the `717`-call window: `1.3.0` (`3`), `1.3.1` (`73`), `1.3.2` (`3`), `1.3.3` (`10`), `1.3.4` (`9`), `1.3.5` (`7`), `1.3.6` (`212`), `1.3.7` (`85`), `1.3.8` (`213`), `1.4.0` (`3`), `1.5.0` (`99`).

---

## 2. Subcommand & Tool Classification

Rubric thresholds (`docs/feature-value-evaluation.md` §3, unrelaxed):
- **KEEP**: `>= 1.5%` share (`>= 11` calls on `N=717`), empty rate `< 40%`, and `p95` within budget (`<= 250ms` graph, `<= 1500ms` reuse).
- **SUNSET / REMOVE**: Non-core tool or optional flag with `< 5` calls in 14d, OR empty rate `>= 55%`, OR `eg-judge` at `< 1%` share with `< 20%` actionable reject rate on scoped scans.
- **Excluded from call-share pruning**: Human-operator tools (`usage`, `dashboard`, `doctor`, `stats`, `unresolved`).

| Tool / Subcommand | Calls | Share | CLI / MCP | Empty% | Exit 2 | Exit 5 | p50 (ms) | p95 (ms) | Verdict | Notes |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|
| `mem_query` | 136 | 19.0% | 61 / 75 | 23.5% | 1 | 15 | 18.6 | 93.5 | **KEEP** | `exit 5` from `v4 -> v5` memory schema skew; `#1` MCP tool. |
| `mem_write` | 124 | 17.3% | 67 / 57 | 0.0% | 3 | 1 | 21.2 | 57.5 | **KEEP** | Zero empty calls; active across CLI and MCP. |
| `build` | 88 | 12.3% | 71 / 17 | 0.0% | 0 | 0 | 125.7 | 744.7 | **KEEP** | Index builder prerequisite (exempt from query latency cap). |
| `context` | 73 | 10.2% | 34 / 39 | 21.9% | 2 | 3 | 12.8 | 24.3 | **KEEP** | Up from `6.4%` baseline; `15` batched `names[]` calls. |
| `search` | 71 | 9.9% | 33 / 38 | 8.5% | 0 | 8 | 14.0 | 31.9 | **KEEP** | Strong MCP + CLI adoption. |
| `symbols` | 67 | 9.3% | 49 / 18 | 3.0% | 0 | 4 | 10.3 | 20.9 | **KEEP** | Promoted to `mcp --compact` in `v1.3.1`. |
| `callers` | 49 | 6.8% | 46 / 3 | 28.6% | 9 | 0 | 11.0 | 21.6 | **KEEP** | `9` exit-2 ambiguous-name disambiguations. |
| `reuse` | 30 | 4.2% | 22 / 8 | 43.3% | 0 | 0 | 19.4 | 89.6* | **HOLD (Watchlist)** | Share `>= 1.5%`, but `43.3%` empty (`11/13` are clean `exit 0` `empty_ok` scans; true `exit 1` miss rate is `6.7%`). *Script floor `p95=89.6ms`; `2` `judged=True` runs took `1,719.6ms` and `5,710.0ms`. |
| `impact` | 18 | 2.5% | 13 / 5 | 11.1% | 0 | 0 | 14.9 | 96.6 | **KEEP** | Clears share, empty, and latency gates. |
| `mem_get` | 17 | 2.4% | 17 / 0 | 0.0% | 0 | 0 | 9.9 | 12.1 | **KEEP** | CLI-only exact-key retrieval (hidden in `mcp --compact`). |
| `unresolved` | 15 | 2.1% | 15 / 0 | 33.3% | 0 | 0 | 10.8 | 19.4 | **KEEP (Operator)** | Excluded operator tool; also passes KEEP gates. |
| `stats` | 11 | 1.5% | 11 / 0 | 27.3% | 0 | 0 | 12.9 | 16.3 | **KEEP (Operator)** | Excluded operator tool; also passes KEEP gates. |
| `mem_import` | 7 | 1.0% | 7 / 0 | 0.0% | 0 | 0 | 11.2 | 13.3 | **HOLD (Admin)** | `7 >= 5` calls (avoids `< 5` SUNSET); `< 1.5%` share. Used for `v4 -> v5` memory migration on `2026-12-08`. |
| `mem_delete` | 3 | 0.4% | 3 / 0 | 0.0% | 0 | 0 | 14.7 | 14.7 | **SUNSET (Strict)** | `< 5` calls in 14d (note: sole hard-delete CRUD lifecycle command). |
| `mem_export` | 3 | 0.4% | 3 / 0 | 0.0% | 0 | 0 | 13.8 | 13.8 | **SUNSET (Strict)** | `< 5` calls in 14d (caveat: documented backup pair for `mem_import` across schema resets). |
| `callees` | 1 | 0.1% | 1 / 0 | 0.0% | 0 | 0 | 15.1 | 15.1 | **SUNSET / REMOVE** | `< 5` calls in 14d; direct callees already served by `context` (`callees --depth > 1` had `0` calls). |
| `mem_touch` | 1 | 0.1% | 1 / 0 | 0.0% | 0 | 0 | 10.5 | 10.5 | **SUNSET / REMOVE** | `< 5` calls in 14d despite Pillar 3 [SKILL.md](../../../skills/engram-first/SKILL.md) routing and `mcp --compact` inclusion. |
| `imports` | 0 | 0.0% | 0 / 0 | — | 0 | 0 | — | — | **SUNSET / REMOVE** | `0` calls in 14d across both CLI and MCP. |
| `mem_gc` | 0 | 0.0% | 0 / 0 | — | 0 | 0 | — | — | **SUNSET / REMOVE** | `0` calls in 14d (`--scope session` writes were also `0`). |
| `doctor` / `usage` / `dashboard` | 0 | 0.0% | — | — | — | — | — | — | **KEEP (Operator)** | Excluded operator tools; bypass `usage.log` in [main.rs](../../../src/main.rs). |
| `mcp` (`--compact`) | 260* | 36.3%* | 0 / 260 | — | — | — | — | — | **KEEP** | *Measured via `surface="mcp"`. All `260` MCP calls hit the `mcp --compact` tool set (`9` tools); `0` MCP calls hit non-compact tools. |

Early-window legacy rows from `v1.3.0`–`v1.3.3` already removed before `v1.3.9`: `mem_reindex` (`2` calls on `2026-11-30`, removed `v1.3.3`), `mem_retire` (`1` call on `2026-11-30`, removed `v1.3.1`), `path` (`0` calls, removed `v1.3.1`), `audit` (`0` calls, removed `v1.3.1`), `monitor` (`0` calls, removed `v1.3.1`), `mem_triage` (`0` calls, removed `v1.3.1`).

---

## 3. Watchlist & Newly Shipped `v1.3.x` Features

All `2026-11-30` baseline watchlist items from [feature-value-evaluation.md](../feature-value-evaluation.md) §1:

| Feature | Pre-Window | 14d Calls (`ver >= 1.3.0`) | Share | Empty% | p95 (ms) | Verdict | Evidence & Action |
|---|---:|---:|---:|---:|---:|---|---|
| `context --body` | 0 | 66 | 9.2% | 19.7% | 24.3 | **KEEP** | Adopted heavily via `SKILL.md`; clears `>= 10` calls, `< 40%` empty, `<= 250ms`. |
| `mem_query --max-bytes` | 0 | 74 | 10.3% | 24.3% | 135.7 | **KEEP** | Budgeted memory retrieval adopted in both CLI and MCP. |
| `mcp --compact` | Deployed `2026-11-30` | 260 MCP calls | 36.3% | — | — | **KEEP** | MCP share rose from `6.2%` (`262/4,252`) to `36.3%` (`260/717`); `100%` of MCP calls stayed within compact tools. |
| `impact --diff` | 0 | 6 | 0.8% | 0.0% | 96.6 | **BORDERLINE (Probation)** | `6` calls avoids `< 5` Fix-Routing / Sunset trigger, yet falls `4` calls short of `>= 10` KEEP threshold. Hold one more 14d cycle. |
| `impact --co-change` | 0 | 2 | 0.3% | 0.0% | 56.7 | **FIX ROUTING ONCE** | `< 5` calls in first 14d window despite A/B value; currently `hidden` in `mcp --compact` (`src/service/tools.rs`). Expose/clarify routing once; grant one 14d probation window. |
| `reuse --judge` | 24 (`0.56%`) | 14 | 1.95% | 64.3%* | 1,719.6* | **HOLD (Watchlist)** | Passes `eg-judge` rubric gate: `1.95% >= 1%` share and `19/43 = 44.2%` actionable reject rate (`>= 20%`) with `0` failures. However, `12/14` calls had `0` gray-zone candidates (`judged=False`), giving `64.3%` `result_count=0` (`8` `exit 0`, `1` `exit 1`), and the `2` `judged=True` runs took `1,719.6ms` and `5,710.0ms` (`> 1,500ms` budget). |
| `reuse --propose` | 12 (`0.28%`) | 9 legacy (`0` post-`1.3.4`) | — | — | — | **ALREADY REMOVED** | Removed in `v1.3.4`; all `9` window rows came from `1.3.1`–`1.3.3` on `2026-11-30`–`12-03`. |
| `reuse --coverage` | 5 (`0.12%`) | 0 | 0.0% | — | — | **ALREADY REMOVED** | Removed in `v1.3.1`. |
| `reuse --deep-callee` | 3 (`0.07%`) | 0 | 0.0% | — | — | **ALREADY REMOVED** | Removed in `v1.3.1`. |
| `path` | 16 (`0.4%`) | 0 | 0.0% | — | — | **ALREADY REMOVED** | Removed in `v1.3.1`. |
| `mem reindex --embed` | 0 active | 0 (`2` `mem_reindex` w/o embed) | 0.0% | — | — | **ALREADY REMOVED** | Removed in `v1.3.1` (`mem reindex` removed in `v1.3.3`). |

---

## 4. Complete Optional Flag Classification

Every optional flag in [src/cli.rs](../../../src/cli.rs), [src/cli/mem.rs](../../../src/cli/mem.rs), and [src/service/tools.rs](../../../src/service/tools.rs) is classified below against the `717`-call window.

### 4.1 Passing / Borderline Optional Flags (`>= 5` calls)

| Flag | Calls | Share | Empty% | p95 (ms) | Verdict | Notes |
|---|---:|---:|---:|---:|---|---|
| `mem_query --limit` (`!= 10`) | 85 | 11.9% | 30.6% | 128.9 | **KEEP** | Active budget tuning (`limit=5` dominant). |
| `mem_query --max-bytes` | 74 | 10.3% | 24.3% | 135.7 | **KEEP** | Watchlist flag cleared. |
| `context --body` | 66 | 9.2% | 19.7% | 24.3 | **KEEP** | Watchlist flag cleared. |
| `context --max-lines` (`!= 80`) | 52 | 7.3% | 25.0% | 24.4 | **KEEP** | Heavily tuned (`60`, `40`, `50`, `120`, `200`). |
| `mem_query --all` | 29 | 4.0% | 6.9% | 49.7 | **KEEP** | Orientation listing by recency. |
| `symbols --outline` | 25 | 3.5% | 4.0% | 20.9 | **KEEP** | Signature inventory mode. |
| `search --limit` (`!= 50`) | 22 | 3.1% | 4.5% | 25.1 | **KEEP** | Focused top-K search (`5`–`20`). |
| `context` batch (`names[] > 1`) | 15 | 2.1% | 40.0% | 26.6 | **KEEP (Boundary)** | Clears `>= 1.5%` share and `<= 250ms`; empty rate sits at `40.0%` (`6/15`, right at `< 40%` boundary). |
| `reuse --limit` (`!= 10`) | 13 | 1.8% | 23.1% | 35.7 | **KEEP** | Includes `1` `--limit 0` count-only call. |
| `context --max-bytes` | 11 | 1.5% | 36.4% | 24.4 | **KEEP** | Clears `>= 1.5%` (`>= 10` calls), `< 40%`, `<= 250ms`. |
| `unresolved --names` | 7 | 1.0% | 42.9% | 13.9 | **KEEP (Operator)** | Operator tool (`unresolved`) flag. |
| `impact --diff` | 6 | 0.8% | 0.0% | 96.6 | **BORDERLINE** | Above `< 5`, below `>= 10` post-edit KEEP gate. |
| `mem_query --stale` | 6 | 0.8% | 0.0% | 19.5 | **BORDERLINE (New `v1.3.7`)** | `>= 5` calls in 5 days since `v1.3.7` (`2026-12-09`); `< 1.5%` share. |
| `mem_query --local` | 5 | 0.7% | 20.0% | 19.5 | **BORDERLINE** | `5` calls (`< 1.5%` share); avoids `< 5` Sunset. |
| `impact --edges` (non-default) | 5 | 0.7% | 20.0% | 14.9 | **BORDERLINE** | `5` calls (`< 1.5%` share); avoids `< 5` Sunset. |
| `symbols --limit` (`!= 50`) | 5 | 0.7% | 0.0% | 14.2 | **BORDERLINE** | `5` calls (`< 1.5%` share); avoids `< 5` Sunset. |

### 4.2 Fix-Routing-Once Flag

| Flag | Calls | Share | Empty% | p95 (ms) | Verdict | Notes |
|---|---:|---:|---:|---:|---|---|
| `impact --co-change` | 2 | 0.3% | 0.0% | 56.7 | **FIX ROUTING ONCE** | A/B-proven (`33.3%` Hit@5), `< 5` calls in 14d, currently `hidden` in `mcp --compact`. |

### 4.3 Optional Flags Triggering Strict SUNSET / REMOVE (`< 5` Calls in 14d)

The following **48** logged optional flags (`44` on non-operator subcommands, `4` on operator-excluded commands `unresolved` and `stats`) recorded `0–4` calls in the 14-day window (`< 5` calls threshold). Under strict rubric rules without threshold relaxation, all 48 qualify for **SUNSET / REMOVE**, though **3** were shipped mid-window (`v1.3.7`–`v1.3.9`), **1** (`build --embed`) is uncommitted, and **4** belong to operator-excluded commands:

| Command | Flag (Non-Default Use) | 14d Calls | Share | Rubric Verdict | Operational Context |
|---|---|---:|---:|---|---|
| `build` | `--force` | 1 | 0.1% | **SUNSET (Strict)** | Recovery bypass for fast-path / parse-error gate. |
| `build` | `--max-parse-error-rate` (`!= 0.05`) | 0 | 0.0% | **SUNSET (Strict)** | Configurable parse-error abort threshold. |
| `build` | `--embed` | 0 | 0.0% | **SUNSET (Strict)** | Uncommitted `v1.3.9` dirty-tree flag (0 exposure). |
| `callers` | `--depth` (`> 1`) | 0 | 0.0% | **SUNSET / REMOVE** | Transitive callers never invoked in 14d. |
| `callers` | `--limit` (`!= 50`) | 2 | 0.3% | **SUNSET / REMOVE** | Custom limit rarely overrides default `50`. |
| `callees` | `--depth` (`> 1`) | 0 | 0.0% | **SUNSET / REMOVE** | Parent command `callees` also triggered Sunset (`1` call). |
| `callees` | `--limit` (`!= 50`) | 0 | 0.0% | **SUNSET / REMOVE** | Parent command `callees` also triggered Sunset (`1` call). |
| `context` | `--limit` (`!= 10`) | 0 | 0.0% | **SUNSET / REMOVE** | Default `10` rows/section never overridden. |
| `imports` | `--limit` (`!= 50`) | 0 | 0.0% | **SUNSET / REMOVE** | Parent command `imports` had `0` calls. |
| `impact` | `--staged` | 0 | 0.0% | **SUNSET / REMOVE** | Staged-only diff mode unused (`--diff` used unstaged). |
| `impact` | `--base` | 3 | 0.4% | **SUNSET (Strict)** | Shipped `v1.3.7` (`2026-12-09`, only 5 days exposure). |
| `impact` | `--symbol` | 2 | 0.3% | **SUNSET (Strict)** | Shipped `v1.3.9` (`2026-12-13`, only 1 day exposure). |
| `impact` | `--depth` (`> 1`) | 0 | 0.0% | **SUNSET / REMOVE** | Transitive impact depth unused. |
| `impact` | `--split-tests` | 1 | 0.1% | **SUNSET (Strict)** | Shipped `v1.3.9` (`2026-12-13`, only 1 day exposure). |
| `impact` | `--limit` (`!= 50`) | 1 | 0.1% | **SUNSET / REMOVE** | Default `50` rarely overridden. |
| `unresolved` | `--internal` | 3 | 0.4% | **SUNSET (Strict)** | Operator tool (`unresolved`), shipped `v1.3.7` (`2026-12-09`). |
| `unresolved` | `--path` | 0 | 0.0% | **SUNSET (Strict)** | Operator tool (`unresolved`) filter. |
| `unresolved` | `--limit` (`!= 50`) | 3 | 0.4% | **SUNSET (Strict)** | Operator tool (`unresolved`) limit. |
| `reuse` | `--min-confidence` (`!= low`) | 1 | 0.1% | **SUNSET / REMOVE** | Default `low` used in `29/30` calls. |
| `reuse` | `--explain` | 0 | 0.0% | **SUNSET / REMOVE** | Hidden in `mcp --compact`; never used in 14d. |
| `reuse` | `--show-suppressed` | 0 | 0.0% | **SUNSET / REMOVE** | Hidden in `mcp --compact`; never used in 14d. |
| `search` | `--max-bytes` | 3 | 0.4% | **SUNSET (Strict)** | Shipped `v1.3.7` (`2026-12-09`, 5 days exposure). |
| `stats` | `--path` | 0 | 0.0% | **SUNSET (Strict)** | Operator tool (`stats`) prefix filter. |
| `mem_write` | `--scope session` | 0 | 0.0% | **SUNSET / REMOVE** | `100%` of `123` logged `mem_write` scopes were `durable`. |
| `mem_write` | `--ttl` | 0 | 0.0% | **SUNSET / REMOVE** | Depends on `--scope session`. |
| `mem_write` | `--supersedes` | 0 | 0.0% | **SUNSET / REMOVE** | Cross-key supersession unused in 14d. |
| `mem_write` | `--global` | 1 | 0.1% | **SUNSET / REMOVE** | Cross-project global write (`1` call). |
| `mem_write` | `--touch` | 0 | 0.0% | **SUNSET / REMOVE** | Content-hash TTL touch unused. |
| `mem_write` | `--confirm` | 2 | 0.3% | **SUNSET (Strict)** | Safety guard for `reuse-allow/` & durable refs (cannot remove without weakening hygiene). |
| `mem_query` | `--ref` | 0 | 0.0% | **SUNSET / REMOVE** | Code-ref filter unused despite `SKILL.md` mention. |
| `mem_query` | `--kind` | 0 | 0.0% | **SUNSET / REMOVE** | Kind filter unused in 14d. |
| `mem_query` | `--scope` | 0 | 0.0% | **SUNSET / REMOVE** | Scope filter unused (`100%` durable notes). |
| `mem_query` | `--include-superseded` | 0 | 0.0% | **SUNSET / REMOVE** | Historical revision view unused. |
| `mem_query` | `--global` | 4 | 0.6% | **SUNSET / REMOVE** | `1` call shy of `5`; `25.0%` empty. |
| `mem_query` | `--since` | 0 | 0.0% | **SUNSET / REMOVE** | Time lower-bound unused in 14d. |
| `mem_query` | `--until` | 0 | 0.0% | **SUNSET / REMOVE** | Time upper-bound unused in 14d. |
| `mem_query` | `--explain` | 1 | 0.1% | **SUNSET / REMOVE** | Causal `why:` line requested once. |
| `mem_touch` | `--global` | 0 | 0.0% | **SUNSET / REMOVE** | Parent command `mem_touch` also triggered Sunset. |
| `mem_get` | `--global` | 0 | 0.0% | **SUNSET / REMOVE** | Global exact-key get unused. |
| `mem_get` | `--include-superseded` | 0 | 0.0% | **SUNSET / REMOVE** | Superseded exact-key fallback unused. |
| `mem_delete` | `--global` | 0 | 0.0% | **SUNSET / REMOVE** | Parent command `mem_delete` also `< 5` calls. |
| `mem_export` | `--limit`, `--global`, `--since`, `--until`, `--scan` | 0 each | 0.0% | **SUNSET / REMOVE** | All `5` optional `mem_export` flags had `0` uses across `3` exports. |
| `mem_import` | `--force` | 0 | 0.0% | **SUNSET / REMOVE** | Conflict-overwrite flag unused across `7` imports. |
| `mem_import` | `--global` | 1 | 0.1% | **SUNSET (Strict)** | Used once for global `v4 -> v5` migration. |

*(Count note: `mem_export` groups `5` flags on one row for readability; expanded across all rows, the table lists `48` individual flags = `44` non-operator flags + `4` operator-command flags.)*

### 4.4 Unobservable Flags in `usage.log`

Inspection of `journal_args` in [src/service.rs](../../../src/service.rs) and bypasses in [src/main.rs](../../../src/main.rs) confirms these flags cannot be evaluated from `$HOME/.engram/usage.log`:
- `mem_write --tags`, `mem_write --refs`: not serialized by `journal_args`.
- `impact --sites`: removed from `journal_args` after `v1.3.0`.
- `doctor --invalidate`, `usage --quality`, `usage --global`, `dashboard --local`, `dashboard --refresh-ms`, `dashboard --no-color`, `mcp --compact`: command invocations bypass `usage.log`.

---

## 5. Recommended No-Value Removals (Pending User Approval)

To separate genuinely dead features from newly shipped flags and safety/lifecycle primitives, **SUNSET / REMOVE** candidates fall into three tiers.

### Tier 1 — Immediate High-Confidence Removal Candidates (Dead Across Full 14d Window)

| Surface | Feature | Evidence (`14d`, `ver >= 1.3.0`) | Removal Rationale |
|---|---|---|---|
| Subcommand + MCP | `imports` (and `--limit`) | `0 / 717` (`0.0%`) | Never invoked via CLI or MCP; hidden in `mcp --compact`. |
| Subcommand + MCP | `callees` (and `--depth`, `--limit`) | `1 / 717` (`0.1%`); `--depth > 1`: `0` | Direct callees already returned by `context`; transitive depth unused. |
| Subcommand + MCP | `mem_gc` (and `--global`) | `0 / 717` (`0.0%`) | Zero invocations; `--scope session` writes were `0`. |
| Subcommand + MCP | `mem_touch` (and `--global`) + `mem_write --touch` | `1 / 717` (`0.1%`); `mem_write --touch`: `0` | Unused despite Pillar 3 [SKILL.md](../../../skills/engram-first/SKILL.md) routing and `mcp --compact` slot. |
| Flags (Memory) | `mem_write --scope session`, `--ttl`, `--supersedes` | `0 / 124` (`0.0%` each) | `100%` of logged writes are `durable` without cross-key supersession. |
| Flags (Memory) | `mem_query --ref`, `--kind`, `--scope`, `--include-superseded`, `--since`, `--until`, `--explain`; `mem_get --include-superseded` | `0` calls each (`--explain`: `1`) | Agents query by `terms` + `--max-bytes` (`74`) or `--all` (`29`), ignoring metadata filters. |
| Flags (Graph/Reuse) | `callers --depth`, `impact --depth`, `impact --staged`, `reuse --explain`, `reuse --show-suppressed`, `reuse --min-confidence`, `context --limit` | `0–1` calls each | Default depths/limits/confidence dominate; `reuse --explain` and `--show-suppressed` are `0`. |

### Tier 2 — Strict-Sunset Flags with Lifecycle / Safety Exceptions (Decision Needed)

| Feature | 14d Calls | Strict Verdict | Reason to Confirm Before Removing |
|---|---:|---|---|
| `mem_export` (and `--scan`, `--limit`, `--since`, `--until`, `--global`) | 3 | **SUNSET** | [AGENTS.md](../../../AGENTS.md) §3 designates `eg mem export` as the backup step before `MEMORY_SCHEMA_VERSION` resets (paired with `mem_import`: `7` calls). |
| `mem_delete` (and `--global`) | 3 | **SUNSET** | Only hard-delete CRUD command for stale/mistaken notes. |
| `mem_write --confirm` | 2 | **SUNSET** | Safety gate for `reuse-allow/...` allowlist writes and durable ref hygiene. |
| `mem_query --global`, `mem_write --global`, `mem_get --global`, `mem_import --global` | 4 / 1 / 0 / 1 | **SUNSET** | Cross-repo memory store (`$HOME/.engram/memory.db`); `mem_query --global` sits 1 call below threshold. |
| `build --force`, `build --max-parse-error-rate` | 1 / 0 | **SUNSET** | Operator recovery escape hatches when parser error gate (`0.05`) trips. |

### Tier 3 — Defer Pruning (Shipped `< 14` Days Ago or Uncommitted)

- `v1.3.7` (`2026-12-09`, `5` days exposure): `impact --base` (`3`), `search --max-bytes` (`3`), `unresolved --internal` (`3`).
- `v1.3.9` (`2026-12-13`, `1` day exposure): `impact --symbol` (`2`), `impact --split-tests` (`1`).
- Uncommitted working tree: `build --embed` (`0`).

---

## 6. Open Decisions Before Next Release

1. **Approve Tier 1 Removals?** Execute [feature-value-evaluation.md](../feature-value-evaluation.md) §4 sunset checklist for `imports`, `callees`, `mem_gc`, `mem_touch`, and Tier 1 dead optional flags (`Default: approve Tier 1 except keep mem_touch if SKILL.md routing is retried once`).
2. **Retain Tier 2 Lifecycle/Safety Primitives?** Exempt `mem_export`, `mem_delete`, `mem_write --confirm`, `--global` store flags, and `build --force` from `< 5` pruning (`Default: retain core admin/safety flags; remove unused mem_export --limit/--since/--until/--scan`).
3. **Fix Routing Once for `impact --co-change`?** Promote `co_change` out of `hidden(...)` in [src/service/tools.rs](../../../src/service/tools.rs) and clarify trigger conditions in [SKILL.md](../../../skills/engram-first/SKILL.md) for one 14-day probation window (`Default: apply routing fix and re-evaluate in 14 days`).
4. **Instrument Unlogged Flags?** Add presence-only boolean logging for `mem_write --tags`, `mem_write --refs`, and `impact --sites` in `journal_args` ([src/service.rs](../../../src/service.rs)) so the next monthly audit can classify them (`Default: add presence booleans in next minor patch`).
