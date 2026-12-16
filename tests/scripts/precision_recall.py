#!/usr/bin/env python3
"""G2 — precision + recall of `eg callers` against the 30 frozen GT rows.

Recall: a GT row hits when eg's caller pointers for the row's callee qualname
contain the row's caller file:line; when eg exits 2 (ambiguous symbol), the
row hits only if the true callee qualname appears in the candidate list
(tasks.md scoring contract). Dynamic rows (G28) are excluded from both
denominators per spec.

Precision: every emitted pointer for the queried callees is verified against
the vihap working tree — the source line must contain the callee's short name
followed by "(" (a real call site). EXTRACTED-tier precision uses the same
verification (eg emits only EXTRACTED-tier pointers for these queries).

Wilson 95% intervals are computed from the binomial standard formulas.

Usage: precision_recall.py <vihap-root> <eg-binary> <ground-truth.md>
Exit 0 when the historical gate passes; prints the gate verdict.
"""
import math
import re
import subprocess
import sys
from pathlib import Path


def run_eg(
    eg: str, root: Path, args: list[str], env: dict[str, str] | None = None
) -> subprocess.CompletedProcess:
    """Run eg with journaling off; shared by the measurement scripts."""
    return subprocess.run(
        [eg, "--root", str(root), "--no-journal", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=120,
        env=env,
    )

ROW_RE = re.compile(
    r"^\|\s*(G\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|\s*\[x\]\s*\|\s*$"
)


def wilson(k, n, z=1.96):
    if n == 0:
        return 0.0, 0.0, 0.0
    p = k / n
    denom = 1 + z * z / n
    center = p + z * z / (2 * n)
    spread = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n))
    return p, max(0.0, (center - spread) / denom), min(1.0, (center + spread) / denom)


def parse_gt(path):
    rows = []
    for line in open(path):
        m = ROW_RE.match(line.strip())
        if not m:
            continue
        gid, caller, callee, kind = m.groups()
        # Strip prose annotations from the callee cell ("... (note text)").
        callee = callee.split(" (")[0].strip()
        rows.append((gid, caller, callee, kind))
    return rows


def eg_callers(eg, root, qualname):
    proc = subprocess.run(
        [eg, "callers", qualname, "--limit", "10000", "--root", root],
        capture_output=True, text=True,
    )
    if proc.returncode == 0:
        pointers = set()
        for line in proc.stdout.splitlines():
            if line.startswith("eg:") or line.startswith("showing "):
                continue
            # R7 pointer lines may carry an identity detail after the
            # pointer ("src/query.rs:1499 src.query.collect_output"); parse
            # the leading path:line, not a colon split of the whole line.
            m = re.match(r"^(\S+:\d+)\b", line.strip())
            if m:
                pointers.add(m.group(1))
        return pointers, None
    if proc.returncode == 2:
        candidates = set()
        for line in proc.stdout.splitlines():
            if re.match(r"^\S+:\d+ \S+$", line.strip()):
                candidates.add(line.strip().split(" ", 1)[1])
        return None, candidates
    return set(), None


def targets_for(callee: str) -> list[str]:
    """Query targets for one GT callee.

    Constructor rows: a class without an explicit __init__ keeps the class
    symbol as the call target — accept the class qualname too.
    """
    targets = [callee]
    if callee.endswith(".__init__"):
        targets.append(callee[: -len(".__init__")])
    return targets


def collect_pointers(eg: str, root: str, rows: list) -> dict:
    """Fetch and cache eg caller data for every GT callee target."""
    callee_pointers = {}
    for callee in (t for row in rows for t in targets_for(row[2])):
        if callee not in callee_pointers:
            callee_pointers[callee] = eg_callers(eg, root, callee)
    return callee_pointers


def row_hits(caller: str, callee: str, target_data: list) -> bool:
    """Score one GT row under the ambiguity-credit contract."""
    for pointers, candidates in target_data:
        if candidates is not None and callee in candidates:
            return True  # true callee in candidate list (AMBIGUOUS contract)
        if pointers is not None and caller in pointers:
            return True
    return False


def score_rows(scored: list, callee_pointers: dict) -> tuple[int, int, list[str]]:
    """Return (hits, site_hits, misses) for the scored GT rows."""
    hits = 0
    site_hits = 0
    misses = []
    for gid, caller, callee, _kind in scored:
        target_data = [callee_pointers[t] for t in targets_for(callee)]
        if any(pointers is not None and caller in pointers for pointers, _c in target_data):
            site_hits += 1
        if row_hits(caller, callee, target_data):
            hits += 1
        else:
            misses.append(f"{gid}: {caller} not in callers of {callee}")
    return hits, site_hits, misses


