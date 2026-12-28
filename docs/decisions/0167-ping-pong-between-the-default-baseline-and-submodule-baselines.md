# 167. Ping-pong between the default baseline and submodule baselines

Date: 2026-12-25

## Status

Accepted. Amended by [181](0181-cap-the-ping-pong-at-a-fixed-number-of-rounds.md),
[190](0190-dispatch-along-the-repository-hierarchy.md), and
[201](0201-only-a-workline-is-never-a-dispatch-target.md). ADR 201 replaces
the routing hierarchy and numeric caps with one target rule -- only a
workline is never a dispatch target -- and structural provenance.

## Context

When Pearl starts in a superproject, the default baseline can dispatch work to
submodule baselines. A default-baseline row that names two or more submodules
fans out one child row per submodule baseline and then settles as `split into N
submodule lines`; a row naming exactly one submodule is moved onto that
submodule's baseline. Both are one-way dispatches.

In real use that leaves the default line stopped. The human has to watch the
submodule rows, read their answers, and type the next stage by hand on the
default baseline. A ping-pong -- the default baseline continues as soon as the
submodule rows it dispatched have settled, and may do so over several rounds --
would remove that manual relay. Two constraints shape it:

- only the default baseline may start a round; a submodule baseline must never
  initiate a ping-pong;
- a workline's merge request also lands a row on a baseline, so the new
  line-to-line plumbing must say whether merge rows share it.

ADR 138 keeps rows flat, one row in one line, so any cross-line relationship has
to be a pointer on the row, never a copy.

## Options considered

- **Leave the default line stopped and keep the manual relay.** Simple and
  predictable, but it is the friction the ping-pong is meant to remove;
  rejected.
- **Let a settled submodule row push itself back to the default baseline.**
  Every submodule would race to advance the default line, a fan-out of two
  would open two continuations, and a submodule could effectively make the first
  move; rejected.
- **Have the default baseline coordinate a persisted dispatch batch.** The
  dispatcher records which default line originated the batch; once every member
  is settled and idle, the default baseline opens exactly one continuation.
  Idempotence comes from a batch key plus a tombstone on the members. Only the
  default baseline runs the coordinator; submodule-originated batches are
  ignored by construction. Chosen.
- **Make the continuation advance automatically forever.** A continuation whose
  title repeats the original task would fan out again immediately, with no
  judgement about whether another round is useful; rejected.
- **Extract one generic line-dispatch service and move merge rows into it.**
  A merge row is a real git merge hosted on the target repo's baseline and
  executed by merge code, not model work; treating it as a ping-pong
  continuation would mix git state with conversation rounds. Only the shared
  placement helper is reused, and merge semantics stay unchanged.
- **Use the existing `next` block for the next round.** The continuation is
  one-shot: its own title never auto-routes, and the model may end its answer
  with a `next` move. That move opens an ordinary default-line row whose text
  names the submodules, which the existing routing then fans out again. This
  reuses the model's existing judgement about whether a further round is worth
  paying for. Chosen.

## Decision

`Node` gains four serde-defaulted fields: `dispatch_group` (one token per
dispatch attempt), `dispatch_origin` (the default baseline line that
dispatched), `dispatch_continuation` (this row was auto-opened on the default
baseline), and `dispatch_continued` (the batch's continuation was already
opened, a tombstone).

The queue gains two dispatch primitives and one coordinator:

- `Queue::place_split(group, parent, line, title)` places a fanned-out child
  and tags its batch under one lock, so another lane cannot observe a queued
  child without its batch. It derives `dispatch_origin` from the parent's line.
- `Queue::dispatch_to_line(id, line, origin)` moves one default-baseline row
  onto a submodule baseline and mints its own batch token.
- `Queue::coordinate_dispatches()` runs on the default baseline only. A batch
  is ready when every member names the default baseline as its origin, is
  settled (`Done`, `Failed` or `Cancelled`), and its line is idle. It opens one
  continuation on the default baseline, keyed `dispatch:<group>` for
  idempotence across retries and restores, and tombstones every member so
  deleting the continuation never reopens it. A batch whose origin is not the
  default baseline is ignored: submodule baselines cannot start a round.

The continuation carries the original task title plus the sorted names of the
submodule lines that ran, and tells the model to end with a `next` block naming
any submodule needed for another round. It is `dispatch_continuation`, so
auto-routing by title is suppressed for that row. When its answer ends with a
`next` move, the existing `continue_after` opens an ordinary default-line row
whose title is the move; that row is auto-routed as usual and fans out or moves
again. Without a `next` move the ping-pong stops.

A continuation's context includes its batch members, so it can read what the
submodule rows answered. An explicit allowed set is now the request's whole
context before topic isolation runs for non-fold records, and cross-line
records admitted by that set are never considered covered by this line's fold
in either the streaming or indexed log read paths. Fold summaries remain
topic-isolated.

The runner calls `coordinate_dispatches()` before selecting the next row and
from `Worker::ready`, so both a single interactive runner and a serving fleet
wake as soon as the last member settles.

Merge rows are not part of this mechanism: `create_merge_row` and
`run_merge_row` keep their git merge semantics and never become continuations.
Only `Tree::insert_built`, the shared placement helper, is reused.

## Consequences

The default baseline automatically advances after a dispatched batch settles,
and multiple ping-pong rounds work by repeating the same loop when the model
offers a next move. The flat-row invariant of ADR 138 is preserved: rows are
never copied across lines, only tagged with pointers.

The batch key and member tombstones make coordination idempotent across races,
retries and snapshot restores, and a deleted continuation stays closed. Because
a line must be idle before its batch is continued, any human-queued work on a
submodule line delays the default continuation until that line settles.

A continuation costs one model request and reads the batch members' rows. The
request reuses the normal fold and cache path, but it is a new row and thus a
fresh prefix. The loop stops whenever the continuation offers no `next` move,
so an unhelpful round is not repeated automatically.

Cost: one extra model request per dispatch round (the continuation itself),
plus the context of the rows it reviews; queued human work on a submodule line
delays the continuation until that line is idle. No wall-clock trigger or
extra summarization request is introduced. Merge rows pay nothing new because
they stay outside this mechanism.
