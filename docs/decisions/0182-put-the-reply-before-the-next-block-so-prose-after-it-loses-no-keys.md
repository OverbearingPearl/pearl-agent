# 182. Put the reply before the next block so prose after it loses no keys

Date: 2026-12-26

## Status

Accepted

## Context

The ground named two things as the end of an answer: the ```next block came
first ("end with a ```next block"), and then the plain reply ("End with a
reply that calls no tool"). A model that kept both orders put the block in
the middle and the reply after it. `next::split` counts only a block with
nothing but blank lines after it as an offer -- a block followed by prose is
the model talking about moves -- so the answer's offer came back empty, the
three keys were never offered and the block stayed on screen as a code block
the human could not press. That rule is deliberate (ADR 131) and stays.

## Options considered

- **Let a block with prose after it still offer its keys.** It would read a
document that quotes the block, and a model that explains its moves, as an
offer; the sentence after the block could be the words the human needs and
would be cut off by `split`.
- **Say in the ground that nothing may follow the block.** The two rules still
read as two endings in the order they are written; the model has to work out
which wins.
- **Write the reply rule first, then the block as the last thing in the
answer, and say that prose after the block means no key is offered.** The
order of the sentences is the order of the answer, and the cost of getting
it wrong is stated where the model reaches it. Chosen.

## Decision

The answer ending opens with the reply: what the human reads, the human's
language, a few sentences, no retelling of the rounds. Then, when the row is
unfinished, the last thing in the answer is the ```next block -- `left:`, up to
three moves of four kinds, untranslated fence tag, `left:` and kinds. The
ground adds one clause: nothing follows the block but blank lines, because
prose after it means the answer is talking about moves rather than offering
them, and no key is offered. The reader in `pearl-core/src/next.rs` is
unchanged.

## Consequences

The model hears one order -- reply, then block -- and the cost of a trailing
sentence is named. An answer that still ends with prose reads as it stands:
its words are kept, and no key is offered on them. The runtime statement is
longer by one clause and stays inside the 900 budget (`prefix-tests`).

Cost: two more sentences in every row's system statement, and a model that
trails a sentence after the block still loses its keys -- the fix is the
wording, so a future model that ignores it needs a reader change and a new
ADR.
