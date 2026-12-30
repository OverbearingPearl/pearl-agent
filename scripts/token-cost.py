#!/usr/bin/env python3
"""Read every `bill` entry in a PEARL log and print what the work cost.

    python3 scripts/token-cost.py [log]        # default: pearl-log.jsonl

Each bill is one round's ledger: prompt tokens up (of which `cached` the
endpoint served from its cache), completion tokens down (of which `reasoning`
was thinking), the wall time, and the streaming timing the endpoint reported
(`ttft_ms` to the first delta and `gen_ms` from first to last). The script sums
them per model and overall, so a change to what the agent sends can be read as a
token count before it is read as money, and a round's decode rate is
`gen_ms / down`. A bill that recorded no timing is left out of those two
readings rather than counted as zero.

A high cache share does not mean a small context. The report therefore prints
the absolute prompt total beside it, plus the average context per round, the
average fresh prompt per round, the output total, and the tool-result
characters that entered the context. The per-round and tool readings are
computed from the bills; older bills without `tool_output_chars` fall back to
the logged turn results.

A bill has one body in two spellings: plain JSON, or the log's `z1:` envelope
(base64 of gzip). The envelope is an on-disk saving, never a different bill,
so this meter unpacks it before reading.
"""
import base64
import collections
import gzip
import json
import sys


def unpack(content):
    """Undo the log's `z1:` envelope; leave plain or broken text as it is."""
    if content.startswith("z1:"):
        try:
            return gzip.decompress(base64.b64decode(content[3:])).decode("utf-8")
        except (ValueError, OSError):
            return content
    return content


def main(argv):
    path = argv[1] if len(argv) > 1 else "pearl-log.jsonl"
    total = collections.Counter()
    by_model = {}
    rows = set()
    timing = collections.Counter()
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
                bill = json.loads(unpack(entry.get("content") or ""))
            except ValueError:
                unreadable += 1
                continue
            cost = bill.get("cost") or {}
            bills += 1
            if entry.get("task"):
                rows.add(entry["task"])
            if cost.get("ttft_ms") is not None:
                timing["ttft_ms"] += cost["ttft_ms"]
                timing["ttft_rounds"] += 1
            if cost.get("gen_ms") is not None:
                timing["gen_ms"] += cost["gen_ms"]
                timing["gen_rounds"] += 1
                timing["gen_down"] += cost.get("down", 0) or 0
            keys = ("up", "down", "cached", "reasoning", "ms", "rounds")
            for key in keys:
                total[key] += cost.get(key, 0) or 0
            up = cost.get("up", 0) or 0
            cached = cost.get("cached", 0) or 0
            fresh = bill.get("added")
            if fresh is None:
                fresh = max(0, up - min(cached, up))
            total["fresh"] += fresh
            tool_chars = bill.get("tool_output_chars")
            if tool_chars is None:
                tool_chars = sum(
                    len(turn.get("result") or "")
                    for turn in (bill.get("turns") or [])
                )
            total["tool_chars"] += tool_chars
            total["tool_calls"] += sum(1 for _ in (bill.get("turns") or []))
            model = bill.get("model") or "unknown"
            row = by_model.setdefault(model, collections.Counter())
            row["bills"] += 1
            for key in keys:
                row[key] += cost.get(key, 0) or 0
            row["fresh"] += fresh
            row["tool_chars"] += tool_chars
            row["tool_calls"] += sum(1 for _ in (bill.get("turns") or []))
    if not bills:
        print(f"no bills in {path} ({unreadable} unreadable lines)")
        return 0
    share = 100.0 * total["cached"] / total["up"] if total["up"] else 0.0
    rounds = max(1, total["rounds"])
    avg_ctx = total["up"] / rounds
    avg_fresh = total["fresh"] / rounds
    print(f"{path}: {bills} bills, {unreadable} unreadable lines")
    print(f"  prompt   up       {total['up']:>12,d}  (cached {total['cached']:,d}, {share:.1f}%)")
    print(f"  context  avg/rd   {avg_ctx:>12,.0f}  ({total['up']:,d} prompt tokens over {total['rounds']:,d} rounds)")
    print(f"  fresh    avg/rd   {avg_fresh:>12,.0f}  ({total['fresh']:,d} fresh prompt tokens)")
    print(f"  answer   down     {total['down']:>12,d}  (thinking {total['reasoning']:,d})")
    calls = f"  ({total['tool_calls']:,d} calls)" if total["tool_calls"] else ""
    print(f"  tools    chars    {total['tool_chars']:>12,d}{calls}")
    print(f"  wait     ms       {total['ms']:>12,d}  over {total['rounds']:,d} rounds")
    if timing["ttft_rounds"]:
        mean = timing["ttft_ms"] / timing["ttft_rounds"]
        print(f"  ttft     ms       {timing['ttft_ms']:>12,d}  over {timing['ttft_rounds']:,d} measured rounds (mean {mean:,.0f} ms)")
    else:
        print("  ttft     ms               None  (no round recorded streaming timing)")
    if timing["gen_down"]:
        tpot = timing["gen_ms"] / timing["gen_down"]
        rate = timing["gen_down"] * 1000.0 / timing["gen_ms"]
        print(f"  decode   tpot       {tpot:>11.2f}  ms/token over {timing['gen_down']:,d} tokens ({rate:,.1f} tok/s)")
    else:
        print("  decode   tpot             None  (no round recorded streaming timing)")
    if rows:
        print(f"  rows              {len(rows):>12,d}  ({total['rounds'] / len(rows):.1f} rounds/row)")
    print(f"  total tokens      {total['up'] + total['down']:>12,d}")
    print("by model:")
    for model, row in sorted(by_model.items(), key=lambda kv: -(kv[1]["up"] + kv[1]["down"])):
        rounds = max(1, row["rounds"])
        print(
            f"  {model:<20} bills={row['bills']:>5d}  up={row['up']:>10,d}  "
            f"avg_ctx={row['up'] / rounds:>7,.0f}  fresh/rd={row['fresh'] / rounds:>6,.0f}  "
            f"down={row['down']:>8,d}  cached={row['cached']:>10,d}  "
            f"tools={row['tool_chars']:>9,d}  ms={row['ms']:>9,d}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
