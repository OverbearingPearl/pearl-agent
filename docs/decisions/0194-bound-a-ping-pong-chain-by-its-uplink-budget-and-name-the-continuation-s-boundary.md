# 194. Bound a ping-pong chain by its uplink budget and name the continuation's boundary

Date: 2026-12-28

## Status

Accepted. Amended by
[201](0201-only-a-workline-is-never-a-dispatch-target.md): `DISPATCH_CHAIN_UP`
is removed. The continuation still reads only each member's own row and names
its boundary. Amended by
[202](0202-let-a-settled-dispatch-wake-its-continuation-and-refuse-a-repeated-failed-action.md):
the boundary remains, and the chain still stops on a repeated failed action
rather than on a count.

## Context

A six-line fan-out on the default baseline, five rounds deep, cost 37% of the
window's uplink tokens on eight continuation rows. Three things in the
continuation made that bill, and none of them was the review itself.

- **The view carried every member line's history.** `context_tasks` gave a
  dispatch continuation the whole line of each batch member up to the member,
  so a fifth-round continuation read 32 rows (62,000 characters) before its
  first request: 51,900 uplink tokens on round one, against 4,200 for a
  member row. The same history on its own line is the continuation's
  conversation; a member line's earlier rows are not.
- **The budget counted rounds only.** `DISPATCH_ROUNDS` caps a chain at eight
  continuations, but a round costs more the deeper the chain runs (the view
  grows with every row the chain leaves), so eight rounds of a wide chain are
  a different order of spend from eight rounds of a narrow one. No figure
  stopped a chain that stayed under the round cap.
- **The continuation was not told its line's boundary.** It stands on the
  origin line (ADR 192), which is a superproject line: the sandbox refuses a
  write inside a submodule. When the base title said "in submodule
  pearl-terminal change measure_width()", the model tried anyway, was refused
  (`pearl-terminal is a submodule; a superproject line cannot write into it`),
  and spent rounds on the refusal; the 90-character cut of the base title also
  dropped the version and rev that the round needed.

## Options considered

- **Leave the continuation as is.** Rejected: the measured bill is the
  continuation, not the review.
- **Cap the fan-out width instead of the chain spend.** Fewer members per
  batch is cheaper per round, but does nothing for the history the view
  carries and cannot stop a deep narrow chain. Rejected.
- **Drop `DISPATCH_ROUNDS` now that a token budget exists.** Rejected: the
  round cap is the backstop for a chain that is cheap but never stops asking;
  the two bound different things and both stay.
- **Change the fold point to make room for the view.** Rejected: the fold
  point is the only weight in the loop (ADR 147, 148) and the view was the
  thing that was wrong.
- **Trim the view, add an uplink budget read off the rows already billed, and
  write the boundary into the continuation title.** Chosen.

## Decision

- `Tree::context_tasks` gives a dispatch continuation each batch member's own
  row -- request, handover and answer -- and not the history of the line the
  member stood on: a member comes in at `hops` 0 and only its id is added.
  The continuation's own line still comes in whole, as before.
- `DISPATCH_CHAIN_UP = 2_000_000` bounds one ping-pong chain. The spend is
  read off the rows: the `opened_after` walk from the batch's anchor, plus the
  members that stand off that walk (a fan-out child is placed fresh, with no
  `opened_after`). A chain at or over the budget stops like the round cap
  does: the anchor row is told `ping-pong stopped: the chain has billed N up
  tokens (budget M); the batch's continuation did not open`, the members are
  tombstoned, and no continuation opens.
- `continuation_title` names the boundary: the continuation reads the
  submodule rows, commits the pointers on its own line, does not write inside
  a submodule, and asks for another round by naming the submodules in a
  `next` block. The base title keeps 140 characters instead of 90.

## Consequences

A continuation's first request drops the rows that sat on member lines before
the member: on the fifth-round batch above that is 20 of 32 rows. A member's
handover still carries what it inherited, and the submodule tree is on disk
when the continuation needs the rest, so nothing is lost that the review
needs. A chain that keeps asking stops on whichever bound it reaches first, so
the worst unattended ping-pong is bounded by tokens as well as rounds.

Cost: a continuation no longer sees a member line's own earlier rows in its
context; a review that needs them reads or re-runs them. The token budget is
an absolute count (2,000,000 uplink tokens), not a price, so a cheaper model
is not given a longer chain.

