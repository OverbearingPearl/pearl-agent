# 171. Keep the answer to a few sentences

Date: 2026-12-25

## Status

Accepted

## Context

ADR 168 gave the answer its language. It did not say how long the answer
might be, and a human using PEARL said the replies were long enough that they
did not want to read them line by line. The ground asks for brief reasoning
and names the `plan` and `next` blocks, so the harness already sees the
rounds; what the human reads was the one place where length had no rule. The
same person pointed at ASD-STE100, the simplified technical English of aircraft
manuals, as the way they want prompts written.

## Options considered

- **Name ASD-STE100 in the runtime statement.** A reader who knows the
  standard would shorten the answer to match it; a model that does not know it
  gains a name and no rule, and the ground pays the name on every row. The
  useful part of STE is not its name but its shape: one idea per sentence, say
  the condition, the action and the result, no adjectives standing in for a
  fact.
- **A budget the harness measures.** The harness cannot count what a sentence
  says, and a cap in characters turns a short answer with a path in it into a
  refused one.
- **One clause on the answer ending.** The ending already says what the reply
  is and who reads it, so the length rule belongs beside the language rule.
  Chosen.

## Decision

The answer ending adds: keep the reply to a few sentences, say what is now
true and what the human does next, and do not retell the rounds because the
surface already shows them. This is STE's shape written as one rule rather
than a citation: the answer states a fact and an action, and the steps stay
where they are drawn.

The ground does not name ASD-STE100. A tree that wants the standard's full
vocabulary rules can carry them in its `AGENTS.md`, which rides in the same
statement under the file it came from.

## Consequences

A finished row answers with what changed and what to do next, and the human
no longer reads a retelling of rounds that are on the surface. The runtime
statement gains one sentence; the estimate stays under its 900 budget
(`prefix-tests`).

Cost: a model that has real detail to hand over still compresses it, and a
detail that only lived in the prose is then lost -- the fix is to put it in a
file or a `next:` move, not to lengthen the reply. "A few sentences" is a
judgement the harness cannot check, so an answer that runs long is a report a
human makes, not a failure a test catches.
