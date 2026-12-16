# 83. Why a call written in words is not an answer

Date: 2026-12-04

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

A tool call reaches the loop in the wire's `tool_calls` field and nowhere else,
so nothing in the loop would ever run a call written in the text. That is the
half the design got right by construction. The other half was that the text
was still read as the answer: any round that carried no call settled the row
with whatever `content` held.

A provider can leak its own call syntax into `content`, and one did: the
fullwidth-pipe dump a chat template writes (`<｜｜DSML｜｜ invoke name="bash">`),
the `<|tool▁calls|>` of another, `antml:invoke` of a third. The wire carried no
call, so nothing ran and nothing changed, and the round's whole text was a call
that never happened. `step_task` settled it -- `Done` over a dump -- and the
human's report was tag soup with a `✓` beside it. The conversation afterwards
carried the dump to every later request of that row, so the model met its own
leak as if it were something it had said.

The loop already knew how to say a row was not working: `facts::sober` counts
rounds that changed nothing and tells the row. It counts rounds, not words, so
a row that writes markup has an answer by its measure. Nothing asked the one
question a report has to answer: is this something a person reads?

## Options considered

- Strip the markup out of the content and carry on. Silent repair, and it
  leaves the row believing it acted when it did not: the call in words was the
  model's attempt at the work, and deleting it turns a failed attempt into an
  empty round with no one told.
- Have `pearl-provider` sanitize the content. Every dialect would be the
  provider's problem, and the provider has no business deciding what is words:
  the leak is not a contract, it is a template's spill, and the same crate
  serves endpoints whose spill has not been seen yet.
- Fail the row at once. One leak is a hiccup a model corrects in one round,
  and failing it makes the human re-place work that was one sentence away from
  answering.
- Settle the row as `Done` with a note. That is a state over words nobody can
  read, which is the defect, said more politely.
- Treat the round as one that did not answer: log the words, tell the row that
  the call did not run, and let the next round answer -- bounded, because a
  model that writes it again and again is not leaking, it is not answering.

## Decision

A round whose words carry call markup, and whose wire carried no call, is not
the answer. The words go to the log, the row is told in one line that a tool
call written in words does not run and that the tool or a sentence is what it
has, and the loop goes on. Three such rounds in a row fail the row, and the
reason says so -- `the model answered in call markup, not words` -- so the
screen carries a sentence and a `✗` instead of a `✓` over a dump.

The test is on the spelling a template writes: two fullwidth pipes, a `<|` and
the `|>` that closes it, `antml:`, `invoke name=`, `parameter name=`,
`<function_calls`, `[TOOL_CALLS]`. A round that also carried a real call is a
round that acted, and its words are its own; only a round where nothing ran is
read for the fence.

## Consequences

A leak costs one round and a sentence, not a false `Done`, and a provider that
will not stop is a row the human reads about instead of a loop they pay for.
The dump stays in the log, so the round after it is corrected with the words it
said in front of it, and the model can see what it did wrong.

The guard is a list of spellings, so a dialect nobody has seen yet is a leak it
misses, and prose that quotes a marker -- an answer about tool-call syntax, say
-- can cost one round before the model says it again in words. Both are the
price of a cheap test; neither settles a row over a dump.

Cost: one extra round per leak, and a failure that is a guess after three.
