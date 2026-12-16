# 92. Why an unpriced answer is asked again

Date: 2026-12-12

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

On a fresh deepseek-chat log, twelve rows given ordinary work wrote no
`plan` block at all. The first answer called tools, and the price anchor built
for the round that writes the price was spent on a row that had already begun
its work. A price written after the tools have run is a report, not an
estimate, and the rows that read the ledger afterwards have nothing to compare
it with.

## Options considered

- Fail a row whose first answer has no `plan` block. Rejected: the model's
  missing line is not a reason to stop the human's work.
- Keep running and mark the row unpriced, as before. Rejected: the price anchor
  reaches a row that then spends its first request on tools, so the anchor has
  nothing to correct.
- Ask once for the price before any tool runs, then do the work whatever the
  second answer says. Chosen.
- Ask until a price appears. Rejected: a model that cannot write the line once
  has a fault to report, not a loop the human should pay for.

## Decision

The runner parses a price from the first answer. If there is none, it bills and
logs that answer as `no plan`, appends a correction naming the three lines the
price owes, and asks the model once more before it runs any tool from the
unpriced answer. The retry carries the same price anchor as the first request,
because it is still the round that writes the price. A second answer without a
plan goes through unpriced: the report says what happened, and the work the
human asked for is not held hostage to a line the model will not write.

The numbers are still recorded, not enforced. This is a retry on a missing
promise, not a gate on the number written in it (ADR 91).

## Consequences

The first answer of a row that forgets its price now costs one extra request,
and no tool from that answer runs. Both answers and the correction stay in the
log and the report, so a row that needed the retry can be read as one. The
anchor reaches the retry, so the second price is written against the same real
bills the first price would have used.

Cost: one extra billed round per row whose first answer forgets to price,
bounded at one. A model that misses the price twice still does the work
unpriced, and the human sees that it did.
