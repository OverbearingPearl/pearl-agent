# 223. Give each blink a full second and let the flash grow

Date: 2026-12-30

## Status

Accepted. Amends [222](0222-blink-a-flash-three-times-and-wake-on-each-edge.md).

## Context

ADR 206 cut the one-second flash into three equal cycles, so a flash did
blink three times but inside the same second: each beat was lit for a sixth
of a second and dark for a sixth. The human asked what they meant by three
blinks and said the one-second flash was fine as a beat -- each blink should
stay lit for that second, and the flash as a whole may take longer.

A sixth of a second is below the flicker fusion threshold for a slow
terminal repaint and reads as stutter, not as three distinct blinks. The
rhythm the eye can actually count needs each beat to last about as long as
the old solid flash did.

## Options considered

- **Keep three equal cycles inside one second.** What 222 shipped; rejected
  because the beats are too short to see and the gap is a stutter.
- **Three seconds in three equal cycles (half lit, half dark).** Shortens
  each lit beat to half a second and still has no room for the dark beat to
  register; rejected.
- **Three lit beats of `LIT` (one second) with `GAP` (half a second) dark
  between.** Chosen: each beat is as long as the flash ever was, the dark
  beat is long enough to read, and the whole flash is four seconds.

## Decision

`pearl_tui::Flash` is no longer a span cut into equal cycles. It holds a lit
beat `LIT` (one second), a gap `GAP` (500 ms) and a count `BLINKS` (three);
`span()` is `blinks * lit + (blinks - 1) * gap`, four seconds by default.
`active()` is true only during a lit beat, `running()` names the key for the
whole life, and `next_wake()` gives the time to the next lit/dark edge or
the end, which is now five wakes over a flash. `with_beats(lit, gap, blinks)`
is the explicit constructor. `with_span` keeps its old meaning -- one lit
block of that length, no dark beat -- for callers that only want a shorter
flash. `with_blinks` is gone: it named a count over a span, which is not how
the timing works any more.

Pearl's `surface_moving`, `surface_tick` and the header/badge draw code are
unchanged: they ask `running()`, `next_wake()` and `active()`, which keep
their meanings. The blink story drives a 120 ms beat with a 60 ms gap so the
test stays short; the default stays one second lit, half a second dark.

## Consequences

A changed header item or new-line badge blinks three times over four
seconds: one second lit, half a second dark, three times, then gone. The loop
wakes five times during a flash and still parks the moment it ends. The
screen is lit for three of those four seconds, so an item cannot be read as
selected for longer than before, but the animation is unmistakably a blink.

Cost: a flash now occupies the loop for four seconds instead of one, and the
item is dark for half a second twice while it is live; the idle screen still
pays no tick outside a flash.
