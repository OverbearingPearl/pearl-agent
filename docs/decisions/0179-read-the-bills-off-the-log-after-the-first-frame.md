# 179. Read the bills off the log after the first frame

Date: 2026-12-26

## Status

Accepted. Amends [174](0174-read-the-launch-tree-once-before-the-first-frame.md):
the launch-tree read of 174 still runs before the first frame, but the bill
read it left in `surface` no longer does.

## Context

Since 175 `surface` walks every bill record the last run wrote
(`contents_of(Role::Bill)`) and hands them to `gauge.seed_bills` before the
first frame. That walk grows with the log: on the reopen benchmark (8.6 MB log
plus state log) it is a measurable part of the 155.5 ms `first_ms`, and it sits
in front of a human who has pressed a key and is waiting for a screen.

## Options considered

- **Keep seeding before the first frame.** The spend row is whole on frame one,
  but the launch waits on a read whose size is the log's, not the launch's.
- **Seed nothing and fill the meter only from this launch's bills.** Cheapest,
  but the five-minute/hour/day windows and the session readings would forget the
  log the human is reopening, which is what 175 priced each bill for.
- **Seed beside the surface and paint on the first frame after the read lands.**
  The first frame does not wait; the meter says out loud that a seeding read is
  still outstanding so the loop cannot park on an empty spend row.

## Decision

`Gauge` carries a `seed_pending` flag: `begin_seed` raises it, `seed_bills`
clears it. `surface` starts the `contents_of(Role::Bill)` walk on a
`pearl-bills` thread and returns to draw; if the thread cannot be started the
seeded set is empty and the flag clears at once. `surface_moving` and
`surface_tick` in `pearl-ui` both read `seed_pending`, so the loop keeps a wake
alive at the busy rate until the landed bills clear the flag.

## Consequences

The first frame no longer waits for the bill walk, and the spend row paints on
the first frame after the read lands instead of staying empty. The wait is
visible in the code rather than implied: tests assert that the flag holds the
loop awake and that a landed seed lets the screen park again.

Cost: while the seed is pending the loop wakes at `BUSY_TICK` (33 ms) for the
length of the read (5–20 ms on a 9.8 MB log); a slower tick during that window
is a later refinement.
