# 187. Keep the soft nudge and hand the row back at the hard limit

Date: 2026-12-27

## Status

Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md).
Amended by [188](0188-budget-an-aggressive-chain-instead-of-capping-each-row.md).

## Context

ADR 186 removed the soft "start concluding" nudge from aggressive rows and let
any answer's first `next` move open the next row. Row costs and round counts
after it more than doubled: 400k -> 751k tokens per row at the median, 22 -> 32
rounds, with 21 of 28 rows at 16 rounds or more. The token cost per round rose
only 3%; the growth was rounds per row, because the loop pushed a row to the
32-round ceiling and then opened another row.

A session's own screen showed the shape: a run of consecutive rows each ending
at 16-32 rounds, each paying a fresh prefix for the next continuation row. The
oneshot edit state (`OneshotEdit` buffer and caret) is tens of bytes and stays
in memory; it explains none of the RSS or token rise, and its interactive
checks remain untouched by this record.

## Options considered

- **Keep ADR 186's YOLO continuation and only lower the hard cap.** Rejected:
  the cost is per row count, not per round count; a lower cap just opens more
  rows.
- **Restore the soft nudge and the hard-limit continuation in aggressive, and
  keep oneshot as it is.** Chosen: aggressive still runs without a human for
  `ask` and `request_image`, and a row that hits its ceiling still turns its
  named move into the next row. Ordinary answers offer their moves again so the
  human sees the handover at round 16 and can stop the chain.

## Decision

An ordinary row in `aggressive` flow goes back to `(ROUND_SOFT, ROUND_HARD)` =
`(16, 32)`, so the status line asks the model to conclude from round 16. The
continuation condition drops the `aggressive` term and is again
`hit_ceiling || dispatch_continuation`: only a row at its hard limit or a
one-shot dispatch continuation turns its first `next` move into the next row.
An ordinary answer in either flow keeps its `next` block as an offer. Aggressive
still answers its own `ask` and `request_image`, and its status line still
tells the model not to hand the decision back; the wording drops the claim that
the loop opens the next row itself. A oneshot row keeps `(usize::MAX,
oneshot.rounds)` and the self-continue inside its own row.

## Consequences

Aggressive rows end at round 16 with a conclusion instead of spending the last
16 rounds unbidden, and the continuation row only appears at the 32-round
ceiling. Oneshot rows are unchanged.

Cost: a human sees more rows end with an offered move at round 16 or on an
ordinary answer, and has to press a key to take it; the loop no longer spends
the rounds between 16 and 32 automatically. The generated `decisions.md` index
carries the new row next to 186.
