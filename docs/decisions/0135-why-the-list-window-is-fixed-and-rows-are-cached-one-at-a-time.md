# 135. Why the list window is fixed and rows are cached one at a time

Date: 2026-12-21

## Status

Accepted. Amends [37](0037-why-the-fold-point-is-three-eighths-of-the-window.md)'s
centered-scroll habit for the queue list. Amended by [149](0149-let-the-queue-cursor-rest-on-line-headers.md)
on where the cursor may rest and on the header-pull special case.

## Context

The list window started at `focus_row - height / 2`, so every step of the
cursor moved the whole visible list by a row: reading a long queue meant chasing
text that slid under the eye. Meanwhile the layout cache was keyed by the whole
list's digest and the running clock's tenth of a second, so a single running
row invalidated every row's layout ten times a second, and the flat text a task
reads back was rebuilt every frame even when the frame drew the same rows.

## Options considered

- **Keep centering the cursor and cache the whole list per frame.** Simple, but
  the list still moves under the reader and one running row still re-lays out
  every row ten times a second.
- **Scroll by half a page.** Less motion, still motion the human did not ask
  for.
- **A fixed window that moves only when the cursor walks past an edge, and a
  row cache keyed by the fields that row was drawn from.** Chosen.

## Decision

`App::list_top` is the first row the list draws. A frame clamps it to the list
and then moves it only if the cursor row is above it or at or below its bottom
edge; stepping inside the window leaves the window where it was. Paging moves
the cursor by a page and the window follows by exactly the distance needed to
keep the cursor visible.

The cursor only rests on rows, but a row's line is named by the group header
above the line's first row. When the window's top item would be a row cut off
from that header, the window pulls the header in instead, as long as the cursor
row still fits below it; the human never sees a focused row whose line is not
named on screen.

`Listed` keeps, per node, the key of the fields its row was laid out from and
an `Arc<DrawnRow>`. A frame whose revision, running clock and width did not move
returns the cached rows without taking the tree lock. A frame whose clock moved
because a row is running re-lays only the rows whose key changed -- the
running row's key carries its own tenth of a second -- and reuses every other
`Arc`. The flat list text is built lazily, once per change, instead of on every
frame.

## Consequences

Reading a long list is still: the text stays put while the cursor moves inside
the window, and a page key brings a whole screen. A live round costs one row's
layout per tick, not the whole list.

Cost: the window position is view state now, so a narrow test that expected a
centered cursor must drive the cursor past the edge to see a scroll.
