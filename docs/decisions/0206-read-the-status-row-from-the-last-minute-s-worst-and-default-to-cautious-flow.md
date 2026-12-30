# 206. Read the status row from the last minute's worst and default to cautious flow

Date: 2026-12-28

## Status

Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md)'s
default flow. Amended by [209](0209-why-both-flows-share-one-round-budget.md):
the two flows share one round budget. Amended by
[224](0224-alert-the-cache-share-on-the-minute-s-average-not-its-worst-sample.md):
the cache share alerts on the minute's average rather than its worst sample.
Amended by [225](0225-alert-the-decode-rate-on-a-time-weighted-minute-rate-not-its-worst-sample.md):
the decode rate is a time-weighted minute rate and alerts on that rate.

## Context

A run of PEARL over one hour billed about as much as a whole day of a single
hand-driven session. The log showed two separate causes.

The first was the readings the status row showed. The window fill and the
cache share followed the latest reply alone, so a fold or a shorter round
wiped the climb out of sight before an eye could read it, and a cold round
vanished with the next warm answer. Nothing on the row said the endpoint
itself had gone slow -- a fivefold rise in the wait for the first token and a
third off the decode rate were visible only by reading bills back. An average
would have hidden the same slowdown for the next hour.

The second was the default flow. Aggressive opens the next row from the first
`next` move, routes and forks lines on its own, and gives each row 32 rounds.
Left unattended it turned one instruction into a chain of rows and lines,
with a third of the rounds spent orienting and many rows never editing
anything at all.

## Options considered

- **Show the instantaneous value, or a running average, of each reading.**
  Instantaneous flickers with every round and with whichever line answered
  first; an average hides a fivefold slowdown until an hour is gone.
- **Refresh the peak once a minute on a tick.** The reading would lag the
  sample that moved it by up to a minute, and an idle minute would blank it.
- **Slide the window with every sample and hold the worst for a minute.**
  Chosen: the peak of the last minute, recalculated as the minute slides,
  kept after it when no new sample arrives.
- **Keep aggressive as the default and only document the cost.** The
  behaviour that spent the money stays the behaviour a new launch gets.

## Decision

`pearl-gauge` keeps a peak per reading: the fullest window fill and the
longest first-token wait take the maximum, the worst cache share and the
slowest decode rate take the minimum, and each is the worst sample of the
sliding last minute. A minute without a sample keeps the last reading instead
of blanking it; a fresh sample starts the next minute. The status row shows
the fill peak, the cache peak and two new readings read off every streamed
bill: `ttft` (wait for the first token) and `dec` (decode rate). `ttft` carries
`!` and `alert` at or above 3s, `dec` at or below 200 tokens/s; the cache
share's existing 90% band is unchanged. The telemetry Flow card shows the same
last-minute readings with the same thresholds, and the context card's fill bar
reads the peak the row reads.

`Flow::default()` is `Cautious`: half the round budgets (8 soft, 16 hard), no
automatic line routing or forking, and every `next` move stays an offer.
Aggressive remains one `A` key, or `:mode aggressive`, away.

## Consequences

A slow endpoint, a cold cache or a filling window stays on the row for the
minute after the sample that showed it, and a quiet minute keeps the last word.
The row gains two readings once the first reply reports its timing, and the
telemetry Flow card one line. A fresh launch spends half the rounds per row it
used to and opens no row the human did not ask for until aggressive is chosen.

Cost: a reading now names the worst the last minute held rather than the
latest reply, so a single slow round holds the row for up to a minute; an
aggressive launch must now be asked for with `A`.
