# 199. Let dispatch batches outlive member lines and account for every member

Date: 2026-12-28

## Status

Accepted. Amends [189](0189-let-the-coordinator-own-a-dispatch-member-s-next-move.md):
readiness now depends only on the batch's own members, not on the idle state
of their lines. Extends
[194](0194-bound-a-ping-pong-chain-by-its-uplink-budget-and-name-the-continuation-s-boundary.md)
with batch-member accounting. Amended by
[201](0201-only-a-workline-is-never-a-dispatch-target.md): the coordinator
still owns the next move and now propagates the members' dispatch lineage.

## Context

A dispatch batch is a group of split children that stand on different
submodule baselines and must be reviewed once every member has settled. Two
gaps made that collaboration unreliable.

First, readiness was checked against each member's whole line. A member line
with unrelated queued or running work therefore held the batch back even
though the batch's own rows had finished. A long queue on one member line
stranded every settled round behind it: the origin waited for a continuation
that could not open, the model's work sat done on disk, and the human had to
intervene or wait for unrelated work to drain. The continuation is placed on
the origin line's tail, so waiting for the member line added no ordering
benefit.

Second, the coordinator only summed the members that were still in the queue.
A split child that failed to place, a row the human deleted before
coordination, or a member that failed or was cancelled simply vanished from
the review. The continuation then read as if the batch had been complete.
Worse, the model could not tell from the continuation's context that a
submodule it was asked to cover had never run, so it reviewed a partial
result as if it were whole. The batch had no persisted record of how many
rows it intended to place.

## Options considered

- **Require every member line to be idle.** Rejected: unrelated work on a
  member line has nothing to do with the batch, and waiting for it ties one
  line's queue to another line's continuation.
- **Open the continuation as soon as the last member starts.** Rejected: the
  review would read an unfinished member and could open the next round too
  early.
- **Count members from the surviving queue rows only.** Rejected: it is
  exactly the behavior that let placed-but-lost rows disappear from the
  review.
- **Wait for only the batch's own members, and stamp the batch with its
  intended count.** Chosen. Readiness needs only the batch's members to be
  settled and to share an origin, while the continuation remains queued
  behind the origin line's own work. Each member carries the intended count
  so a gap can be computed from what survived, named in the continuation
  title for the model, and recorded as a notice for the human.

## Decision

`Tree::coordinate_dispatches` no longer checks `line_idle` on member lines.
A batch is ready when its origin line still exists, every member is settled,
and all members name the same origin. The existing idempotence key,
`dispatch_continued` tombstone and `DISPATCH_ROUNDS` cap are unchanged. The
continuation is still placed on the origin line -- after the parent row when
the parent stands there, otherwise at that line's tail -- so it never cuts in
front of the origin's own queued work.

`Node` gains `dispatch_expected: u32` (serde default zero, omitted when zero,
so old rows and batches read as unknown). `Queue::dispatch_to_line` sets it to
one for a single moved row. After the runner fans out a batch, it calls
`Queue::set_dispatch_expected(group, hits.len() as u32)`, which stamps every
non-continuation member of the group with the number of rows the fan-out
intended to place. A placement that failed therefore counts against the
batch when at least one sibling placed; if every placement fails, the parent
row's own result names each failed submodule and no batch exists to
coordinate.

When the batch is ready, `coordinate_dispatches` reads the expected count as
the maximum among its surviving members and computes `done`, `failed`,
`cancelled` and `missing = expected - members.len()`. When any of `failed`,
`cancelled` or `missing` is non-zero it builds a health summary such as
`1 done, 1 failed, 1 missing of 3 member(s)`, appends
`Batch health: ...` to the continuation title so the model sees it in the
task text, and records a `dispatch batch: ...` notice on the continuation.
A healthy batch emits neither. A batch with no expected count (zero) omits
the `of N` part and reports only the states it can see.

## Consequences

A settled batch no longer waits for unrelated work on its member lines. The
continuation still waits behind the origin's own queue, so the origin keeps
its ordering, but one busy line can no longer strand or stall another line's
round.

A lost member is visible in two places: the continuation's title (which is
also its task) and its notice list. The model is told how many rows were
expected and how many finished, failed, were cancelled or never reached the
queue, instead of reviewing a silent partial batch. The human can see the
same gap without reconstructing the fan-out.

Cost: one additional field per node and a small scan of the batch members at
coordination time. The expected count is only as good as the fan-out that
stamped it; old batches with the default zero cannot report a missing count,
only failed or cancelled members that remain in the queue.
