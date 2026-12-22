#!/usr/bin/env python3
"""Read every `bill` entry in a PEARL log and print what the work cost.

    python3 scripts/token-cost.py [log]        # default: pearl-log.jsonl

Each bill is one round's ledger: prompt tokens up (of which `cached` the
endpoint served from its cache), completion tokens down (of which `reasoning`
was thinking), and the wall time. The script sums them per model and overall,
so a change to what the agent sends can be read as a token count before it is
read as money.
"""
import collections
import json
import sys


def main(argv):
    path = argv[1] if len(argv) > 1 else "pearl-log.jsonl"
    total = collections.Counter()
    by_model = {}
    bills = 0
    unreadable = 0
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if not line:
                continue
            try:
                entry = json.loads(line)
            except ValueError:
                unreadable += 1
                continue
            if entry.get("role") != "bill":
                continue
            try:
                bill = json.loads(entry.get("content") or "")
            except ValueError:
                unreadable += 1
                continue
            cost = bill.get("cost") or {}
            bills += 1
            keys = ("up", "down", "cached", "reasoning", "ms", "rounds")
            for key in keys:
                total[key] += cost.get(key, 0) or 0
            model = bill.get("model") or "unknown"
            row = by_model.setdefault(model, collections.Counter())
            row["bills"] += 1
            for key in keys:
                row[key] += cost.get(key, 0) or 0
    if not bills:
        print(f"no bills in {path} ({unreadable} unreadable lines)")
        return 0
    share = 100.0 * total["cached"] / total["up"] if total["up"] else 0.0
    print(f"{path}: {bills} bills, {unreadable} unreadable lines")
    print(f"  prompt   up       {total['up']:>12,d}  (cached {total['cached']:,d}, {share:.1f}%)")
    print(f"  answer   down     {total['down']:>12,d}  (thinking {total['reasoning']:,d})")
    print(f"  wait     ms       {total['ms']:>12,d}  over {total['rounds']:,d} rounds")
    print(f"  total tokens      {total['up'] + total['down']:>12,d}")
    print("by model:")
    for model, row in sorted(by_model.items(), key=lambda kv: -(kv[1]["up"] + kv[1]["down"])):
        print(
            f"  {model:<20} bills={row['bills']:>5d}  up={row['up']:>10,d}  "
            f"down={row['down']:>8,d}  cached={row['cached']:>10,d}  ms={row['ms']:>9,d}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