def verdict(value: float, target: float) -> str:
    """Gate cell text for one measured rate against its target."""
    return "PASS" if value >= target else "FAIL"


def split_rows(rows: list) -> tuple[list, list]:
    """Split parsed GT rows into (scored, dynamic) per the spec denominators."""
    scored = [r for r in rows if not r[2].startswith("(dynamic)")]
    dynamic = [r for r in rows if r[2].startswith("(dynamic)")]
    return scored, dynamic


def print_details(misses: list, bad: list) -> None:
    """Print the recall-miss and precision-failure detail blocks."""
    if misses:
        print("recall misses:")
        for m in misses:
            print(f"  {m}")
    if bad:
        print("precision failures:")
        for b in bad[:10]:
            print(f"  {b}")


def short_name(callee: str) -> str:
    """Short symbol name; a constructor row maps back to its CLASS name."""
    short = callee.rsplit(".", 1)[-1]
    if short in ("__init__", "constructor"):
        short = callee.rsplit(".", 2)[-2]
    return short


def pointer_is_call_site(root: str, ptr: str, short: str) -> bool | None:
    """True when the pointer line contains `short(`; None when unreadable."""
    path, line = ptr.split(":", 1)
    try:
        src = open(f"{root}/{path}").read().splitlines()
        text_line = src[int(line) - 1]
    except (OSError, IndexError):
        return None
    return re.search(rf"\b{re.escape(short)}\(", text_line) is not None


def checked_pointers(callee_pointers: dict) -> list[tuple[str, str]]:
    """Flatten (short name, pointer) pairs in the original callee/pointer order."""
    pairs = []
    for callee, (pointers, _c) in callee_pointers.items():
        if pointers is None:
            continue
        pairs.extend((short_name(callee), ptr) for ptr in sorted(pointers))
    return pairs


def verify_pointers(root: str, callee_pointers: dict) -> tuple[int, int, list[str]]:
    """Verify every emitted pointer against the source.

    Returns (verified, total_checked, bad).
    """
    pairs = checked_pointers(callee_pointers)
    verified = 0
    bad = []
    for short, ptr in pairs:
        ok = pointer_is_call_site(root, ptr, short)
        if ok is None:
            bad.append(f"{ptr} (unreadable)")
        elif ok:
            verified += 1
        else:
            bad.append(ptr)
    return verified, len(pairs), bad


def main():
    root, eg, gt_path = sys.argv[1], sys.argv[2], sys.argv[3]
    rows = parse_gt(gt_path)
    scored, dynamic = split_rows(rows)

    callee_pointers = collect_pointers(eg, root, scored)
    hits, site_hits, misses = score_rows(scored, callee_pointers)
    recall, rlo, rhi = wilson(hits, len(scored))
    verified, total_checked, bad = verify_pointers(root, callee_pointers)
    precision, plo, phi = wilson(verified, total_checked)

    print("| gate | value | wilson 95% | target | verdict |")
    print("|------|-------|------------|--------|---------|")
    print(f"| recall | {hits}/{len(scored)} = {recall:.0%} | [{rlo:.0%}, {rhi:.0%}] | >= 70% | {verdict(recall, 0.70)} |")
    site_recall, site_lo, site_hi = wilson(site_hits, len(scored))
    print(f"| caller-site recall (no ambiguity credit) | {site_hits}/{len(scored)} = {site_recall:.0%} | [{site_lo:.0%}, {site_hi:.0%}] | informational | — |")
    print(f"| precision (call-site verified) | {verified}/{total_checked} = {precision:.0%} | [{plo:.0%}, {phi:.0%}] | >= 80% | {verdict(precision, 0.80)} |")
    print(f"| EXTRACTED-tier precision | {precision:.0%} | [{plo:.0%}, {phi:.0%}] | >= 95% | {verdict(precision, 0.95)} |")
    print(f"dynamic rows excluded: {', '.join(r[0] for r in dynamic) or 'none'}")
    print_details(misses, bad)
    gate = recall >= 0.70 and precision >= 0.80
    print(f"G2 VERDICT: {'PASS' if gate else 'FAIL'}")
    return 0 if gate else 1


if __name__ == "__main__":
    sys.exit(main())
