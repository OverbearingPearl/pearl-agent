# 206. Blink a flash three times and wake on each edge

Date: 2026-12-30

## Status

Accepted. Amends [176](0176-share-the-snapshot-s-documents-and-let-an-idle-screen-park.md)'s
rule for the flash wake. Amended by
[207](0207-give-each-blink-a-full-second-and-let-the-flash-grow.md).

## Context

`Flash` kept the changed item reversed for its whole one-second span, and
the loop waited that whole second before erasing it. One solid block of the
terminal's other colour reads as "this item is selected", not "this just
changed", and it gives the eye no rhythm to catch: a change that lands while
the person is looking elsewhere is gone before they look back, and one they
are watching looks identical to a selected row.

A blink needs the loop to draw between blinks, so the old single one-second
wake cannot carry it. `Flash` is the toolkit's, shared with other screens
through `pearl-tui`, so the timing lives there and the product asks it when
to wake.

## Options considered

- **Keep the solid span and add a glyph.** A glyph cannot say "just now";
  it stays on screen and becomes furniture. Rejected.
- **Spin a 33 ms busy tick for the whole flash.** Redraws 30 times a second
  for a second to show three blinks; the screen would not park while a flash
  is live even though only six moments matter. Rejected.
- **Cut the span into three equal cycles and wake at each edge.** Chosen.
- **Shorten the span to a third and flash once.** Loses the three beats the
  human asked for, and the one-second lifetime has been the promise in
  `docs/keys.md`. Rejected.

## Decision

`pearl_tui::Flash` divides its span into `BLINKS` (three) equal cycles, each
lit for its first half and dark for its second. `active()` keeps its meaning
(the key is lit at this instant); `running()` names the key for the whole
span so a screen can keep its loop alive between lit beats; `next_wake()`
gives the time to the next lit/dark edge or the end of the span.
`with_blinks` sets the count and `BLINKS` is the default.

Pearl's `surface_moving` asks `flash.running()` instead of `active()`, and
`surface_tick` asks `flash.next_wake()` (capped at one second) so the loop
wakes on each edge. Between blinks the item is dark in the drawn frame but
the loop still owns the wake that draws the next beat.

## Consequences

A changed header item or new-line badge blinks three times over the same
one-second span and is gone after it. The loop wakes six times during a
flash, still idle-tick-free otherwise, and still parks as soon as the span
ends. No other screen needed changing: `active()`/`is_active()` keep their
contract, and only a screen that wants the blink's intermediate frames has
to consult `running()` and `next_wake()`.

Cost: a live flash now costs three draws instead of one, and the flash tick
can be as short as a sixth of the span.
