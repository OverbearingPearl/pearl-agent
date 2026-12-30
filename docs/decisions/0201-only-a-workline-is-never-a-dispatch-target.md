# 201. Only a workline is never a dispatch target

Date: 2026-12-28

## Status

Accepted. Amends
[167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md),
[181](0181-cap-the-ping-pong-at-a-fixed-number-of-rounds.md),
[189](0189-let-the-coordinator-own-a-dispatch-member-s-next-move.md),
[190](0190-dispatch-along-the-repository-hierarchy.md),
[192](0192-let-the-line-that-dispatched-own-its-continuation.md),
[194](0194-bound-a-ping-pong-chain-by-its-uplink-budget-and-name-the-continuation-s-boundary.md),
[195](0195-let-the-origin-checkout-s-own-paths-stay-on-the-origin-line.md),
[199](0199-let-dispatch-batches-outlive-member-lines-and-account-for-every-member.md),
and [200](0200-make-an-aggressive-chain-budget-aware-and-keep-it-moving.md).
Dispatch is now free in every direction except onto a workline, and the
safety comes from structural provenance rather than numeric caps. Amended by
[236](0236-ask-the-human-before-a-draft-is-split-or-a-row-is-dispatched.md):
a launch with a surface asks the human before dispatching, and only `y`
moves the row. Amended by
[202](0202-let-a-settled-dispatch-wake-its-continuation-and-refuse-a-repeated-failed-action.md):
a no-progress row records its failed concrete actions so a continuation left as
an offer does not re-run them.

## Context

Every earlier dispatch ADR added a guard for a specific failure, and the
guards accumulated into a routing matrix that no longer matched the work:

- ADR 190 restricted routing to one repository's nested submodules. The
  default baseline could reach submodule baselines, but a submodule baseline
  could not reach the superproject baseline or a sibling, and cross-repository
  work had to be moved by hand.
- ADR 181 capped a ping-pong at `DISPATCH_ROUNDS`, ADR 194 added
  `DISPATCH_CHAIN_UP`, and ADR 200 added `chain_spent` plus a repeated-title
  count. Each was a numeric fuse on a chain that could already be described
  structurally. In aggressive mode those fuses turned a `next` move back into
  a manual offer, so an otherwise healthy run stopped and waited for a human.
- Duplicate placement and looping were treated as budget problems rather than
  identity problems. A retried fan-out could place the same work twice, and a
  bounce back to a line the chain had already left could only be stopped once
  a round or token cap bit.

The result was wasted rounds, lost continuation work, and manual
intervention in the mode meant to avoid it. The constraint that actually
matters is much smaller: a dispatch is a change of line, a workline is a
private branch a human or a running row owns, and nothing may land on it.
Every other pairing is ordinary collaboration.

## Options considered

- **Keep the hierarchy and tune the caps.** Rejected: caps stop useful work
  at an arbitrary depth and say nothing about whether a target is a repeat.
  The dispatch matrix was already refusing legitimate baseline-to-baseline
  moves.
- **Free every direction without provenance.** Rejected: without a record of
  where the work has stood, a fan-out can duplicate content and two lines can
  hand the same row back and forth forever.
- **Detect loops with a timeout or a breaker.** Rejected: a breaker is a
  numeric cap by another name. The queue already knows the chain links, so
  the loop is visible before the row is placed.
- **One target rule, persisted lineage, canonical work identity, and
  structural no-ops.** Chosen: a dispatch may target any baseline from any
  line, and the only refused target is a workline. A row remembers the lines
  its work has visited; naming an already visited line, or repeating work
  already in the chain, is a no-op instead of a new row.

## Decision

**The only dispatch target restriction is a workline.** `QueueError` names
`WorklineTarget`, and `dispatch_to_line` / `place_split_from` refuse a target
whose line is not a baseline. Baseline-to-baseline, superproject-to-submodule,
submodule-to-superproject, sibling-to-sibling, cross-repository and
workline-to-baseline dispatches are all allowed.

**Provenance answers the safety questions.**

- `Node::dispatch_lineage` records the lines the work's chain has passed
  through. A move appends the parent line, the origin and the target; a fan-out
  child starts from its parent's lineage and appends the same three points.
  `Queue::line_in_lineage` answers whether a target has already been visited.
  A dispatch onto the row's own line or any line in its lineage is a structural
  no-op: it returns the row's current batch token (or a fresh one) with no
  mutation, no re-tagging and no second continuation. This is the cycle and
  mutual-dispatch guard; there is no round or token cap involved.
- `canonical_work(title)` collapses whitespace and lowercases the title.
  `place_split_from` is structurally idempotent: a child for the same parent
  (or batch) on the same line with the same canonical title returns the
  existing child instead of a duplicate. A fan-out onto a line the chain
  already visited returns the parent with no new row, so the caller can count
  the placement as not made.
- `Tree::chain_rows` walks `opened_after`, `split_from` and
  `dispatch_group` with a visited set, and `work_in_chain` /
  `work_in_chain_on_line` ask whether the same canonical work already exists
  in that chain. A continuation checks this before turning its `next` move
  into an ordinary row, so repeating the same work stays an offer.
- The coordinator's continuation inherits the union of its members' lineages
  plus the origin, so the next round knows every line the chain has touched.
  `Queue::continue_after` clears the lineage for genuinely new work, which is
  allowed to visit a line again.

**Routing is free and only guards structure.** The runner auto-routes a row
only when it carries no dispatch provenance (`dispatch_group`, `split_from`,
`dispatch_continuation` or a non-empty lineage). Candidate targets are every
baseline in the queue plus repositories discovered from `.gitmodules` under
the union of the launch root and the current line's repository. A candidate is
named when the task text names its line name, repository basename or path via
`pearl_git::worktree::names_repo`. Routing skips the current line, every
workline, any line in the row's lineage, and any line already carrying the
same work in this chain. Several named targets fan out (`split into N lines`);
one named target moves the row; a task naming only its own line stays put
silently. The origin checkout's own paths still win (ADR 195). A row that was
already dispatched never routes again, so its provenance stops a bounce.

**Numeric dispatch caps are removed.** `DISPATCH_ROUNDS`,
`DISPATCH_CHAIN_UP`, `dispatch_chain_up`, `chain_spent` as a continuation
gate, and the aggressive repeated-title counter are gone. In aggressive mode
an ordinary row, a row at the per-row hard limit, and a dispatch continuation
all keep moving while the model names a move that is not a repeat: `may_continue`
is true for a dispatch continuation and for an ordinary non-batch-member row
in aggressive mode or at the hard limit. Batch members still leave their
`next` move to the coordinator (ADR 189). The per-row `ROUND_HARD` handover
stays; it bounds one row's conversation, not dispatch.

## Consequences

Dispatch now behaves like one simple rule plus provenance. A workline is
never a target; every baseline can collaborate with every other baseline,
including back to the superproject and across repositories, and a workline can
hand work out to a baseline. Duplicate content and circular or mutual
dispatch terminate at the placement boundary: the same child is returned
rather than copied, and a visited line is a no-op rather than a new batch.

Aggressive mode no longer stops a live chain because a counter ran out. It
stops only when the model repeats work already in the chain, leaving that move
as an offer, or when a row reaches its own hard limit. The model is told the
truth: there is no chain budget to spend, and the chain takes the next move
unless it repeats work.

Cost: each node carries a small `dispatch_lineage` vector, persisted with the
queue. `work_in_chain` walks the chain's links once per targeted line, and a
placement canonicalizes titles over the chain. Those are proportional to the
chain the run actually created, not to a fixed ceiling, and they replace the
round and token accounting walk that the caps required.
