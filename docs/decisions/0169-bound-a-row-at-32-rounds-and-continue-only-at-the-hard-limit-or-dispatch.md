# 169. Bound a row at 32 rounds and continue only at the hard limit or dispatch

Date: 2026-12-25

## Status

Accepted. Amends [129](0129-why-the-round-limit-opens-the-row-the-answer-named-and-why-pearl-s-own-rows-are-drawn-dim.md)
and clarifies [167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md).
Amended by [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md).

## Context

The post-0.16.0 log showed 14 rows and 376 rounds billing 8.36M prompt tokens
and 51 minutes. Four rows carried most of that work. One human request,
`82b92de6` ("检查文档正确性，打磨readme"), spent its 64-round aggressive budget
without a single edit; the hard limit then opened `f5e3db9b`, which spent 44
more rounds and only edited four lines. A single request therefore paid 123
rounds.

Two mechanisms allowed that shape. `Flow::Aggressive` had been widened to
`(ROUND_HARD, ROUND_HARD * 2)`, so the hard limit was 64 rather than the
`ROUND_HARD = 32` the constants still named. Separately, `efb62d333` made any
row PEARL opened (`opened_after.is_some()`) take its first `next` move at any
round, so a strand of PEARL-opened rows could keep opening rows without a
human in the loop. That contradicted ADR 129, which says only the row that hit
the hard limit continues itself and a normal ending still offers its moves.

ADR 167 needs one exception: a dispatch continuation opens a row on the
default baseline even before a hard limit, because the model's `next` move is
how the ping-pong asks for another submodule round. The distinction is
`Node::dispatch_continuation`, not whether some row opened the row.

## Options considered

- **Leave the budgets as they were.** Keeps long autonomous runs, but the
  post-0.16.0 sample shows the extra rounds were spent re-reading the same
  files rather than finishing work.
- **Remove every automatic continuation.** Restores ADR 62's "offered, not
  sent" literally, but undoes ADR 129's hard-limit handover and ADR 167's
  dispatch ping-pong.
- **Halve the budgets and scope continuation to its two owners.** `aggressive`
  gets `(16, 32)` and `cautious` `(8, 16)`. A normal answer from a row PEARL
  opened keeps its `next` block as an offer; only the hard limit or a dispatch
  continuation opens the next row. Chosen.

## Decision

`step_task` derives `(round_soft, round_hard)` from the flow as
`Aggressive => (16, 32)` and `Cautious => (8, 16)`. The status line starts
asking the row to conclude at the soft point and stops tools at the hard
point.

The answer path splits the `next` block and calls `continue_after` only when
`base_rounds + rounds >= round_hard` or the row has
`dispatch_continuation == true`. A row opened by `continue_after` is not a
dispatch continuation: if it finishes before its own hard limit with a move
left, the block stays in its answer and waits for the human.

## Consequences

A human request can spend at most 32 model rounds per row before the chain
stops or a fresh PEARL-owned row starts, and the status begins steering the
model toward an answer after 16. This is half the previous aggressive ceiling
and keeps the cautious half at 16, so the two modes still trade rope for cost.

ADR 129's hard-limit chain and ADR 167's one-shot dispatch ping-pong both
survive. The cost is less rope for a genuinely long investigation: a row that
needs more than 32 rounds now names the next move and opens another row,
paying a fresh prefix and one extra handover.

Cost: half the rounds before a forced answer, one extra row on work that truly
needs more than 32 rounds, and no unbounded silent chain from a row PEARL
opened at a hard limit.
