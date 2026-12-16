# 93. Why the next row also hears the clock

Date: 2026-12-12

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

The elisp log has 71 rows that wrote a `plan`. Their median price was five
rounds, 55k tokens and six minutes. The rows ran ten rounds, billed 179k prompt
tokens and took about one minute of the row's own clock. The round ratio held
near 2.0x through every quarter of the log, so the anchor added in ADR 91 did
not move it: the model read the anchor, called the next task smaller and wrote
the old price again.

Minutes were the one number it had no way to check. The ledger's `off()` and
the anchor both named rounds and tokens, but neither named the clock. The
ground called minutes "what the human feels", which invited the model to price
the whole human task rather than the row the runner measures: model wait plus
the tools it calls. The example in that ground, `rounds: 2, tokens: 12k,
minutes: 2`, was also far from what a row in this log actually costs.

## Options considered

- Leave minutes unmeasured and let the model keep its human-scale estimate.
  Rejected: the number is written, displayed and compared by a human, but the
  writer never sees its miss.
- Add a gate that rejects a price outside the historical band. Rejected: the
  numbers are recorded, not obeyed (ADR 91), and a gate would stop work the
  human asked for because a guess was off.
- Name the clock and its miss in the same ledger and anchor the model already
  reads, and set the example near the measured median. Chosen.

## Decision

`facts::off` now says `minutes 0.2x` beside the round and token quotients.
`facts::price_anchor` names the median minutes of the last settled rows and the
factor by which their written minutes missed, when at least one of them ran a
minute or more. Rows measured in milliseconds alone say nothing about minutes:
a quotient from a clock that never started is not a measurement.

The ground says minutes are the row's own clock -- the wait for the model plus
the tools it calls -- and sets the example to `rounds: 8, tokens: 150k, minutes:
1`, near the medians this log shows. The example is a scale, not a default: the
anchor still takes precedence when the tree has a history.

## Consequences

The row that writes the next price now has all three misses in the same line
it already reads. Rows whose clock is under a minute keep their old ledger and
anchor text, so a fast row does not name a ratio nobody can read.

This still does not make the written price obey the anchor. A model can say
that its task is smaller and write a lower number, and the code does not stop
it. Whether the three-minute feedback moves the written minutes toward the
row's clock has to be read from a new log, not from the story, which proves only
that the line reaches the row before it prices.

Cost: one more clause in the ledger and the first-request anchor when the tree has a history, still no gate and no extra round; rows whose clock stayed under a minute pay nothing for it.
