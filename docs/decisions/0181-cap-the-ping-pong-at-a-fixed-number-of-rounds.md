# 181. Cap the ping-pong at a fixed number of rounds

Date: 2026-12-26

## Status

Accepted. Amends
[167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md).
Amended by
[189](0189-let-the-coordinator-own-a-dispatch-member-s-next-move.md) and
[201](0201-only-a-workline-is-never-a-dispatch-target.md): the round cap is
removed and a chain stops only on structural repeats.

## Context

167 makes a ping-pong a chain the runner advances on its own: the default
baseline opens one continuation per dispatch batch, and a continuation whose
answer names submodules again fans out a fresh batch, which opens the next
continuation. Each guard 167 added is one-shot -- the batch's `dispatch:<group>`
key, the `dispatch_continued` tombstone on the members, `!is_continuation` and
`!is_split` -- so a single batch never opens twice, but nothing in the chain is
bounded with respect to *rounds*. The only stop was the model's own judgement:
a continuation that ends without a `next` block.

Every round is a fresh row, fresh worktrees and a fresh cache prefix, so the
chain costs real money per round and asks nobody before spending it.
`continuation_title` repeats "end with a next block naming any submodule needed
for another round" in every continuation's text, and the runner takes the first
`next` move of a `dispatch_continuation` unconditionally -- it neither waits at
the hard limit of 169 nor asks the human. An unattended chain that keeps asking
therefore runs until somebody notices.

Two further edges surfaced while checking: a batch is only withheld while a
member's line is busy, so a delayed continuation can still open after a human
has already advanced the default line by hand -- two chains for one round, both
of which may ask for another; and a `place_split_from` or `dispatch_to_line`
that fails was discarded with `let _`, so the batch could be missing a member
while the settled text claimed "split into N submodule lines".

## Options considered

- **Leave the chain unbounded and rely on the model's judgement.** That is what
  167 chose and what the stop condition still is in practice; as a backstop it
  is nothing at all, because the prompt invites another round every time.
  Rejected as the only guard.
- **Ask the human at every continuation** (the hard limit of 169 does this for
  a row's own rounds). Correct but it turns the automation 167 built back into a
  relay; rejected.
- **Cap on wall-clock time or money spent.** Needs a price table and a clock in
  the queue, neither of which the queue has; the depth of a chain is a pure
  function of the rows already in the tree. Rejected.
- **Count rounds along the chain, cap at a constant, and say so when it stops.**
  The count is a field on the row that the chain inherits, so it survives a
  restore, a re-run of the coordinator and a human who intervened; reaching the
  cap leaves the members tombstoned and writes one notice on the anchor row
  instead of opening a continuation. Chosen.

## Decision

`Node` gains a serde-defaulted `dispatch_round: u32`: 0 for a row no batch
carried, one more than the batch it came from for a continuation, and inherited
by any row the chain places after it -- a `next` row placed by
`continue_after`, a split child placed by `place_split_from`, both a `next` row
and a child of what it splits -- so the whole chain reports the same depth.
`place_split_from` reads the parent's number under the same lock that places the
child.

`queue::DISPATCH_ROUNDS` is 8. `Tree::coordinate_dispatches` computes the round
a batch would open -- the highest `dispatch_round` among its members plus one --
and when that is past the cap it opens nothing: each member is tombstoned with
`dispatch_continued`, the anchor row (the members' `split_from` parent, falling
back to the first member) receives one notice, `ping-pong stopped after 8
rounds; the batch's continuation did not open`, and the coordinator moves on.
The human may still send another round by hand; the cap bounds the automatic
chain, not the queue.

The two errors the coordinator used to discard are now reported: a child that
`place_split_from` could not place is named in the settled text after the ones
that were placed (`could not place <name>: <why>`), a move whose
`assign_line` is refused leaves the row on its own baseline and says so in the
notice, and the runner keeps the row's own line when the move failed instead of
reading the line it never entered.

## Consequences

One chain runs at most eight automatic continuations; the ninth is refused, the
members carry the tombstone, and the anchor row says why. Because the counter
lives on the row, a restore from a snapshot counts the same rounds the chain
already ran, and a second pass of the coordinator cannot open the capped
continuation. A batch whose text the runner failed to place now reports what it
missed instead of claiming a split it did not make, and a refused move no
longer lets the row read the line it never entered.

Cost: eight is a guess, not a measurement -- a legitimate long chain stops
there and needs one key press (`␠`) to go on, and a chain of eight rounds of
submodule work is far more than anybody watches anyway. A row placed by hand
between the members of a batch carries round 0, so a human-driven `l`-dispatched
round can reset the depth of the chain it joins; the counter only follows the
links the coordinator itself writes. The delay edge is not closed either: a
continuation withheld because a member's line was busy still opens when that
line frees up, even if the human has meanwhile advanced the default line by
hand, so two chains may still exist for one round -- each of them capped on its
own.
