# 161. Draw the line header and overview for a single line too

Date: 2026-12-24

## Status

Accepted. Amends [138](0138-why-rows-are-flat-and-a-line-is-a-fixed-worktree.md)
on the line mark and [149](0149-let-the-queue-cursor-rest-on-line-headers.md)
on the header of a single-line queue.

## Context

ADR 138 showed a line mark only when more than one line existed, and ADR 149
drew the group header and the line overview only for a multi-line queue. A
queue that holds just the default line therefore rendered its rows flat: no
header, no overview, no line mark in the list. The reading was there — in the
rule and the report — but the shape of the list changed the moment a second
line was forked, and a person reading a single-line queue could not learn the
idiom that the multi-line queue uses.

## Options considered

- Keep the special case: the single default line saves two or three rows of
  vertical space, at the price of two layouts and a reader who must learn
  both.
- Always draw the header and the overview: one layout whether or not a second
  line exists, and the cost is a fixed few rows on top of the list.

## Decision

Whenever the queue carries a line, it draws one overview strip above the list
and one group header per shown line, whatever the number of lines. A queue
with no line yet draws neither and never invents a line. The cursor may rest
on the header of the only line exactly as it may on any other, so core
position, stepping and cursor carry count every shown line's header as one
item whether the queue holds one line or many. `pane_rows` no longer branches
on `line_count() > 1`; the strip and the headers are counted whenever a line
exists.

## Consequences

- One layout for one line and for many; the keys and the reading do not
  change shape when a line is forked.
- The line mark (`⑂ name`) and the overview appear in a single-line queue too.
- `gg`/Home lands on the only line's header, and Up from its first row rests
  there before stepping across it.

Cost: a single-line queue spends a few rows on a header and an overview that
mostly repeat the rule above the list.
