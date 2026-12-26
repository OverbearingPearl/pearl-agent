# 180. Why a fork stops at the row under the cursor

Date: 2026-12-26

## Status

Accepted. Amends
[165](0165-why-a-forked-line-carries-the-history-it-was-forked-from.md) on
where a fork stops, what it carries and what its base is.

## Context

165 gave a forked line the history of the line it came from, with one pointer:
the fork names the last row of the source line, and its base is the commit the
source branch names when `L` is pressed.

The human reads a line and often forks from the middle of it: the rows below
the row in hand are not the work they want continued. 165's pointer cannot say
that. It also takes the slice by placement from a live line, so a row added
above the fork point after the fork is read too, and the base is the branch
head rather than the commit the forked slice ends on -- from a fork at row 2,
the new worktree carries the commits of rows 3 and 4.

## Options considered

- **Keep naming the line's last row.** One pointer, one rule, and the picker's
  `L` has no row under its cursor anyway; but every fork from the middle
  carries work the human chose not to continue.
- **Copy the source rows onto the new line.** Rejected in 165 and still
  rejected: the rows would run and cost twice and stand on two lines.
- **Snapshot the finished rows up to the fork point, and stand the fork on
  that slice's last commit.** A pointer per row, still no copy; a row added
  above the fork afterwards is not something the fork ever read; the new
  worktree stands where the forked history ends.

## Decision

`L` in the queue forks at the row under the cursor: `Line::forked_rows` is the
list of finished rows of the source line up to and including that row, in
placement order, taken when the key is pressed. A row still in flight has not
happened yet, so it is not carried and neither is anything below it.

The cursor reads as the place it rests (`ForkAt`): on a row it forks up to that
row; on the line's header it forks from the line's own start -- the fork
carries no history, its base is the source line's `base` (falling back to the
baseline branch), and the source branch's head is never consulted. With the
cursor on a row still in flight or on no row at all, the fork carries the
line's last finished row. `L` in the picker, which names a line and not a row,
keeps that fallback.

`Line::forked_from`, the single pointer of 165, stays as a read fallback for a
snapshot written before `forked_rows`; a line whose `forked_rows` is empty
reads the row `forked_from` names. `Queue::context_tasks` reads the named rows
as a slice, within the same two-hop budget.

A row records the commit it left behind in `Node::end_head` when it leaves one
(`gained > 0`, the same condition as its commit count). A fork's base is the
`end_head` of the last carried row that has one; when no carried row committed
the fork falls back to the source branch's head and then to the baseline
branch, as in 165.

## Consequences

A fork made on the second of four rows carries two rows and starts from the
commit the second row left, not from the branch head. A fork made on the
line's header carries nothing and starts from the line's own base, so moving
the cursor up shrinks the history carried: header, then rows one by one. A row
added above the fork point afterwards is no longer read by it, which 165's
`Cost` named; the `forked_rows` snapshot is what makes the fork's history fixed
at the moment `L` was pressed.

Cost: the fork point is the last finished row, not the row the cursor rests on
while it runs -- a human who wants that row in the fork waits for it to settle.
A row that changed files without committing leaves no `end_head`, so the fork
stands on the commit above it and does not carry that row's uncommitted tree,
still the edge 165 named. The picker's `L` still forks at the line's last
finished row, since a line picked in the list has no row cursor; forking from
a line's start there means standing on its header in the queue. A header fork
starts from the line's `base`, so a line whose branch has since received
commits is forked from where the line began, not from the tree it now holds.
