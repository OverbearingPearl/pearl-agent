# 224. Alert the cache share on the minute's average, not its worst sample

Date: 2026-12-30

## Status

Accepted. Amends
[153](0153-show-the-latest-round-s-cache-share-on-the-status-row.md),
[206](0206-read-the-status-row-from-the-last-minute-s-worst-and-default-to-cautious-flow.md)
and
[214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md).

## Context

The status row shows the last minute's cache average and turns the percentage
`alert` when the worst sample of the same minute is below 90%. A human watching
a healthy launch saw `cache 97%` and `cache 98%` in red: one cold round inside
the minute holds the row for the minute after it.

ADR 216 made a cold round the normal shape of work rather than an incident:
every line has its own transcript and its own first request, a fold rewrites the
prefix, and switching line, house or model invalidates it. A rule that fires on
any one of those fires most minutes of an active launch, so the colour stops
carrying information the human can act on.

## Options considered

- **Lower the band from 90%.** Rejected: the display is an average and the
  band would still be read off a minimum, so a launch at 88% average would go
  quiet while a single cold round at 87% would still redden a 99% row.
- **Keep the worst sample and exempt known cold rounds.** Rejected: every
  exemption is a new signal threaded through `spent_with_cache`, and the
  unexempted cold round (an evicted cache, a model switch) is exactly the one
  that should show.
- **Alert on the average below 90%, no worst sample.** Chosen: the colour and
  the number it paints then say the same thing, and one cold round is already
  visible in the average when it costs something real (a fold on a 200k
  conversation moves the minute's average by whole points).
- **Show the worst sample beside the average in the telemetry card only.**
  Rejected for now: the card already names absolute up and fresh per round,
  which is the better reading of the same event.

## Decision

`pearl-gauge` keeps the cache average and drops the cache minimum: the
`CacheWindow` value carries `average` alone. `LOW_CACHE_SHARE` stays at 90 and
`App::item_is_loud` reads `window.average < LOW_CACHE_SHARE`. The TTFT and
decode alerts keep their worst sample, because a slow round is an incident
rather than the shape of the work.

## Consequences

A red percentage always names an average below nine tenths, so the number and
the colour agree. A single cold round no longer reddens a healthy minute; a
launch whose average genuinely fell below 90% stays red until it recovers.

Cost: one evicted prefix inside a busy minute is averaged out of the row's
colour, and the human sees it only in the next fold's fresh tokens and the
money.
