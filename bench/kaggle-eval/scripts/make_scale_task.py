#!/usr/bin/env python3
"""Render a self-contained scale-task file from `tasks/engram_eval_v2.py`.

The Kaggle push command validates the `@task` name with a static AST pass, so
the name must be a literal; and the pushed file must be self-contained (the
runner has no sibling modules). This script injects the literal task name and
writes `results/scale-task/engram_eval_scale.py` for
`kaggle benchmarks tasks push engram-eval-scale -f <out>`.
"""

import argparse
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_SRC = ROOT / "tasks" / "engram_eval_v2.py"
DEFAULT_OUT = ROOT / "results" / "scale-task" / "engram_eval_scale.py"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--name", default="engram-eval-scale")
    parser.add_argument("--src", default=str(DEFAULT_SRC))
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    args = parser.parse_args()
    src = Path(args.src).read_text(encoding="utf-8")
    needle = "name=TASK_NAME,"
    if needle not in src:
        raise SystemExit(f"decorator anchor {needle!r} not found")
    rendered = src.replace(needle, f'name="{args.name}",', 1)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(rendered, encoding="utf-8")
    print(f"wrote {out} (task name {args.name})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
