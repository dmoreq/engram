"""Run one Kaggle task operation and record observed Model Proxy quota spend."""

import argparse
import fcntl
import json
import subprocess
from pathlib import Path

from llm_client import quota, quota_delta_usd, usd


PERIODS = ("daily", "monthly")


def cents(value) -> int:
    amount = round(100 * usd(value))
    if amount < 0:
        raise ValueError("Negative quota value")
    return amount


def read_quota(kaggle: Path) -> dict:
    balances = quota(kaggle)
    for period in PERIODS:
        row = balances[period]
        for field in ("used", "remaining", "total"):
            value = row[field]
            if not isinstance(value, str) or not value.startswith("$"):
                raise ValueError(f"Invalid {period} quota field {field}")
            cents(value)
    return balances


def write_record(path: Path, record: dict) -> None:
    pending = path.with_suffix(".tmp")
    pending.write_text(json.dumps(record, indent=2) + "\n")
    pending.replace(path)


def previous_spend(ledger: Path, day: int) -> tuple[int, int]:
    daily = total = 0
    for path in ledger.glob("day-*-*.json"):
        record = json.loads(path.read_text())
        if record.get("status") != "complete":
            raise ValueError(f"Reconcile incomplete batch {path.name}")
        amount = max(cents(record["spend_usd"][f"{period}_usd"]) for period in PERIODS)
        total += amount
        if record["day"] == day:
            daily += amount
    return daily, total


def execute(args) -> None:
    path = args.ledger / f"day-{args.day}-{args.batch}.json"
    if path.exists():
        raise ValueError(f"Batch {args.batch} already has a record")
    daily, total = previous_spend(args.ledger, args.day)
    before = read_quota(args.kaggle)
    limit = cents(args.max_batch_usd)
    available = min(
        1000 - daily,
        2000 - total,
        *(cents(before[period]["remaining"]) for period in PERIODS),
    )
    if not 0 < limit <= available:
        raise ValueError(f"Batch ceiling {limit} cents exceeds {available} cents available")

    record = {"day": args.day, "status": "submitted", "quota_before": before}
    write_record(path, record)
    print(f"{args.batch}: confirmed daily and monthly balance before submit", flush=True)
    command = [str(args.kaggle), "benchmarks", "tasks", *args.command, "--wait", "0"]
    try:
        result = subprocess.run(command, check=False, timeout=1950)
        record["returncode"] = result.returncode
    finally:
        after = read_quota(args.kaggle)
        record.update(quota_after=after, spend_usd=quota_delta_usd(before, after))
        write_record(path, record)
    monthly_spend = cents(record["spend_usd"]["monthly_usd"])
    daily_spend = cents(record["spend_usd"]["daily_usd"])
    # Kaggle rounds the two displayed quota balances independently.
    charged = max(monthly_spend, daily_spend)
    if result.returncode != 0 or abs(monthly_spend - daily_spend) > 1 or charged > limit:
        raise ValueError(f"{args.batch} needs reconciliation before another batch. See {path}")
    record["status"] = "complete"
    write_record(path, record)
    print(f"{args.batch}: observed spend up to ${charged / 100:.2f}", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kaggle", type=Path, required=True)
    parser.add_argument("--ledger", type=Path, required=True)
    parser.add_argument("--day", type=int, choices=(1, 2), required=True)
    parser.add_argument("--batch", required=True)
    parser.add_argument("--max-batch-usd", required=True)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if not args.batch or not all(c in "abcdefghijklmnopqrstuvwxyz0123456789-" for c in args.batch):
        parser.error("Batch name must contain only lowercase letters, digits, and hyphens")
    if args.command[:1] == ["--"]:
        args.command.pop(0)
    if len(args.command) < 2 or args.command[0] not in ("push", "run"):
        parser.error("Supply a Kaggle tasks push or run command")
    args.ledger.mkdir(parents=True, exist_ok=True)
    try:
        with (args.ledger / "lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            execute(args)
    except (KeyError, OSError, ValueError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
