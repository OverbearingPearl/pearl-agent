# 175. Price each bill once and hold the spend line for a second

Date: 2026-12-25

## Status

Accepted. Extends [98](0098-why-money-on-the-status-line-names-an-interval.md) and
[99](0099-why-a-rate-card-is-a-snapshot-with-conditions.md) without changing which bills
are priced or how they appear.

## Context

The surface drew the same screen many times a second while a row ran, and every
draw re-derived money from the same ledger. Three costs stacked up on the hot
path after `v0.16.0`:

- The status row called `App::meter_items`, which cloned every charge from the
  gauge (`Gauge::window_charges`), then walked the three windows and looked up
  each bill's card by scanning all 459 cards linearly. On the live
  post-`v0.16.0` log (8,869 bills, 459 cards) one screen cost about 1.55 ms,
  and the spend line alone about 1.48 ms.
- The report cache key formatted money before it could decide the report had
  not changed, and every bill was priced on every cache hit. Sixty bills cost
  24-27 us per check even when the answer was unchanged.
- The list row cache key had the same shape: it walked every bill and formatted
  money before it could say the row was reusable.

None of that was model work or user input. It was the surface paying for the
same bills on every frame of a task already running.

## Options considered

- **Memoize the finished screen.** A full-screen cache would hide the cost but
  stale a card refresh, a model switch, or a new bill unless every input were
  hashed anyway; rejected as a second invalidation mechanism.
- **Do not show the spend meter until idle.** Removes the work but hides the
  live meter from the person watching a long row; rejected.
- **Price each bill once in the frame and remember the exact spend line for a
  second.** Keeps the meter live to the second, which is the granularity it
  prints, and leaves the exact query for tests and explicit calls; chosen.

## Decision

1. `Gauge::for_each_windowed(now, |charge, mask|)` walks the ledger once and
   yields each charge with a bitmask of the `5m`, `1h` and `1d` windows it lands
   in, using the same half-open `[now - span, now]` rule as `window_charges`
   (ADR 98). The meter prices a charge once and adds it to every window in its
   mask instead of cloning the ledger and scanning it three times.
2. `App` keeps a `CardIndex` from house to model to the first card that matches,
   indexing both the full `house/model` key and the trailing model name. It is
   built lazily per card epoch. A pinned rate still wins, and first occurrence
   keeps the order the old linear scan had (ADR 99).
3. Pricing returns a borrow-friendly `Price` (nano dollars, optional actual
   currency and unit) under one `PriceContext` resolved per frame. Bills are
   priced once and accumulated into a `WindowSpend`; nothing is cloned. The
   report and list caches never format money on a hit.
4. The report digest and row key fold the card epoch, the frame's resolved
   house and model, and each bill's own instant, house and model. A card
   refresh, a model switch, or a bill whose house or hour changes the price
   therefore misses the cache and reprices; an unchanged screen does not price
   at all.
5. `meter_items()` memoizes the exact spend line for the current whole second,
   keyed by bill count, card epoch, house, model and second. A new bill, a card
   refresh, `with_gauge`, or a new second recomputes it; `spend_items_at(now)`
   remains exact and uncached.

## Consequences

On the macOS arm64 release probe (140x32, 459 cards, 8,869 bills), a screen
dropped from about 1.55 ms to 58 us and `spend_items_at` from 1.48 ms to
199 us. Checking a 60-bill report on an unchanged screen dropped from about
24-27 us to 3.8 us. The status line still updates every second, which is the
precision it prints, and an explicit query still sees the exact state.

The stories in `pearl-ui/tests/gwt-tests.rs` pin card refresh, first-match card
order, a pinned rate, window boundaries, a partial window, and cache
invalidation. The memory stories pin that a repeated report and a large-ledger
status line neither clone nor reprice every bill. The index and epoch are
surface-side only; the gauge, log and pricing adapter keep their contracts.

Cost: two small surface-side maps (card index and one second of spend items)
keyed by the epoch they were built from; a card refresh rebuilds the index once.
