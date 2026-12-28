# 204. Let a next block say whether its move is needed

Date: 2026-12-28

## Status

Accepted. Amends
[186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md)
and
[202](0202-let-a-settled-dispatch-wake-its-continuation-and-refuse-a-repeated-failed-action.md):
an aggressive chain still opens the next row without a human, but only from a
block that says its move is needed.

## Context

A line in `aggressive` mode grew to 48 rows on a task that had been delivered in
its first dozen. 45 of the 48 rows were automatic continuations and 28 (58%)
changed nothing: 5.5M of the line's 17.0M uplink tokens went to rows that left
no tracked file, and 16.1M was cached prefix re-paid for each new row. Every one
of those rows was opened by the runner taking the first move of the previous
answer's `next` block.

The block has one shape and two meanings. In cautious it is an offer the human
presses; in aggressive the runner calls `continue_after` on its first move
without asking. A model that has finished the requested work but can name one
more improvement writes a perfectly honest block whose moves are phrased as
optional polish -- `若要继续，先读…`, `如需再确认…` -- and the runner cannot tell
that sentence from a required next step because the format carries no such
field. With the numeric chain fuses gone (ADR 200, ADR 201) and the structural
guards covering only repeated work (ADR 201) and repeated failed actions
(ADR 202), the only remaining stop was the model happening to omit the block.

## Options considered

- **Trust the wording and ask the model in the status line to name only
  required moves.** Rejected: the statement already asks for prioritised moves,
  and a helpful model still writes its optional polish in the same block; prose
  is not a readable field.
- **Parse optional phrasing (`if you want`, `若要继续`) heuristically.**
  Rejected: non-deterministic, translation-dependent and not inspectable from
  the answer.
- **Add a numeric fuse or stop on zero-progress rows.** Rejected as the
  primary fix: ADR 200 and ADR 201 removed numeric caps for good reasons, and a
  zero-progress rule would also refuse legitimate read-only investigation rows.
- **Give the block a `need:` line and take the default as needed.** Chosen: a
  deterministic bit the model writes in its own answer, with `need: yes` as the
  default so every block and story written before the line existed keeps the
  meaning it had.

## Decision

`next::Offer` gains `need: Need` -- `Yes` by default, `No` when the block says
so -- and `Offer::needed()`. `next::block` reads a `need:` line anywhere after
`left:`; the line accepts the same dressing and wide colon as the other keys,
is never offered as a move, and any value other than `no`, `false` or
`optional` still needs the move so a misspelt value cannot silently turn
required work into an offer.

The runner opens the next row only when `offer.needed()`: that gates the
aggressive continuation, the hard-limit continuation and the dispatch
continuation alike. A block marked `need: no` completes the row with the block
still in the answer, so the keys stay pressable by a human, and records the
notice `next block says need: no; the optional move is left as an offer`. The
aggressive no-move nudge is skipped for a `need: no` block. A oneshot row
treats `need: no` as the model saying it is finished and completes without
another request.

The runtime statement asks for the line after `left:`, the aggressive status
line says `need: yes` while the work must continue and `need: no` when the task
is delivered and the moves are optional polish, and the dispatch continuation's
instruction names `need: yes` for another round and `need: no` when the batch's
work is done.

## Consequences

A model that has delivered the task can say so in a first-class field and
still offer the polish a cautious human may press; the aggressive chain ends
there instead of opening a row for a suggestion. Blocks without the line keep
the old behaviour, so no existing chain or story changes until a model writes
the bit.

Cost: the model chooses one word per answer, and a model that marks every
block `need: yes` is only bounded by the existing structural guards
(`work_in_chain`, `failed_actions`) and the human's eye, not by a budget. The
statement grows by one clause, which every task in the shared prefix pays
once.
