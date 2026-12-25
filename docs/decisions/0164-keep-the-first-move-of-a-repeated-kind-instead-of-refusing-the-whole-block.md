# 164. Keep the first move of a repeated kind instead of refusing the whole block

Date: 2026-12-25

## Status

Accepted. Amends
[131](0131-why-a-next-block-names-its-gap-and-each-move-wears-a-kind.md).

## Context

ADR 131 refused a block outright when two of its moves wore the same kind, and
kept its lines in the answer as words. The reading was one veto over the whole
block: one repeated kind and three keys became a code block nobody can press.

A real answer showed what that costs. A model wrote a `next` block with four
moves -- `check: write the story`, `check: run lint and test`, `commit: land
it` -- and the two `check:` lines were the one fault. The human lost the
`commit:` key and the gap line too, and nothing in the report said why: the
answer simply ended in a fenced block, which reads as a model that did not
offer anything.

The ground asked for this in one parenthetical -- "no two of one kind" -- and it
is the rule most easily forgotten, because two moves of one kind look natural
("write the test, then run it") and the model has no feedback that they were
refused.

## Options considered

- Keep the whole-block veto. Rejected: the cost of one repeated kind is the
  human's three keys and the report's silence about why, which is far more than
  the fault.
- Drop the rule and draw two `check:` lines side by side. Rejected: two lines
  drawn alike ask the human to pick between two offers without saying how they
  differ, which is the ADR 131 reason the rule exists at all.
- Read the kind of a move, keep the first move of each kind, drop the repeats.
  Chosen: the fault is contained to the line that carries it, the remaining
  moves keep their keys, and the block as a whole stays offerable.
- Number the kinds so a repeat cannot happen, or rename the second `check:` to
  `fix:`. Rejected: the harness would be guessing what the model meant to cost
  the human.

## Decision

`next::split` keeps the first move of each kind in the order the model put
them and drops any later move wearing a kind already kept. A move written
without a kind is not deduplicated -- it has no kind to repeat -- and is kept
as written. The cap of three moves applies after the repeats are dropped, so a
block that wrote four lines with one repeat still offers three keys.

The `left:` requirement is unchanged: a block that cannot name its gap is still
no offer at all, and its lines stay in the answer as words.

The ground's wording says the rule plainly rather than in a parenthetical:
each move is prefixed with one of the four kinds, one per kind, no kind twice.

## Consequences

- One repeated kind costs the human the repeated line, not the whole block: the
  other moves still have keys and the gap line still names the work.
- A block with a repeat no longer reads as prose code block, so a model that
  forgot the rule is not silently ignored.
- The report shows fewer keys than the model wrote lines, with no claim that
  a line was dropped; the human can read the answer's own prose for the rest.

Cost: a block that repeats a kind now offers a subset of what the model wrote
instead of refusing it outright, so the surface can show a key set the model did
not exactly intend; the repeat is invisible unless the answer's prose is read.
