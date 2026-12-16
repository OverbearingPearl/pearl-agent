# 91. Why the next row gets a price anchor

Date: 2026-12-12

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

A row writes its own price in the first message, before it has read anything.
The ledger put the last few rows' promises beside their bills and the quotient
between them, but the 51 priced rows in `pearl-log.jsonl` kept naming a median
of four rounds and 45k tokens while their work ran 9.5 rounds and billed a
median of 164.5k prompt tokens. The correlation between the promised and the
actual round count was 0.19. Reading the misses did not change the next price.

Two details of the accounting made the ledger hard to use. A plan's token
figure was written near one request's weight, while `cost.up` is every request
re-sent summed over the row: the row total divided by the product of promised
tokens and actual rounds came out at 1.04. The token miss was the round miss
in another unit. And a quotient says how far a row ran over without naming a
number the next row can write.

## Options considered

- **Compute the plan in code from the title.** A model that has not read the
  tree cannot be replaced by a lookup table keyed on words. The estimate
  would look exact and be wrong in the same blind way.
- **Wait for a read round before asking for a price.** That changes the
  protocol and bills every row a round of exploration before it starts. The
  promise is recorded, not a gate; a gate by another name is still a gate.
- **Gate the row when it passes its price.** A refused row stops doing work
  the human asked for because a guess was low. The recorded-not-obeyed rule
  exists to keep that from happening.
- **Put the price the last rows actually paid into the first request, with
  the multiplier their misses imply.** The model still writes the number and
  can depart from it by saying why, but it no longer starts from nothing.

## Decision

`facts::price_anchor` reads the last settled rows that spent a round, whether
or not they named a price, and names their median rounds, tokens per round and
whole-row tokens. A row that never priced has a bill like any other; calling
the last two priced rows "the last two rows" would have been a lie in a log
where 86 of 137 rows wrote no plan. The factor by which prices under-ran the
work is still computed from the rows that did name a price, since an unpriced
row has no miss to divide.

The anchor goes into the first request only, beside the ledger, which keeps
its own rule of comparing only priced rows. The ground says that tokens are
the whole row's bill, that each round re-sends the conversation, and to start
from the anchor unless the task is plainly different.

Medians are used on purpose. One row that ran 52 rounds is a story about that
row, not the price of the next one.

## Consequences

A row that promises two rounds and runs six now leaves the next row an anchor
of six rounds, six thousand tokens a round and 36k tokens in all, instead of
another guess near two rounds. The anchor is a starting point, not a
correction applied by code. A task that is genuinely smaller can price itself
below it by saying why. Whether the written prices move toward the anchor in
ordinary use is not proved by the story, which proves only that the anchor
reaches the row that has to price itself.

Cost: the first request carries roughly one extra sentence; later rounds
carry none, because the fact is rebuilt from the row and never stored in the
stream. The medians are computed from at most five rows on every first
round, which is cheap next to a request but is still work done for a guess.
