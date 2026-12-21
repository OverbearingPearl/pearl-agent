# 130. Why a wait on the write lane is ended by the human and not by a clock

Date: 2026-12-21

## Status

Superseded by [132](0132-why-every-topic-owns-a-git-worktree.md).

## Context

A row that asked for the write lane while another line held it waited with a
bound. When the bound ran out, `WriteLane::acquire` returned
`LaneWait::TimedOut`, `tools.rs` turned that into a failed tool call, and the
round went back to the model with the sentence "stopped: waited 60s for the
write lane". The model's only move was the same call again, so three rounds
were bought in a row to be told the same thing: sixty thousand tokens for not
one byte written.

The bound was written as protection -- "a writer in a long command or a human
question must not hold every other line hostage" -- but the row is already
`Running` inside its tool call and nothing is re-sent when the lane arrives.
The only thing the clock could end was a wait the human had not asked to end.

## Options considered

- Keep the bound and let the model retry: the retry is the cost, and the model
  cannot do anything else while it waits.
- Give the wait its own back-off in the runner: still a clock, still a failed
  call, and a second place to tune the same number.
- Let the wait run while the row runs, and use the interval only to say again
  in the report who holds the lane. The human ends it by taking the row away,
  which is the one thing the wait cannot outlive anyway.

## Decision

`WriteLane::acquire`'s duration argument is `said_every`, not `bound`: the row
notes `waiting for the write lane: <who>` on its own activity once, then again
every `said_every` while the wait goes on, and returns `Err(Cancelled)` only
when `queue.is_running` says the human took the row away -- stopped or held.

`LaneWait::TimedOut` stays in the enum because callers name it in a `match`,
and is documented as never produced by `acquire`. `WRITE_WAIT` in `tools.rs`
keeps its value and loses its meaning as a deadline.

## Consequences

A row waiting on a busy lane waits until the lane arrives or the human takes
it away; it never hands the round back to the model to ask again. The report
keeps saying who holds the lane, so a long wait is visible where the human
already reads the row.

Cost: a writer stuck on a human question no longer releases the waiting row on
its own. The row sits in its tool call, visibly waiting, and the human's move
is to stop or hold it. The lane itself is untouched by this change --
`WriteGuard`'s drop still releases it.
