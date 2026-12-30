# 225. Alert the decode rate on a time-weighted minute rate, not its worst sample

Date: 2026-12-30

## Status

Accepted. Amends
[206](0206-read-the-status-row-from-the-last-minute-s-worst-and-default-to-cautious-flow.md)
and
[214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md).

## Context

The status row showed the last minute's decode rate in red at 6k or 7k tokens per
second. Two separate readings were painted as one line:

- The number was the arithmetic mean of each round's own `down * 1000 / gen_ms`.
  A round whose first and last deltas arrived a millisecond or three apart -- a
  short reply that streams in one burst, an answer whose last chunk carries the
  rest of the text -- reports tens of thousands of tokens per second on its own.
  One such sample out of fifty in the minute pulled the mean from 270/s to
  2,500/s or more.
- The alert read the minute's *minimum* per-round rate. The same minute that
  showed the huge mean was red because one other round in it ran at 185/s, so the
  number and the colour named different rounds.

The sliding minute's arithmetic mean of rates is also not a throughput: a round
that ran for 10 ms weighs as much as one that ran for 20 seconds. The telemetry
Flow card painted the same weighted-free average beside the same minimum.

## Options considered

- **Keep the arithmetic mean and only fix the alert.** Rejected: the number is
  still wrong, and `dec 2500/s` is not a throughput anyone can act on.
- **Ignore rounds under a minimum `gen_ms`.** Rejected: the cutoff is arbitrary,
  a fast round is a real round, and the same round's rate is still unweighted
  beside a long slow one.
- **Drop the decode item from the status row.** Rejected: a slow endpoint is
  what the row is for.
- **Weight each round's rate by the time it ran and alert on that same
  rate.** Chosen: the minute's rate becomes `sum(down) / sum(gen_ms)` over the
  minute's rounds, a true tokens-per-second rate that no one short round can
  distort, and the colour reads the number it paints.

## Decision

`pearl-gauge` replaces the decode average's plain average and its separate
minimum with one `Sticky` aggregate, `Aggregate::Rate`: each `(rate, weight)`
sample is weighted by the round's `gen_ms`, the minute's value is the rounded
`sum(rate * weight) / sum(weight)`, and the same value is both displayed and
alerted on. `EndpointWindow` drops `decode_worst_per_s`; `SLOW_DECODE_PER_S`
stays at 200/s. The status row's `dec` item and the telemetry Flow card paint
that rate, and `App::item_is_loud` reads `decode_avg_per_s <= 200`. TTFT keeps
its worst-sample alert; the cache share keeps the average alert from ADR 224.

Breaking change to the published `EndpointWindow` field, so the workspace moves
to 0.20.0.

## Consequences

The status row's decode rate is a throughput across the minute, so a short
burst round no longer scales it up by orders of magnitude, and the red colour
always names the rate that is printed. The telemetry Flow card loses the
`(worst …)` beside `dec`, matching the row.

Cost: one genuinely slow short round is averaged out of the minute's colour by
the longer rounds beside it, and a minute whose rounds were all short may show a
rate far above the endpoint's sustained speed.
