# 149. Let the queue cursor rest on line headers

Date: 2026-12-24

## Status

Accepted. Amends [135](0135-why-the-list-window-is-fixed-and-rows-are-cached-one-at-a-time.md)
on where the cursor may rest and on the header-pull special case. Amended by
[152](0152-let-a-land-on-the-line-the-cursor-named.md): `a` always lands on the
line the cursor named, and a running line no longer forks by itself. Amended by
[161](0161-draw-the-line-header-and-overview-for-a-single-line-too.md): the
header and the overview are drawn for a single-line queue as well.

## Context

With more than one line the queue drew a group header above each line's rows,
but the cursor only rested on rows. That left the header as a label the cursor
could not reach, so the window had to pull an off-screen header back into view
whenever the cursor row was cut off from it. It also forced a separate "current
line" state: `active_line`, `explicit_line` and `auto_placed` tracked a target
that could disagree with the row under the cursor, the header reserved a `*`
column to show the target, rows hung two cells in under that column, and the
line picker marked a target the human could not see in the list.

## Options considered

- **Keep the global target and drop only the star.** Still two sources of
  truth: the cursor and the target can disagree, and every key that moves the
  cursor has to remember which one wins.
- **Keep the header-pull special case.** Still treats a line header as a label
  rather than a place the human can point at.
- **Make each line header a normal selectable item and derive the target from
  the cursor.** Chosen.

## Decision

Every shown line's header is an item in the flat list order, before that
line's rows, whether the queue holds one line or many. The cursor walks headers
and rows alike and rests either on a row (`focus`) or on a line header
(`focus_line`), never both.

The header's cursor gutter is `❯ ` or `  `, aligned with the task rows' cursor
gutter; rows no longer hang two cells in under the header. There is no `*`
column, so the whole list moves left and the header's `▾` lines up with the row
badge. The line overview marks the cursor line with `›` and nothing else.

The line under the cursor is the only target: a row names its own line and a
header names its line. `l` + `Enter` and `L` put the cursor on a line's header;
`a` and `i` add to the line under the cursor. A running line forks a numbered
sibling only when the cursor is on one of its rows; resting on its header is an
explicit choice that keeps the line's own queue.

Because the header is a real item, the window no longer pulls it in: stepping
up to a header leaves it on screen as an ordinary focused item. When `c`
withdraws the focused settled row, the cursor stays on the same line if that
line still has rows, preferring the next row and then the previous one, and
moves onto the line's header only when the line has emptied. There is no
global current-line state left to keep in step.

## Consequences

Fewer states and fewer layout columns: the cursor position says everything,
and a line header can be selected directly. Moving the cursor up from a line's
first row lands on its header before the previous line, so stepping through the
queue visits every header.

Cost: a queue has one more cursor stop per line, and the header-pull
special case is gone.
