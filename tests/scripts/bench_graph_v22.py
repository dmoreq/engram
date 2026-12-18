#!/usr/bin/env python3
"""Comprehensive offline scientific benchmark for engram v22 (RQ1, RQ2, RQ3).

Stdlib Python only. Measures:
- RQ1: Hybrid PPR beta sweep + context --hops 2 localization + impact parity (v21 vs v22)
- RQ2: SHA-256 frozen seeded oracle (Precision/Recall/F1/FPR + Wilson 95% CI) + 5-repo field scan
- RQ3: Scaling (cattrs..synth-200k), cold/warm p50/p95/p99/max, per-command Peak RSS, determinism, MCP parity
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import platform
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
SEEDED_ORACLE = REPO / "tests" / "fixtures" / "arch" / "seeded_oracle_v1.json"
CORPUS_DIR = REPO / "bench" / "kaggle-eval" / "corpus"

STOPWORDS = {
    "the", "and", "for", "with", "that", "this", "from", "when", "after", "before",
    "still", "returns", "instead", "find", "production", "file", "symbol", "responsible",
    "classify", "defect", "reply", "json", "only", "which", "test", "fails", "into",
}


def wilson_ci(k: int, n: int, z: float = 1.959963984540054) -> tuple[float, float, float]:
    if n <= 0:
        return (0.0, 0.0, 0.0)
    p = k / n
    denom = 1.0 + (z * z) / n
    center = (p + (z * z) / (2.0 * n)) / denom
    half = (z * math.sqrt((p * (1.0 - p) + (z * z) / (4.0 * n)) / n)) / denom
    return (round(p, 4), round(max(0.0, center - half), 4), round(min(1.0, center + half), 4))


def paired_bootstrap_ci(
    a: list[float], b: list[float], resamples: int = 10000, seed: int = 42
) -> dict:
    assert len(a) == len(b)
    n = len(a)
    if n == 0:
        return {"mean_diff": 0.0, "ci95": [0.0, 0.0], "win": 0, "tie": 0, "loss": 0}
    rng = random.Random(seed)
    diffs = [ai - bi for ai, bi in zip(a, b)]
    win = sum(1 for d in diffs if d > 1e-12)
    tie = sum(1 for d in diffs if abs(d) <= 1e-12)
    loss = sum(1 for d in diffs if d < -1e-12)
    boots = []
    for _ in range(resamples):
        s = 0.0
        for _ in range(n):
            s += diffs[rng.randrange(n)]
        boots.append(s / n)
    boots.sort()
    lo = boots[int(0.025 * resamples)]
    hi = boots[int(0.975 * resamples)]
    return {
        "mean_diff": round(sum(diffs) / n, 4),
        "ci95": [round(lo, 4), round(hi, 4)],
        "win": win,
        "tie": tie,
        "loss": loss,
    }


def pct(samples: list[float], q: float) -> float:
    if not samples:
        return 0.0
    s = sorted(samples)
    pos = (len(s) - 1) * q
    lo = math.floor(pos)
    hi = math.ceil(pos)
    if lo == hi:
        return round(s[lo], 2)
    return round(s[lo] + (s[hi] - s[lo]) * (pos - lo), 2)


def summarize_lat(samples: list[float]) -> dict:
    return {
        "n": len(samples),
        "p50_ms": pct(samples, 0.50),
        "p95_ms": pct(samples, 0.95),
        "p99_ms": pct(samples, 0.99),
        "max_ms": round(max(samples), 2) if samples else 0.0,
    }


def run_cmd(
    cmd: list[str], cwd: Path, env: dict[str, str] | None = None
) -> tuple[int, str, str, float]:
    t0 = time.perf_counter()
    p = subprocess.run(cmd, cwd=cwd, env=env, text=True, capture_output=True)
    dt_ms = (time.perf_counter() - t0) * 1000.0
    return p.returncode, p.stdout, p.stderr, dt_ms


def measure_peak_rss_mb(cmd: list[str], cwd: Path) -> float:
    if sys.platform == "darwin":
        p = subprocess.run(["/usr/bin/time", "-l", *cmd], cwd=cwd, text=True, capture_output=True)
        m = re.search(r"(\d+)\s+maximum resident set size", p.stderr)
        if m:
            return round(int(m.group(1)) / (1024 * 1024), 2)
    elif Path("/usr/bin/time").exists():
        p = subprocess.run(["/usr/bin/time", "-v", *cmd], cwd=cwd, text=True, capture_output=True)
        m = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", p.stderr)
        if m:
            return round(int(m.group(1)) / 1024.0, 2)
    return -1.0


def copy_repo_clean(src: Path, dst: Path) -> None:
    shutil.copytree(
        src,
        dst,
        ignore=shutil.ignore_patterns(".engram", ".git", "target", "__pycache__", ".venv", "node_modules"),
    )


def extract_rootcause_seed(sample: dict) -> tuple[str, str]:
    q = sample["question"]
    test_sym = ""
    m = re.search(r"([A-Za-z0-9_./-]+::[A-Za-z0-9_:]+)", q)
    if m:
        parts = m.group(1).split("::")
        test_sym = parts[-1].split("(")[0].strip()
    elif "::" in q:
        test_sym = q.split("::")[-1].split()[0].strip()
    # Extract deterministic non-stopword tokens from question before JSON prompt
    head = q.split("Reply with JSON")[0]
    tokens = re.findall(r"[A-Za-z_][A-Za-z0-9_]{2,}", head)
    kept = []
    seen = set()
    for tok in tokens:
        low = tok.lower()
        if low in STOPWORDS or low.startswith("test_"):
            continue
        if low not in seen:
            seen.add(low)
            kept.append(tok)
        if len(kept) >= 5:
            break
    seed = " ".join(kept) if kept else test_sym
    return test_sym, seed


def parse_ranked_symbols(stdout: str) -> list[tuple[str, str]]:
    out = []
    for line in stdout.splitlines():
        if line.startswith("eg:") or not line.strip():
            continue
        parts = line.split()
        if len(parts) >= 3 and (":" in parts[0] or "/" in parts[0]):
            fpath = parts[0].split(":")[0]
            qual = parts[2]
            out.append((fpath, qual))
    return out


def eval_rq1(eg_v22: str, eg_v21: str) -> dict:
    datasets = [
        ("cattrs", CORPUS_DIR / "cattrs", REPO / "bench/kaggle-eval/groundtruth/parts/rootcause.json", REPO / "bench/kaggle-eval/groundtruth/parts/impact.json"),
        ("clap", CORPUS_DIR / "clap", REPO / "bench/kaggle-eval/groundtruth/scale/clap/parts/rootcause.json", REPO / "bench/kaggle-eval/groundtruth/scale/clap/parts/impact.json"),
    ]
    betas = ["0.0", "0.15", "0.25", "0.40", "0.60"]
    ppr_results: dict[str, list[dict]] = {"v21_default": []}
    for b in betas:
        ppr_results[f"v22_beta_{b}"] = []

    context_rows = []
    impact_rows = []

    with tempfile.TemporaryDirectory(prefix="eg-rq1-") as tmp:
        for repo_name, src_repo, rc_path, imp_path in datasets:
            if not src_repo.exists():
                continue
            r21 = Path(tmp) / f"{repo_name}_v21"
            r22 = Path(tmp) / f"{repo_name}_v22"
            copy_repo_clean(src_repo, r21)
            copy_repo_clean(src_repo, r22)
            # Keep .git so v22 co-change mining works on pinned git history
            if (src_repo / ".git").exists():
                shutil.copytree(src_repo / ".git", r21 / ".git")
                shutil.copytree(src_repo / ".git", r22 / ".git")
            subprocess.run([eg_v21, "--no-journal", "build"], cwd=r21, check=True, capture_output=True)
            subprocess.run([eg_v22, "--no-journal", "build"], cwd=r22, check=True, capture_output=True)

            rc_samples = json.loads(rc_path.read_text())["samples"]
            for s in rc_samples:
                gt_file = s["gt"]["root_file"]
                gt_sym = s["gt"]["root_symbol"]
                gt_leaf = gt_sym.split(".")[-1].split("::")[-1]
                test_sym, seed = extract_rootcause_seed(s)

                # PPR eval on v21
                _, out21, _, ms21 = run_cmd(
                    [eg_v21, "--no-journal", "symbols", ".", "--ranked", "--seed", seed, "--limit", "20"],
                    cwd=r21,
                )
                ranked21 = parse_ranked_symbols(out21)
                files21 = [f for f, _ in ranked21]
                ppr_results["v21_default"].append(_score_rank(s["sample_id"], repo_name, gt_file, gt_sym, gt_leaf, ranked21, files21, ms21))

                # PPR beta sweep on v22
                for b in betas:
                    env = dict(os.environ, EG_PPR_COCHANGE_BETA=b)
                    _, out22, _, ms22 = run_cmd(
                        [eg_v22, "--no-journal", "symbols", ".", "--ranked", "--seed", seed, "--limit", "20"],
                        cwd=r22,
                        env=env,
                    )
                    ranked22 = parse_ranked_symbols(out22)
                    files22 = [f for f, _ in ranked22]
                    ppr_results[f"v22_beta_{b}"].append(_score_rank(s["sample_id"], repo_name, gt_file, gt_sym, gt_leaf, ranked22, files22, ms22))

                # Context 1-hop vs 2-hop
                if test_sym:
                    _, c21_1, _, _ = run_cmd([eg_v21, "--no-journal", "context", test_sym, "--hops", "1"], cwd=r21)
                    _, c21_2, _, _ = run_cmd([eg_v21, "--no-journal", "context", test_sym, "--hops", "2"], cwd=r21)
                    _, c22_1, _, _ = run_cmd([eg_v22, "--no-journal", "context", test_sym, "--hops", "1"], cwd=r22)
                    _, c22_2, _, _ = run_cmd([eg_v22, "--no-journal", "context", test_sym, "--hops", "2"], cwd=r22)
                    context_rows.append({
                        "sample_id": s["sample_id"],
                        "repo": repo_name,
                        "seed_sym": test_sym,
                        "v21_h1_file_hit": int(gt_file in c21_1),
                        "v21_h2_file_hit": int(gt_file in c21_2),
                        "v22_h1_file_hit": int(gt_file in c22_1),
                        "v22_h2_file_hit": int(gt_file in c22_2),
                        "v21_h2_sym_hit": int(gt_leaf in c21_2),
                        "v22_h2_sym_hit": int(gt_leaf in c22_2),
                        "v21_h2_bytes": len(c21_2.encode()),
                        "v22_h2_bytes": len(c22_2.encode()),
                    })

            # Impact eval
            imp_samples = json.loads(imp_path.read_text())["samples"]
            for s in imp_samples:
                target = s["eg_pack"][0][1] if s.get("eg_pack") else ""
                if not target:
                    continue
                gt_files = set(s["gt"]["affected_files"])
                _, i21, _, ms21 = run_cmd([eg_v21, "--no-journal", "impact", target], cwd=r21)
                _, i22, _, ms22 = run_cmd([eg_v22, "--no-journal", "impact", target], cwd=r22)
                p21 = _parse_impact_files(i21)
                p22 = _parse_impact_files(i22)
                impact_rows.append({
                    "sample_id": s["sample_id"],
                    "repo": repo_name,
                    "recall_v21": _recall(p21, gt_files),
                    "recall_v22": _recall(p22, gt_files),
                    "f1_v21": _f1(p21, gt_files),
                    "f1_v22": _f1(p22, gt_files),
                    "ms_v21": round(ms21, 2),
                    "ms_v22": round(ms22, 2),
                })

    ppr_summary = {}
    for arm, rows in ppr_results.items():
        n = len(rows)
        ppr_summary[arm] = {
            "n": n,
            "file_recall_5": round(sum(r["file_hit_5"] for r in rows) / max(1, n), 4),
            "file_recall_10": round(sum(r["file_hit_10"] for r in rows) / max(1, n), 4),
            "sym_recall_10": round(sum(r["sym_hit_10"] for r in rows) / max(1, n), 4),
            "file_mrr": round(sum(r["file_mrr"] for r in rows) / max(1, n), 4),
            "p95_ms": pct([r["ms"] for r in rows], 0.95),
        }

    ppr_comparisons = {
        "v22_beta025_vs_v21_file_r10": paired_bootstrap_ci(
            [r["file_hit_10"] for r in ppr_results["v22_beta_0.25"]],
            [r["file_hit_10"] for r in ppr_results["v21_default"]],
        ),
        "v22_beta025_vs_beta000_file_r10": paired_bootstrap_ci(
            [r["file_hit_10"] for r in ppr_results["v22_beta_0.25"]],
            [r["file_hit_10"] for r in ppr_results["v22_beta_0.0"]],
        ),
        "v22_beta025_vs_beta000_mrr": paired_bootstrap_ci(
            [r["file_mrr"] for r in ppr_results["v22_beta_0.25"]],
            [r["file_mrr"] for r in ppr_results["v22_beta_0.0"]],
        ),
    }

    ctx_n = len(context_rows)
    ctx_summary = {
        "n": ctx_n,
        "v21_h1_file_hit": round(sum(r["v21_h1_file_hit"] for r in context_rows) / max(1, ctx_n), 4),
        "v21_h2_file_hit": round(sum(r["v21_h2_file_hit"] for r in context_rows) / max(1, ctx_n), 4),
        "v22_h1_file_hit": round(sum(r["v22_h1_file_hit"] for r in context_rows) / max(1, ctx_n), 4),
        "v22_h2_file_hit": round(sum(r["v22_h2_file_hit"] for r in context_rows) / max(1, ctx_n), 4),
        "v21_h2_sym_hit": round(sum(r["v21_h2_sym_hit"] for r in context_rows) / max(1, ctx_n), 4),
        "v22_h2_sym_hit": round(sum(r["v22_h2_sym_hit"] for r in context_rows) / max(1, ctx_n), 4),
        "v22_vs_v21_h2_file_boot": paired_bootstrap_ci(
            [float(r["v22_h2_file_hit"]) for r in context_rows],
            [float(r["v21_h2_file_hit"]) for r in context_rows],
        ),
        "v22_h2_vs_h1_file_boot": paired_bootstrap_ci(
            [float(r["v22_h2_file_hit"]) for r in context_rows],
            [float(r["v22_h1_file_hit"]) for r in context_rows],
        ),
    }

    imp_n = len(impact_rows)
    imp_summary = {
        "n": imp_n,
        "v21_recall": round(sum(r["recall_v21"] for r in impact_rows) / max(1, imp_n), 4),
        "v22_recall": round(sum(r["recall_v22"] for r in impact_rows) / max(1, imp_n), 4),
        "v21_f1": round(sum(r["f1_v21"] for r in impact_rows) / max(1, imp_n), 4),
        "v22_f1": round(sum(r["f1_v22"] for r in impact_rows) / max(1, imp_n), 4),
        "recall_diff_boot": paired_bootstrap_ci(
            [r["recall_v22"] for r in impact_rows],
            [r["recall_v21"] for r in impact_rows],
        ),
    }

    return {
        "ppr_summary": ppr_summary,
        "ppr_comparisons": ppr_comparisons,
        "context_summary": ctx_summary,
        "impact_summary": imp_summary,
    }


def _score_rank(sid: str, repo: str, gt_file: str, gt_sym: str, gt_leaf: str, ranked: list[tuple[str, str]], files: list[str], ms: float) -> dict:
    # Deduplicate files preserving rank order
    uniq_files = []
    for f in files:
        if f not in uniq_files:
            uniq_files.append(f)
    file_rank = uniq_files.index(gt_file) + 1 if gt_file in uniq_files else 0
    sym_rank = 0
    for idx, (f, q) in enumerate(ranked, 1):
        if f == gt_file and (gt_sym == q or q.endswith(f".{gt_leaf}") or q.endswith(f"::{gt_leaf}") or q == gt_leaf):
            sym_rank = idx
            break
    return {
        "sample_id": sid,
        "repo": repo,
        "file_hit_5": int(0 < file_rank <= 5),
        "file_hit_10": int(0 < file_rank <= 10),
        "sym_hit_10": int(0 < sym_rank <= 10),
        "file_mrr": round(1.0 / file_rank, 4) if file_rank > 0 else 0.0,
        "ms": ms,
    }


def _parse_impact_files(stdout: str) -> set[str]:
    files = set()
    for line in stdout.splitlines():
        s = line.strip()
        if not s or s.startswith(("eg:", "direct", "transitive", "tests", "blast")):
            continue
        tok = s.split()[0].split(":")[0]
        if "/" in tok or tok.endswith((".py", ".rs", ".ts", ".js")):
            files.add(tok)
    return files


def _recall(pred: set[str], gt: set[str]) -> float:
    return len(pred & gt) / len(gt) if gt else 1.0


def _f1(pred: set[str], gt: set[str]) -> float:
    if not pred and not gt:
        return 1.0
    if not pred or not gt:
        return 0.0
    tp = len(pred & gt)
    p = tp / len(pred)
    r = tp / len(gt)
    return (2 * p * r / (p + r)) if (p + r) > 0 else 0.0


def eval_rq2(eg_v22: str) -> dict:
    oracle = json.loads(SEEDED_ORACLE.read_text(encoding="utf-8"))
    computed = hashlib.sha256(
        json.dumps(oracle["cases"], sort_keys=True, ensure_ascii=False).encode("utf-8")
    ).hexdigest()
    if computed != oracle["manifest_sha256"]:
        raise SystemExit(f"manifest_sha256 mismatch: {computed} != {oracle['manifest_sha256']}")

    case_results = []
    tp = fp = tn = fn = 0
    for c in oracle["cases"]:
        with tempfile.TemporaryDirectory(prefix=f"eg-rq2-{c['id']}-") as tmp:
            root = Path(tmp)
            for rel, content in c["files"].items():
                p = root / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(content, encoding="utf-8")
            subprocess.run([eg_v22, "--no-journal", "--root", str(root), "build"], check=True, capture_output=True)
            res = subprocess.run(
                [eg_v22, "--no-journal", "--root", str(root), *c["command"]],
                check=False,
                capture_output=True,
                text=True,
            )
            txt = res.stdout
            ok = all(sub in txt for sub in c["expected_substrings"]) and all(
                bad not in txt for bad in c["forbidden_substrings"]
            )
            pos = c["expected_positive"]
            if pos and ok:
                tp += 1
            elif pos and not ok:
                fn += 1
            elif not pos and ok:
                tn += 1
            else:
                fp += 1
            case_results.append({
                "id": c["id"],
                "detector": c["detector"],
                "language": c["language"],
                "expected_positive": pos,
                "passed": ok,
                "output_preview": txt[:300],
            })

    prec_ci = wilson_ci(tp, tp + fp)
    rec_ci = wilson_ci(tp, tp + fn)
    fpr_ci = wilson_ci(fp, fp + tn)
    f1 = round((2 * tp) / (2 * tp + fp + fn), 4) if (2 * tp + fp + fn) > 0 else 0.0

    # Field scan across 5 real repos
    field_repos = [
        ("engram", REPO),
        ("cattrs", CORPUS_DIR / "cattrs"),
        ("clap", CORPUS_DIR / "clap"),
        ("zod", CORPUS_DIR / "zod"),
        ("rxjs", CORPUS_DIR / "rxjs"),
    ]
    field_scan = {}
    with tempfile.TemporaryDirectory(prefix="eg-rq2-field-") as tmp:
        for rname, rsrc in field_repos:
            if not rsrc.exists():
                continue
            rdir = Path(tmp) / rname
            copy_repo_clean(rsrc, rdir)
            if (rsrc / ".git").exists():
                shutil.copytree(rsrc / ".git", rdir / ".git")
            subprocess.run([eg_v22, "--no-journal", "build"], cwd=rdir, check=True, capture_output=True)
            _, summary_out, _, _ = run_cmd([eg_v22, "--no-journal", "arch"], cwd=rdir)
            focus_dump = {}
            for focus in ["cycles", "drspaces", "coupling", "slim"]:
                _, fout, _, _ = run_cmd([eg_v22, "--no-journal", "arch", "--focus", focus, "--limit", "10", "--max-bytes", "8192"], cwd=rdir)
                focus_dump[focus] = [l for l in fout.splitlines() if l.strip()]
            field_scan[rname] = {"summary": summary_out.splitlines(), "focus": focus_dump}

    return {
        "manifest_sha256": oracle["manifest_sha256"],
        "seeded_counts": {"tp": tp, "fp": fp, "tn": tn, "fn": fn, "total": len(oracle["cases"])},
        "seeded_metrics": {
            "precision_wilson95": list(prec_ci),
            "recall_wilson95": list(rec_ci),
            "fpr_wilson95": list(fpr_ci),
            "f1": f1,
        },
        "seeded_cases": case_results,
        "field_scan": field_scan,
    }


def eval_rq3(eg_v22: str, eg_v21: str, runs: int, warmup: int) -> dict:
    corpora_specs = [
        ("cattrs", CORPUS_DIR / "cattrs", "build_converter"),
        ("zod", CORPUS_DIR / "zod", "parse"),
        ("rxjs", CORPUS_DIR / "rxjs", "subscribe"),
        ("clap", CORPUS_DIR / "clap", "get_matches"),
        ("engram", REPO, "run"),
    ]
    scaling = {}
    with tempfile.TemporaryDirectory(prefix="eg-rq3-") as tmp:
        # Add synthetic corpora
        synth85 = Path(tmp) / "synth-85k"
        synth200 = Path(tmp) / "synth-200k"
        subprocess.run([sys.executable, "-I", str(REPO / "tests/scripts/make_synth_corpus.py"), str(synth85), "--files", "2025"], check=True, capture_output=True)
        subprocess.run([sys.executable, "-I", str(REPO / "tests/scripts/make_synth_corpus.py"), str(synth200), "--files", "4800"], check=True, capture_output=True)
        all_corpora = corpora_specs + [("synth-85k", synth85, "entry_0000"), ("synth-200k", synth200, "entry_0000")]

        for name, src, hub_sym in all_corpora:
            if not src.exists():
                continue
            r21 = Path(tmp) / f"{name}_21"
            r22 = Path(tmp) / f"{name}_22"
            copy_repo_clean(src, r21)
            copy_repo_clean(src, r22)
            if (src / ".git").exists():
                shutil.copytree(src / ".git", r21 / ".git")
                shutil.copytree(src / ".git", r22 / ".git")

            entry = {"v21": {}, "v22": {}}
            for ver, bin_path, rdir in [("v21", eg_v21, r21), ("v22", eg_v22, r22)]:
                # Cold build (after clean .engram)
                shutil.rmtree(rdir / ".engram", ignore_errors=True)
                _, _, _, cold_build = run_cmd([bin_path, "--no-journal", "--root", ".", "build"], cwd=rdir)
                rss_build = measure_peak_rss_mb([bin_path, "--no-journal", "--root", ".", "build"], cwd=rdir)
                # No-op warm build latency
                warm_builds = []
                for _ in range(min(5, runs)):
                    _, _, _, ms = run_cmd([bin_path, "--no-journal", "--root", ".", "build"], cwd=rdir)
                    warm_builds.append(ms)

                entry[ver]["build_cold_ms"] = round(cold_build, 2)
                entry[ver]["build_noop"] = summarize_lat(warm_builds)
                entry[ver]["build_rss_mb"] = rss_build

                cmds = {
                    "symbols_ranked": [bin_path, "--no-journal", "--root", ".", "symbols", ".", "--ranked", "--limit", "20"],
                    "context_hops2": [bin_path, "--no-journal", "--root", ".", "context", hub_sym, "--hops", "2"],
                    "impact": [bin_path, "--no-journal", "--root", ".", "impact", hub_sym],
                }
                if ver == "v22":
                    cmds["arch_all"] = [bin_path, "--no-journal", "--root", ".", "arch"]
                    cmds["arch_cycles"] = [bin_path, "--no-journal", "--root", ".", "arch", "--focus", "cycles"]
                    cmds["arch_slim"] = [bin_path, "--no-journal", "--root", ".", "arch", "--focus", "slim"]
                    cmds["arch_drspaces"] = [bin_path, "--no-journal", "--root", ".", "arch", "--focus", "drspaces"]

                for cname, cmd in cmds.items():
                    _, _, _, cold_ms = run_cmd(cmd, cwd=rdir)
                    for _ in range(warmup):
                        run_cmd(cmd, cwd=rdir)
                    lats = []
                    for _ in range(runs):
                        _, _, _, ms = run_cmd(cmd, cwd=rdir)
                        lats.append(ms)
                    rss = measure_peak_rss_mb(cmd, cwd=rdir)
                    res = summarize_lat(lats)
                    res["cold_ms"] = round(cold_ms, 2)
                    res["peak_rss_mb"] = rss
                    entry[ver][cname] = res

            # Stats metadata from v22
            _, st_out, _, _ = run_cmd([eg_v22, "--no-journal", "--root", ".", "stats"], cwd=r22)
            entry["stats"] = st_out.strip()
            scaling[name] = entry

        # 10/10 Determinism on engram and cattrs
        det = {}
        for dname in ["engram", "cattrs"]:
            rdir = Path(tmp) / f"{dname}_22"
            hashes = []
            for _ in range(10):
                _, out, _, _ = run_cmd([eg_v22, "--no-journal", "arch"], cwd=rdir)
                hashes.append(hashlib.sha256(out.encode("utf-8")).hexdigest())
            det[dname] = {"runs": 10, "unique_hashes": len(set(hashes)), "pass": len(set(hashes)) == 1}

        # CLI vs MCP byte parity on engram (strip MCP telemetry/directive footer)
        rdir = Path(tmp) / "engram_22"
        _, cli_arch, _, _ = run_cmd([eg_v22, "--no-journal", "arch"], cwd=rdir)
        mcp_req = "\n".join([
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "bench", "version": "1"}}}),
            json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "arch", "arguments": {}}}),
        ]) + "\n"
        p = subprocess.run([eg_v22, "--no-journal", "mcp"], cwd=rdir, input=mcp_req, text=True, capture_output=True)
        mcp_arch = ""
        for line in p.stdout.splitlines():
            try:
                msg = json.loads(line)
                if msg.get("id") == 2:
                    mcp_arch = msg["result"]["content"][0]["text"]
            except Exception:
                pass
        mcp_body = mcp_arch.split("\ndirectives (")[0].split("\n───\n")[0].rstrip("\n")
        cli_body = cli_arch.rstrip("\n")
        parity = {"pass": cli_body == mcp_body and len(cli_body) > 0, "cli_bytes": len(cli_body.encode()), "mcp_body_bytes": len(mcp_body.encode()), "mcp_full_bytes": len(mcp_arch.encode())}

    return {"scaling": scaling, "determinism": det, "cli_mcp_parity": parity}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--eg-v22", required=True)
    ap.add_argument("--eg-v21", required=True)
    ap.add_argument("--out", default=str(REPO / "bench/baselines/graph-v22-benchmark.json"))
    ap.add_argument("--runs", type=int, default=21)
    ap.add_argument("--warmup", type=int, default=3)
    ap.add_argument("--arm-label", default="A0")
    args = ap.parse_args()

    eg_v21 = str(Path(args.eg_v21).resolve())
    eg_v22 = str(Path(args.eg_v22).resolve())
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)

    meta = {
        "arm_label": args.arm_label,
        "platform": platform.platform(),
        "machine": platform.machine(),
        "python": platform.python_version(),
        "v21_version": subprocess.check_output([eg_v21, "--version"], text=True).strip(),
        "v22_version": subprocess.check_output([eg_v22, "--version"], text=True).strip(),
        "runs": args.runs,
        "warmup": args.warmup,
    }
    print("[1/3] Running RQ1 (PPR beta sweep + context --hops 2 + impact)...", flush=True)
    rq1 = eval_rq1(eg_v22, eg_v21)
    print("[2/3] Running RQ2 (Seeded oracle + 5-repo field scan)...", flush=True)
    rq2 = eval_rq2(eg_v22)
    print("[3/3] Running RQ3 (Scaling up to synth-200k + determinism + parity)...", flush=True)
    rq3 = eval_rq3(eg_v22, eg_v21, args.runs, args.warmup)

    payload = {"meta": meta, "rq1": rq1, "rq2": rq2, "rq3": rq3}
    out_path.write_text(json.dumps(payload, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"Saved benchmark JSON to {out_path}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
