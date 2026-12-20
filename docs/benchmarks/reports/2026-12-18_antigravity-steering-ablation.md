# Era 11: Antigravity Lifecycle Steering Ablation (`A0`–`A4`)

- **Date:** `2026-12-18`
- **Target KPI:** `>= 75%` code-navigation adoption and `>= 75%` post-edit `reuse` + `impact` completion
- **Implementations:** [`integrations/antigravity/engram-sidebar/hooks/hook.mjs`](../../../integrations/antigravity/engram-sidebar/hooks/hook.mjs), [`integrations/antigravity/engram-sidebar/hooks.json`](../../../integrations/antigravity/engram-sidebar/hooks.json), [`integrations/shared/ledger.ts`](../../../integrations/shared/ledger.ts)
- **Baseline Artifact:** [`bench/baselines/antigravity-steer-ablation.json`](../../../bench/baselines/antigravity-steer-ablation.json)

---

## Root-Cause Diagnosis (`A0` Baseline)

Auditing live Antigravity sessions revealed four structural causes for sub-75% adoption (`55.9%` symbol-only) and post-edit `reuse`/`impact` rates (`4.0%`/`4.7%` per burst):

1. **Retrospective Discovery Hints (`5.6%` next-1 / `11.5%` next-3 conversion across `355` hints):** `PostToolUse` fired only after `rg` already answered the query.
2. **Missing Turn-0 Routing Card:** Deferred MCP schemas raised cognitive friction vs one-step `run_command("rg ...")`.
3. **Misaligned Post-Edit Triggers:** Reminders fired mid-edit burst, skipped 1–2 edit tasks when a prior lookup existed, shared cooldown with discovery hints, and failed to clear state on chained `eg build && eg reuse && eg impact` commands.
4. **Telemetry Distortion:** Counting `code: false` non-code lookups deflated baseline adoption (`43.1%` raw vs `55.9%` symbol-only).

---

## Ablation Arms (`A0`–`A4`)

- **`A0` (Baseline):** Retrospective discovery hints + mid-edit burst warnings.
- **`A1`:** `+` Turn-0 MCP routing card (`SessionStart` + `PreInvocation` fallback when `.engram/index.db` exists).
- **`A2`:** `+` Verification-phase `reuse`/`impact` reminder with repo-relative paths and independent discovery/edit cooldowns.
- **`A3`:** `+` One-shot `Stop` backstop (`continuationActive`-safe) when edited files lack `reuse` or `impact`.
- **`A4` (Selected Default):** `+` Surgical `PreToolUse` soft-redirect returning top-5 `eg search` hits inline for pure symbol `rg`/`grep_search` calls (allows immediate retry; `0` false blocks on 0-hit misses).

---

## Experiment 1: Offline Historical Replay (`n = 18` Parent Code Sessions)

| Arm | Turn-0 Routing | Post-Edit Reminders | Mid-Edit Noise | `Stop` Full / Partial Catches | `Stop` False Triggers | `PreToolUse` `rg` Redirects | False Blocks | Hook `p50` / `p95` (`ms`) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `A0` | `0/18` | `91` | `61` | `0` / `0` | `0` | `0` | `0` | `0.05` / `0.38` |
| `A1` | `18/18` | `91` | `61` | `0` / `0` | `0` | `0` | `0` | `0.05` / `0.37` |
| `A2` | `18/18` | `607` | `28` (`-54.1%`) | `0` / `0` | `0` | `0` | `0` | `0.23` / `0.61` |
| `A3` | `18/18` | `607` | `28` | `248` / `12` | `0` | `0` | `0` | `0.22` / `0.59` |
| **`A4`** | **`18/18`** | **`606`** | **`27`** | **`248` / `12`** | **`0`** | **`51/103` (`49.5%`)** | **`0`** | `0.23` / `0.60` (probe `0.93` / `17.20`) |

---

## Experiment 2: Controlled Live Agent Trials (`n = 6` Runs on `bench/corpus/python`)

| Arm | Runs | Voluntary Adoption (`eg / (eg + code_discover)`) | Code Edits | `reuse` Completion | `impact` Completion | `Stop` Gates | `PreToolUse` Redirects |
|---|---:|---:|---:|---:|---:|---:|---:|
| `A0` | `2` | `60.0%` (`3/5`) | `4` | `0/2` (`0.0%`) | `0/2` (`0.0%`) | `0` | `0` |
| `A3` | `2` | **`88.9%`** (`16/18`, `+28.9 pp`) | `4` | **`2/2` (`100.0%`)** | **`2/2` (`100.0%`)** | `0` | `0` |
| **`A4`** | `2` | **`88.2%`** (`15/17`, `+28.2 pp`) | `4` | **`2/2` (`100.0%`)** | **`2/2` (`100.0%`)** | `0` | `0` |

Arm `A4` was activated as default (`DEFAULT_STEER_ARM = 'A4'`) because it matches `A3` in voluntary adoption (`88.2%`) and post-edit verification (`100%`) while catching `49.5%` of unguided pure-symbol `rg` calls at `17.20 ms` `p95` with `0` false blocks.

---

## Threats to Validity

- **Controlled Live Sample Size:** Experiment 2 ran `2` standardized tasks per arm (`n = 6` total) on a small Python corpus (`bench/corpus/python`); long-horizon live production sessions remain monitored post-activation.
- **Post-Activation Field Follow-Up:** Multi-day live production telemetry (`n = 115` sessions, `3,049` calls) confirming sustained `85.0%` code adoption and `97.1%` post-edit `reuse`/`impact` is recorded in [`2026-12-21_antigravity-live-activity.md`](2026-12-21_antigravity-live-activity.md).
