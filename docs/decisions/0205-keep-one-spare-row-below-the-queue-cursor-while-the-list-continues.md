# 205. Keep one spare row below the queue cursor while the list continues

Date: 2026-12-28

## Status

Accepted. Amends [135](0135-why-the-list-window-is-fixed-and-rows-are-cached-one-at-a-time.md)'s
rule for where the window moves.

## Context

The queue window moved only when the cursor walked past an edge, so the cursor
could sit on the window's last visible row with more rows waiting below. When
PEARL itself placed a new row under the cursor -- a fork, a continuation, a
carried row -- that row landed just off the glass and the human never saw it
appear. Interaction felt deaf at exactly the moment new work arrived.

## Options considered

- **Scroll to the newest row on every placement.** The list would move under
  the reader whenever the runner added work, which is the motion ADR 135
  removed.
- **Always center the cursor.** Still motion the human did not ask for, and
  the window would slide on every upward step too.
- **Keep one spare row below the cursor whenever another item waits below
  it.** Chosen: the window moves once, early, and then stays still while the
  cursor walks the middle of the window.

## Decision

In the queue's window calculation, an item the cursor can rest on never takes
the window's last row while at least one more item follows it: the window
starts one item earlier (`start = focus_item + 2 - rows`, clamped to the list).
When the cursor is on the list's own last item there is nothing to show below
it, so it may reach the bottom edge. A one-row window is unchanged.

## Consequences

A row PEARL places below the cursor is visible the frame it lands in. The
window is one row shorter of look-ahead above the cursor, and stepping down
from the middle of the window scrolls once sooner than before.

Cost: steppers through a tall queue see the list move one row earlier than
the old edge rule did.
