# 131. Why a next block has to name its gap, and why each move wears a kind

Date: 2026-12-21

## Status

Accepted. Amends
[129](0129-why-the-round-limit-opens-the-row-the-answer-named-and-why-pearl-s-own-rows-are-drawn-dim.md).
Amended by [164](0164-keep-the-first-move-of-a-repeated-kind-instead-of-refusing-the-whole-block.md)
on what a repeated kind costs.
Reads on from [62](0062-why-a-move-is-offered-and-not-sent.md), whose hold that a
move is offered and not sent this decision keeps.

## Context

A `next` block was a list of up to three sentences and nothing more. The ground
asked the model not to write one on a finished row, and that was the whole of
the guarantee: `split` took any block whose fence closed, `moves.first()` at
`ROUND_HARD` turned the first line into a new row that spent money, and nothing
in the harness knew whether the message had been answered. A model that wanted
to be helpful had every reason to pad the block and none to leave it out.

Three lines drawn alike were the other half of it. The key number sat beside the
sentence with nothing between them, so an offer that writes the tree, one that
runs a command and one that reads a file looked like three shades of the same
thing, and the human had to open a move to find out what pressing it would cost.

## Options considered

- Keep the ground's wording and trust it: no machinery, and no guarantee -- the
  one thing asked of this is that a padded block cannot become a row.
- Filter in the harness on facts it has, such as "no paths changed but moves
  were offered": those facts cannot tell a row that finished from the ordinary
  case ADR 62 exists to keep, where the model read a file and the move it names
  is the fix. Such a rule would kill the useful half first.
- Ask the model to state the gap before offering anything, and make the reading
  refuse a block that cannot state one. The check stays where the harness can
  see it -- the block's own first line -- so no fact about the row has to be
  guessed at, and a completed row has nothing to write there.

## Decision

A block opens with `left:` and one sentence naming what the message asked for
that the answer did not do. `split` returns the answer untouched and an empty
offer unless that first line is there and says something; the block's lines then
stay in the answer as words, where no key takes them. A block that named its gap
and no move is read as a gap and offers no key: the words are worth keeping even
when there is nothing to press.

Each move opens with one of four kinds and a colon -- `fix` writes the tree,
`check` runs a command, `read` looks, `commit` lands -- and the report draws the
kind in a column of its own between the key and the sentence. The list is
closed: a word before a colon that is not one of the four is part of the
sentence, and a move written without a kind leaves the column blank rather than
having a kind guessed for it. `M-1`..`M-3` still put the sentence, not the word
`fix:`, in the draft, because the draft is what the human sends.

No two moves in one block wear the same kind: two offers of one kind ask the
human to pick between two lines drawn alike, so a block that repeats a kind is
no offer either, and its lines stay in the answer as words.

The hard-limit continuation opens a row from an offer, which now means from a
block that named its gap. ADR 129's reasoning is unchanged; what changed is
that its mechanism can no longer read a padded block as an instruction.

## Consequences

- The ground's request is short and is now backed by the reading: a padded block
  is prose, and PEARL opens no row from it.
- Two more things for a model to get right in a block. A model that drops the
  `left:` line loses its keys entirely, so the ground has to say so plainly,
  which it now does.
- A row that wrote a block without a gap looks like an answer with a code block
  at the end. That is the intended cost: the words are still readable, and no
  key and no round is spent on them.

Cost: the model writes two more things than before -- a `left:` line it has to
mean, and one of four kinds before each move -- and a block that forgets either
loses its keys, so the human reads a code block where a run of keys used to be.
