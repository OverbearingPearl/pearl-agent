# 218. Remove the per-window spend notice

Date: 2026-12-30

## Status

Accepted.

## Context

"A row that has billed a whole context window upstream without settling" wrote
a queue notice once per whole window:

`spend: 26 rounds have billed 1.0m up, 71.9k of it new -- the rest was this
conversation re-sent every round`

The notice repeated the same sentence at every window boundary of a long row,
with only its counters growing. The report already carries every round's bill
and the status row carries the row's running cost; the notice added no fact a
person could act on. Its second half also misled: cached prefix tokens are
still consumed and billed at the cache rate, and compaction rewrites the
conversation rather than merely re-sending it. The cache-fall notice already
marks the one spend event a human can act on (a rewritten prefix or an evicted
cache), and the oneshot spend ceiling notice already announces the one spend
event that stops a row.

## Options considered

- **Keep the notice as it is.** Rejected: it is a recurring, non-actionable
  line in the report, and its explanation of the total invites a wrong reading
  of how caching works.
- **Shorten it to the two numbers and a shorter cadence.** Rejected: the
  numbers are already in the report's bills and the status row; changing the
  cadence still leaves a notification that says nothing new.
- **Remove the per-window notice and its bookkeeping.** Chosen: the per-round
  bills, the status row, the cache-fall notice and the oneshot spend ceiling
  remain, so nothing actionable is lost.

## Decision

`Runner::tell_the_spend`, the `spend_told` map and its cleanup on settle are
removed, along with the now-unused `rounds` parameter of `Runner::learn`. The
architecture note no longer claims a per-window spend note.

## Consequences

Long rows no longer emit a repeated `spend:` line into the report at each
context-window multiple. A human who wants the cumulative prompt tokens of a
row sums the report's bills or reads the status-row spend; a cache let-go and a
oneshot spend ceiling are still announced where they occur.

Cost: the row's cumulative billed prompt tokens are no longer stated as one
sentence in the report, so a human who would have noticed "this row has paid
for its window twice" must read it from the bills or the status row.
