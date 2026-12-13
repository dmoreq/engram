#!/usr/bin/env python3
"""Compare a v2.1 run tree against the v2 baseline and emit a Markdown table.

Reads `*.run.json` files from two roots, pairs by (model, category), and
reports the routed-arm scores plus the Phase 5 acceptance signals.
"""

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from summarize_runs_v2 import CATEGORIES, load_runs, mean, median  # noqa: E402

KEY_MISS_RE = re.compile(r"key=False")
FLAG_TRUE_RE = re.compile(r"flag=True")


def routed_by_category(rows: list[dict], model: str, category: str) -> list[dict]:
    return [r for r in rows if r["model"] == model and r["category"] == category and r["arm"] == "engram-routed"]


def key_miss_count(rows: list[dict]) -> int:
    """memory rows where the answer named no rule key but claimed a verdict."""
    return sum(
        1
        for r in rows
        if r["category"] == "memory" and r["arm"] == "engram-routed" and r["key_miss"]
    )


def model_label(slug: str) -> str:
    return slug.split("/")[-1].replace("@default", "")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True, help="v2 results root")
    parser.add_argument("--new", required=True, help="v2.1 results root")
    parser.add_argument("--out", default="")
    args = parser.parse_args()
    base = load_runs(Path(args.base))
    new = load_runs(Path(args.new))
    if not base or not new:
        raise SystemExit("both roots must contain *.run.json")

    models = sorted({r["model"] for r in new})
    lines = [
        "## v2.1 vs v2 baseline (engram-routed)",
        "",
        "| model | category | v2 | v2.1 | delta (pp) | v2 exh | v2.1 exh | v2 eg_share | v2.1 eg_share | in-tok savings v2 -> v2.1 |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    core_positive = 0
    for model in models:
        core_delta = 0.0
        core_n = 0
        for cat in CATEGORIES:
            b = routed_by_category(base, model, cat)
            n = routed_by_category(new, model, cat)
            if not b or not n:
                continue
            sb, sn = mean([r["score"] for r in b]), mean([r["score"] for r in n])
            tc_b = sum(r["tool_calls"] for r in b) or 1
            tc_n = sum(r["tool_calls"] for r in n) or 1
            share_b = sum(r["eg_calls"] for r in b) / tc_b
            share_n = sum(r["eg_calls"] for r in n) / tc_n
            def arm_savings(eng: list[dict], root: list[dict]) -> float:
                db = [
                    r for r in root if r["model"] == model and r["category"] == cat and r["arm"] == "baseline-fs"
                ]
                if not db or not eng:
                    return 0.0
                bt = mean([r["input_tokens"] for r in db])
                et = mean([r["input_tokens"] for r in eng])
                return 1 - et / bt if bt else 0.0

            sav_b = arm_savings(b, base)
            sav_n = arm_savings(n, new)
            lines.append(
                f"| {model_label(model)} | {cat} | {sb:.3f} | {sn:.3f} | {100 * (sn - sb):+.1f} | "
                f"{mean([float(r['exhausted']) for r in b]):.0%} | {mean([float(r['exhausted']) for r in n]):.0%} | "
                f"{share_b:.0%} | {share_n:.0%} | {sav_b:.0%} -> {sav_n:.0%} |"
            )
            if cat in ("impact", "rootcause"):
                core_delta += (sn - sb) * len(n)
                core_n += len(n)
        if core_n:
            core_pp = 100 * core_delta / core_n
            if core_pp >= 3.0:
                core_positive += 1
            lines.append(f"| {model_label(model)} | **core (impact+rootcause)** | | | **{core_pp:+.1f}** | | | | | |")

    lines += ["", "### Phase 5 gates", ""]

    def nano_impact() -> tuple[float, float]:
        for model in models:
            if "gpt-5.4-nano" not in model:
                continue
            b = routed_by_category(base, model, "impact")
            n = routed_by_category(new, model, "impact")
            if b and n:
                return mean([r["score"] for r in b]), mean([r["score"] for r in n])
        return 0.0, 0.0

    ib, inn = nano_impact()
    lines += [
        f"- Core delta `>= +3 pp` on `>= 4/5` models: **{core_positive}/{len(models)}** met.",
        f"- `gpt-5.4-nano` impact `{ib:.3f} -> {inn:.3f}` (gate `>= 0.800`): **{'met' if inn >= 0.8 else 'not met'}**.",
    ]
    for label, root in (("v2", base), ("v2.1", new)):
        mem = [r for r in root if r["category"] == "memory" and r["arm"] == "engram-routed"]
        total = len(mem)
        miss = key_miss_count(mem)
        lines.append(f"- `memory` key-miss rows {label}: **{miss}/{total}**.")
    for label, root in (("v2", base), ("v2.1", new)):
        rc = [r for r in root if r["category"] == "rootcause" and r["arm"] == "engram-routed"]
        if rc:
            share = sum(r["eg_calls"] for r in rc) / (sum(r["tool_calls"] for r in rc) or 1)
            lines.append(f"- `rootcause` eg_share {label}: **{share:.0%}** (gate `>= 30%`).")
    text = "\n".join(lines) + "\n"
    if args.out:
        Path(args.out).write_text(text, encoding="utf-8")
        print(f"wrote {args.out}")
    else:
        print(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
