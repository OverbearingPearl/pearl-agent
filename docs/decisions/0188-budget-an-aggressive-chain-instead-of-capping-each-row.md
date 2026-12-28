# 188. Budget an aggressive chain instead of capping each row

Date: 2026-12-27

## Status

Accepted. Amends [187](0187-keep-the-soft-nudge-and-hand-the-row-back-at-the-hard-limit.md).
Amended by [189](0189-let-the-coordinator-own-a-dispatch-member-s-next-move.md).
Amended by [209](0209-why-both-flows-share-one-round-budget.md): the chain
uplink cap is 1,000,000.

## Context

ADR 187 restored the soft "start concluding" nudge and put the aggressive
continuation back at the hard limit. Measured after the restart on the new
binary, five naturally finished aggressive rows had a median of 23 rounds and
624k uplink tokens (against 22 rounds and 400k at the baseline): the nudge is
only a line in the status text, and models keep working to the 32-round ceiling
(`781d1f01` read the nudge in its own reasoning at round 27 and still ran on;
`0a323c42` answered at round 23). Two of the five rows hit 32/32.

So 187 neither saved the cost nor kept the YOLO loop: every ordinary answer
handed the move back to a human, while the rows that ran on still paid for
32 rounds of a context that had grown from 24k to 28-39k per round.

## Options considered

- **Make the soft nudge binding: refuse tool calls from round 16.** Rejected:
  stopping a model mid-test that then needs a human keypress destroys the
  YOLO experience ADR 186 was written for.
- **Lower `ROUND_SOFT`.** Rejected: the cost is in rounds per row and in the
  context each round re-pays; a lower nudge is still only a sentence.
- **Budget the chain the aggressive loop opens.** Chosen: rows keep opening
  themselves while the chain has budget left, so the loop never waits for a
  human, and the budget is charged across the chain instead of per row, so the
  spend is bounded without stopping a row mid-work.

## Decision

`aggressive` again takes the first `next` move of an ordinary answer into the
next row on the same line, without a keypress; oneshot rows and `cautious`
are unchanged. The continuation is bounded by the chain: `chain_spent` walks
`opened_after` back from the row and sums each node's rounds and uplink tokens,
and once the chain has spent `AGGRESSIVE_CHAIN_ROUNDS` = 32 rounds or
`AGGRESSIVE_CHAIN_UP` = 400,000 uplink tokens the move is an offer the human
starts. The budget is the only gate on aggressive continuation: a row that
reaches its own 32-round hard ceiling after the chain has spent its budget
offers its move instead of reopening the chain. The per-row
`(ROUND_SOFT, ROUND_HARD)` = `(16, 32)` stays as it was in 187. The status line
tells the model the chain takes the next move while its budget lasts and offers
it after; it no longer tells an aggressive row that the human starts every
move (the wording 187 left in place). Dispatch continuations remain
unconditional under ADR 167/181.

## Consequences

An aggressive loop still moves from one row to the next on its own, so nothing
asks for a keypress until a chain has spent its budget; the chain ends with a
```next offer rather than an unbounded run. A chain of short rows now ends
sooner than it did at a per-row 32-round ceiling, and a long row still stops at
32 rounds.

Cost: `chain_spent` reads the queue's nodes on every answer, the budget is
expressed in the sizes the log already records, and the tests pin the
auto-opened row, the offer once 400k uplink tokens are spent, and the offer
when the last row reaches its hard ceiling after the budget is gone. The
generated `decisions.md` index carries the new row next to 187.
