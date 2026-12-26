# 165. Why a forked line carries the history it was forked from

Date: 2026-12-25

## Status

Accepted. Amended by
[180](0180-why-a-fork-stops-at-the-row-under-the-cursor.md) on the fork point
(the row under the cursor, as a `forked_rows` snapshot) and the base (the
`end_head` of the carried slice; the line's own base when forked from its
header, which carries nothing). Amends
[60](0060-why-a-request-stops-at-the-row-in-hand.md) on what a row may read,
and [138](0138-why-rows-are-flat-and-a-line-is-a-fixed-worktree.md) on what a
line is.

## Context

ADR 60 stopped a request at the row in hand and its own line: what is above is
history, what is below is a plan, and another line's talk is never replayed. The
rule is right about a row below the cursor and about a line that was never put
in front of the human. It is wrong about a line the human forked from a line he
was reading.

`L` opens a new line from the line under the cursor and names it as a sibling.
The new line starts empty and reads nothing: its first row asks its question
with no idea what the line it was forked from was working on. The human's only
way to say it is to write it out again, or to open a carrier by hand with `c`
-- a key for carrying one answer, not for continuing a line.

## Options considered

- **Copy the source rows into the new line.** The rows would run a second time,
  be paid for a second time, and stand in two places, against ADR 138's flat
  row in one line; rejected.
- **Leave the fork contextless and keep `c` as the manual bridge.** Every fork
  then begins by restating the work in words, and the restatement is the one
  thing ADR 60 exists to keep short; rejected.
- **Point the line at the row it was forked from.** A pointer, the same shape
  `carried_from` already uses: no row moves, nothing runs twice, and the walk
  stops exactly where the fork was made.

## Decision

`Line::forked_from` names the row whose slice the line was forked from, and
`Line::forked_from(row)` sets it. Forking a line in the picker points the new
line at the last row of the line under the cursor, when that line has any rows.

`Queue::context_tasks` walks `forked_from` beside `carried_from`: a row on a
forked line reads its own line up to itself and the source line up to the fork
row, within the same two-hop budget. A row written on the source line after the
fork is not named; the source line never sees the fork's rows.

## Consequences

The tree follows the same point. A fork's `base` is the commit the source
line's branch names at the moment the key is pressed (`branch_head_sha`), not
the baseline branch it used to name: the rows a fork reads describe the commits
its own worktree stands on, instead of describing work it cannot see. A source
line whose branch does not exist yet -- one that has never run -- falls back to
the baseline branch, the one commit the repository is known to have. The sha is
stored, not the branch name, so the fork stays where it was made however far the
source line moves afterwards.

A fork's first row carries the history it was forked from without a word of
restatement, and the source line pays nothing for it. The pointer is one id in
the snapshot, so it survives a restart like every other row field.

Cost: a fork made before the source line settled reads the source's rows as
they stood at that moment, and a row later added above the fork point is read
too -- the slice is by placement, not by time. Uncommitted edits in the source
worktree are not carried: the last commit is the honest edge of what was forked,
and the two lines' commits diverge from there.
