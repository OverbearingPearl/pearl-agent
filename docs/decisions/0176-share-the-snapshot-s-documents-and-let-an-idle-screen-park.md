# 176. Share the snapshot's documents and let an idle screen park

Date: 2026-12-25

## Status

Accepted.

Extends
[118](0118-the-terminal-lease-is-shared-and-the-loop-waits-on-events.md) and
[175](0175-price-each-bill-once-and-hold-the-spend-line-for-a-second.md).
Amended by [222](0222-blink-a-flash-three-times-and-wake-on-each-edge.md)'s
rule for the flash wake.

## Context

Post-v0.16.0 logs showed the surface doing two kinds of work nobody asked for.

First, the live feed behind the runner's `surface` tool copied the whole
report and list on every drawn frame. `SurfaceFeed::publish` flattened the
40 KB report and `cached_list_text` into fresh `String`s and stored them in
the `Snapshot`; while a row ran, that happened 30 times a second even when
not a word had changed. On the same 40 KB answer the publish cost about
28 us and tens of kilobytes of allocation per frame.

Second, `HostAdapter::moving` returned `true` unconditionally (a
`v0.16.0` regression from the earlier `stopping || queue.moving()`), so an
idle surface woke every 33 ms to redraw the same screen, re-read the corpus,
re-check the clock and re-publish the feed. `v0.16.0` spent about 1.5 ms on
one such screen against 8,869 billed rounds, which is 30 full repricings a
second with nothing moving. The `Host` contract from ADR 118 asks the loop
to park in the terminal reader when nothing can change on its own.

## Options considered

- **Keep publishing a cheap snapshot and only throttle the idle redraw.**
  Halves the problem: the publish cost stays on every busy frame, and an idle
  redraw still copies a report nobody moved. Rejected.
- **Make the feed hand out a reference into the `App`.** The runner runs on
  another thread and reads the feed while the surface mutates the `App`;
  borrowing across threads would need a lock on the whole surface on the hot
  path. Rejected.
- **Share the rendered documents by `Arc` and park the loop when idle.**
  The frame is still rebuilt once per drawn frame; the report and list behind
  it are the same documents while nothing moved, so the feed carries handles
  and only materializes text on a read. Chosen.

## Decision

1. `SurfaceFeed` keeps a private `Held` whose frame, report and list are
   `Arc<String>`; `publish` rebuilds only the frame text and shares the
   report and list handles with the `App`'s view caches. `Snapshot` keeps its
   public `String` fields: `snapshot()` and `read()` materialize from the
   handles, and `read()` releases the feed lock before formatting so a long
   report cannot stand between a key and a frame.
2. The report flattening cache (`Flattened`) keys on the laid-out rows
   `Arc` and the width, keeping the rows alive so a freed allocation cannot
   be mistaken for the same answer. One `parts_text` formatter serves both
   `snapshot_text` and the live feed. `empty_text` is a shared `OnceLock`.
3. `frame_text` walks the terminal buffer row by row, appends into one
   preallocated string, skips the placeholder cell of a wide glyph by
   tracking ownership, and trims trailing blanks without touching the next
   row. `plain_lines` builds the whole report in one allocation.
4. `HostAdapter::moving` is `stopping || queue.moving() || flash ||
   balance_waiting || balance_listening`. A running row keeps the 33 ms
   busy tick; a flash or an unsettled bill keeps one 1 s wake; an idle
   screen asks for no tick and parks in the terminal reader (ADR 118).
5. A balance ask records the slot's current contents and a 3 s deadline.
   The loop ticks once a second until the reading changes or the deadline
   passes, so an answer that lands while idle is painted without a key; a
   stalled fetch parks again instead of spinning.
6. The place thread no longer creates a throwaway `pearl_terminal::Runtime`
   for a waker nobody reads. `pearl-tui` owns the loop's runtime and does not
   hand its waker out; the place read stays off the loop and its result is
   taken on the next frame or key.

## Consequences

On the macOS arm64 bench (140x32, 40 rows with 60 bills, a 40 KB report on
the focused row, 459 cards, 8,869 gauge bills; medians of three runs), the
`v0.16.0` screen cost about 1.55 ms per frame and `surface_spend_exact` about
1.48 ms. After the pricing pass and this one, the screen is about 52 us, the
uncached spend query about 199 us and feed publication about 11.7 us
(against 27.8 us at `v0.16.0` and 29.6 us before this commit). An idle
surface draws no frames at all; a busy one draws at the same 33 ms cadence.

The snapshot stories pin the long report beyond the window, each part and
the unknown-part error, the no-frame-yet error, the feed equalling a fresh
snapshot and wide-glyph rows. The memory story pins that ten idle publishes
of a 30 KB answer copy neither the report nor the list. The UI unit stories
pin idle parking, the busy tick, the flash tick, the settle window and the
balance listen window.

Cost: an `Arc` per document in the feed (three pointer copies an idle frame
instead of a 40 KB copy), one extra cache (`Flattened`) keyed by the rows it
flattened, and a once-a-second wake for up to three seconds after a balance
ask. The balance slot is compared under its mutex once per idle second while
an ask is outstanding.
