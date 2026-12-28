# 212. Name a continuation after its chain root and settle the cut row first

Date: 2026-12-29

## Status

Accepted. Amends [207](0207-why-the-ceiling-continues-a-row-and-an-answer-does-not.md),
[209](0209-why-both-flows-share-one-round-budget.md) and
[211](0211-halve-the-repeated-context-budgets.md).

## Context

A run of five continuation rows on one line showed three faults at once.

Each continuation built its title from its parent's title, so a chain read
`Continue "Continue "继续" after it reached its round limit" after it reached
its round limit` -- a stack of quoted quotes with no escape and no length
bound that grew with every row.

Every continuation also resent its parent's sixteen rounds instead of
replaying it as a handover. `Runner` queued the continuation before completing
and closing the cut row, so the parent carried no handover when the
continuation built its request and `replay::collapsed` matched nothing.

And `CHAIN_ROWS` was 12 with `CHAIN_UP` at 4M: five rows each paying ~270k
prompt tokens ran ~¥0.33 for one enquiry that had already concluded.

## Options considered

- **Keep the parent title and escape the quotes.** Still grows a quoted
  string that gets longer and less readable every row.
- **Number the rows (`Continue 3 of "…"`).** Adds a field to the node for a
  label the human already reads off the line.
- **Title it after the chain root, clipped to one line.** Chosen: the human
  matches every row of the chain by the one title they typed, and
  `facts::clip_one_line` with `HANDOVER_WORD` is already the rule for one-line
  titles.
- **Complete and close the cut row before queueing the continuation.** Chosen:
  the handover is rebuilt from the node, so it has to exist before the next row
  builds its request; otherwise `collapsed` resends every round.

## Decision

`facts::continuation_title(&queue, id)` walks `opened_after` back to the root
(`opened_after.is_none()`), clips the root's title to `HANDOVER_WORD` (160)
runes on one line, and builds `Continue "<root>" after it reached its round
limit`. A continuation's title is therefore the same for the whole chain.

A row cut off at its hard ceiling is completed with `queue.complete` and
closed with `close_the_row` before `queue::continue_after` queues its
continuation, so the continuation replays the cut row as request, fold and
answer rather than as sixteen rounds.

`CHAIN_ROWS` drops from 12 to 4; `CHAIN_UP` stays at 4,000,000 and
`CHAIN_STALLED` at 2. `docs/glossary.md`, `docs/keys.md` and
`docs/architecture.md` record the 4-row / 4,000,000-token chain budget, which
had been documented as 32 rounds and 1,000,000 uplink tokens since ADR 209.

## Consequences

A chain's rows all carry the root's title; the surface shows one task running
over several rows, and the line width no longer grows with the chain. A
continuation sends the cut row as one folded page, so its prompt is a fraction
of sixteen raw rounds (the constant the ADR 211 halving wanted to cut).

`CHAIN_ROWS = 4` caps a stalled-but-writing chain at four rows plus its root.

Cost: a continuation no longer distinguishes itself from its root by title, so
a human reading two chains of the same root cannot tell which row is the
third; and a 4-row cap may stop a long task that would have finished in a
fifth row -- the human runs it again (ADR 207's answer on its own hand).
