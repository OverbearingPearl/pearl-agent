# 153. Show the latest round's cache share on the status row

Date: 2026-12-24

## Status

Accepted. Amended by [224](0224-alert-the-cache-share-on-the-minute-s-average-not-its-worst-sample.md):
the share read is the last minute's average and it alerts on that average.

## Context

The money at the end of the status row carries `↑601.2k+540.0k`: the prompt
split into fresh and cached tokens for everything the launch has sent so far.
The window fill beside the knobs is the latest billed request's prompt tokens,
across every line the launch runs.

Those two readings answer different questions. A long launch can keep a high
cumulative cache share for hours after the prefix stopped being cached, while
the window fill shows the new, larger prompt. The human watching the price
cannot tell from the row that the current round is now mostly billed fresh.
An earlier `cache 90%` item was removed because, as a launch total, it repeated
the money's split as a third number; the latest round's share is not that
number.

## Options considered

- **The launch's cumulative cache rate.** The same fact as the money's `+`
  half, already rejected as a duplicate, and it lags a fall by the whole
  launch.
- **A per-row cache rate.** The fill is launch-wide, so a row-local share would
  sit beside a fill from another line and disagree with it.
- **The latest billed round, launch-wide, alert below nine tenths.** The same
  last-writer-wins reading as the window fill. Chosen.
- **Put it beside the window fill.** Kept the two context readings together but
  crowded the knob group and made fitting drop the keys before the rate. Placed
  with the spend readings instead.

## Decision

`Gauge` remembers how many of the latest request's prompt tokens the provider
served from cache, alongside the prompt count it already keeps, and exposes
`last_cache_rate()`. It is updated by the same billed answer as the fill and
is not reset by a child's spend or a fold.

The status row shows `cache 93%` with the spend readings, before the balance
and the money. Below nine tenths it is `cache !87%`, and the percentage alone
takes `alert`; the label stays strong. Nothing is shown before a request
reports its cache share, because an unknown rate is not a zero rate.

## Consequences

A prefix that stops being cached is visible on the next answer instead of
being averaged into an old total. The first round of a launch is billed cold,
so 0% alerts there by design.

Cost: one more status-row item to fit, and concurrent lines share the reading,
so it names whichever line answered last rather than the selected row.
