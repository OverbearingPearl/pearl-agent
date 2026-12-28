# 192. Let the line that dispatched own its continuation

Date: 2026-12-28

## Status

Accepted. Amends [190](0190-dispatch-along-the-repository-hierarchy.md).
Amended by [201](0201-only-a-workline-is-never-a-dispatch-target.md): the
continuation's own move is no longer stopped by chain caps; repeats are
structural no-ops. Amended by
[202](0202-let-a-settled-dispatch-wake-its-continuation-and-refuse-a-repeated-failed-action.md):
the continuation wakes the surface without a keypress, and a repeated failed
concrete action is refused rather than paraphrased past.

## Context

ADR 190 kept dispatch itself along the repository hierarchy, but left the
continuation with the default baseline only: `runner.rs` took `origin` from
`default_line_if_any()` filtered to the default baseline, and
`Tree::coordinate_dispatches` returned early unless that line was the default
baseline and ignored every member whose `dispatch_origin` named another line.
A workline that handed a row down to a submodule baseline therefore got nothing
back on its own line, and a submodule baseline that did so also had its batch
dropped: the row ran on the submodule baseline and the fork stayed planned with
no continuation to review the answer, so the human had to move rows by hand.
With no default baseline at all the runner fell back to `assign_line`, which
records no batch at all, so nothing was ever reviewed.

## Options considered

- **Leave the origin as the default baseline.** Every workline or submodule
  baseline that dispatches becomes a dead end for the coordinator. Rejected.
- **Keep the default baseline as the only dispatcher again (ADR 167).** That is
  what ADR 190 fixed: worklines are the same repository's branch and must be
  able to hand work down. Rejected.
- **Let the line that dispatched own its continuation.** Chosen: the batch's
  `dispatch_origin` is the line the row stood on, and the continuation opens on
  that same line. The round cap `DISPATCH_ROUNDS` and the one-shot
  `dispatch_continuation` guard stay, so a model that keeps asking still stops
  after eight rounds wherever the round runs.

## Decision

`runner.rs` takes `origin` as the row's own line (`queue.line_of(id)`), whether
it is the default baseline, a submodule baseline or a workline, instead of the
default baseline only. `Tree::coordinate_dispatches` no longer requires a
default baseline: it groups dispatch members by batch and reads each batch's
origin from its members' `dispatch_origin`. A batch whose members disagree on
the origin, or whose origin line is gone, is ignored. The continuation is
placed on the origin line -- right after the parent row when the parent stands
there, otherwise at that line's tail -- and carries `dispatch_origin` and
`line` set to the origin line. The title, the key idempotence guard, the
`dispatch_continued` tombstone and the `DISPATCH_ROUNDS` cap are unchanged.

## Consequences

A workline or submodule baseline that dispatches gets its review continuation
back on its own line, so a fork is no longer left planned waiting for a human.
As before, upward and sibling directions stay forbidden: targets are always
baselines of the dispatching line's own repository.

Cost: a submodule baseline or workline can now start its own round, so a
mistaken model can ping-pong up to the cap on that line; the round cap fires on
the origin line and says `ping-pong stopped` there. The regression stories pin
the continuation landing back on the submodule baseline and on the workline,
and a batch with two origins continuing under neither.
