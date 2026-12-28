# 189. Let the coordinator own a dispatch member's next move

Date: 2026-12-28

## Status

Accepted. Amends [181](0181-cap-the-ping-pong-at-a-fixed-number-of-rounds.md)
and [188](0188-budget-an-aggressive-chain-instead-of-capping-each-row.md).
Amended by
[201](0201-only-a-workline-is-never-a-dispatch-target.md): the coordinator
still owns a batch member's next move, but no chain budget stops its own
continuation. Amended by
[202](0202-let-a-settled-dispatch-wake-its-continuation-and-refuse-a-repeated-failed-action.md):
a settled batch keeps the surface awake for its continuation, and a next move
repeating an action this chain already failed is left as an offer.

## Context

A run in `aggressive` mode on the parent repository stayed stuck on a task the
sandbox could not finish (`git submodule init` of two submodules, which needs
the parent repository's `.git/config`). The log showed a ping-pong that never
reached the round cap: 99 rows in 33 dispatch batches, 66 split children and
33 rows opened by `continue_after`, all at `dispatch_round` 3 or 4, still
growing when it was cancelled.

The chain was:

- a row on a baseline whose text named both submodules fanned out into two
  split children, one per submodule baseline, tagged with a batch;
- a split child's answer ended with a `next` move that named both submodules
  again, because the task itself still named them;
- in `aggressive` mode (or at the hard limit) the runner turned that move into
  a `continue_after` row on the child's own submodule baseline. That row
  carries `opened_after` but no `split_from`, no `dispatch_continuation` and
  no batch, so the fan-out guard (`!is_split && !is_continuation`) did not see
  it and it fanned out again into a fresh batch at the same round.

Neither backstop could fire. `dispatch_round` only advances when
`coordinate_dispatches` opens a continuation, and that requires every member
line to be idle; the aggressive `continue_after` queued an unsettled row on
the line the moment a member settled, so the coordinator never opened a
continuation and the round stayed at 3 or 4. `chain_spent` walks
`opened_after` only, and a split child's `opened_after` is empty, so the
aggressive chain budget reset to one or two rows at every split. The
coordinator was already the only place 167 and 181 let the next round start;
the member rows bypassed it.

## Options considered

- **Leave the aggressive chain to continue a member and trust the model to
  stop.** That is what happened: the model could not finish the task and every
  answer re-offered the same move. Rejected.
- **Mark the `continue_after` row as already split so it never fans out
  again.** It stops the fan-out, but the next round then runs on a submodule
  baseline with no batch and no continuation, and the round still never
  advances; the coordinator stays bypassed. Rejected.
- **Make `coordinate_dispatches` ignore the line busy with the chain's own
  next row.** It would open a continuation next to the row the chain already
  opened, paying for two rows for one round. Rejected.
- **Suppress the automatic next-move handover for dispatch batch members.**
  Chosen: a member is not the row that continues the ping-pong. Its answer
  stays complete (the `next` block remains an offer the continuation's context
  carries), the coordinator waits for the whole batch and their lines, opens
  the one continuation counted at `dispatch_round + 1`, and that
  continuation's own `next` move opens an ordinary default-line row which
  fans out as 167 wrote. The round advances every cycle and the cap of 181
  fires after eight.

## Decision

The runner computes `batch_member` as a row with `dispatch_group` set that is
not itself a `dispatch_continuation`. For a batch member, the aggressive chain
(`chain_open`) and the hard round limit (`hit_ceiling`) no longer turn the
answer's first `next` move into a `continue_after` row; only the coordinator's
continuation (`dispatch_continuation`) still does. Cautious rows, ordinary
default-line rows, aggressive chains off a baseline and oneshot rows are
unchanged.

## Consequences

A member row's next move is an offer on the member row, and the batch's
continuation is what carries the round forward. The default baseline keeps
exclusive control of ping-pong rounds, so the round cap and the chain budget
see every round again. A stuck model that repeats a multi-submodule move now
stops at `DISPATCH_ROUNDS` with the `ping-pong stopped` notice instead of
growing the queue and spending without bound.

Cost: the continuation now pays for the round even when a member had a useful
next move of its own, and a member's line has to stay idle for the
continuation to open (as 167 already required). The regression stories pin a
member opening no row after itself and a chain whose members keep naming both
submodules draining at the cap.
