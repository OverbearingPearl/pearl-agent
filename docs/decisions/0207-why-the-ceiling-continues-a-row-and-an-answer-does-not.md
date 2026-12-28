# 207. Why the ceiling continues a row and an answer does not

Date: 2026-12-28

## Status

Accepted. Supersedes the next-block parts of
[164](0164-keep-the-first-move-of-a-repeated-kind-instead-of-refusing-the-whole-block.md),
[186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md),
[201](0201-only-a-workline-is-never-a-dispatch-target.md) and
[204](0204-let-a-next-block-say-whether-its-move-is-needed.md); amends
[188](0188-budget-an-aggressive-chain-instead-of-capping-each-row.md): the
cap is across the chain. Amended by
[208](0208-why-a-commit-row-opens-no-continuation.md) and
[209](0209-why-both-flows-share-one-round-budget.md).

## Context

Three schemes in a row existed to let a model open rows: free-form moves gated
by a mode switch (ADRs 164, 181), provenance routing (201), and then a `next`
block in every answer with a `need: no` signal (204). The block made every
ordinary answer end in Markdown (JSON fences in the transcript, invalid JSON
falling back to a regex over prose), forced the routing rules to be spelled out
to the model in every prompt, and still never solved the real failure: the
model wrote work into the block that was nothing like the work it had just
done.

The round ceiling already decides when a row is unfinished, and the runner sets
it without the model's help: 32 rounds in aggressive flow, 16 cautious, 1 when
the human types `:rounds 1`, 8 for a coordinator. An answer is a finished row;
a cut is an unfinished one.

## Options considered

- **Keep the `next` block and tune its prompt.** Every round still ends in
  boxed JSON, and the model still chooses to stop or go on.
- **Drop the block and never continue.** No automatic rows at all; a cut-off
  row leaves the work where it stopped.
- **Continue only at the round ceiling.** Chosen: the cut is the one objective
  sign the runner already owns, and an answer stays the whole answer.

## Decision

An answer is the whole answer: nothing in it is parsed as a request for a row,
no block is asked for, and the report draws the words as written.

A row cut off by its round ceiling in aggressive flow opens the next row on its
own line by itself (`queue::continue_after`), titled `Continue "<row title>"
after it reached its round limit`, and notes on the cut row `round ceiling N
reached; the next row on this line continues the work`. A cautious row stops
at the ceiling and leaves the line to the human. A oneshot row never opens a
row of its own, and neither does a commit row (ADR 208). A dispatch batch
member never opens a row: the coordinator owns the round (ADR 189), and a
dispatch onto a line the chain already visited is a structural no-op (ADR
201, dispatch half only).

A chain of continuation rows is capped at 64 rounds and 400,000 uplink tokens
across the chain; past that the cut row completes and no further row opens
(ADR 188, applied across the chain instead of one row).

## Consequences

No prompt asks for a `next` block; `finish_reason` stops mixing the model's
intent with the runner's decision, and the report loses its move rows. A
coordinator row cut off by its ceiling is continued by the same ceiling rule
as any aggressive row, and aggressive rows still answer their own `ask` and
`request_image` calls (ADR 186).

Cost: the model can no longer end a finished row's line with a pointer to the
next piece of work; work that wants to continue past its row must reach the
ceiling, or be started by the human.
