# 168. Say in the ground which language the answer speaks

Date: 2026-12-25

## Status

Accepted. The clause this record put in the ground was dropped when the port
in [213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md)
rewrote the ground; the rule it states is restored, in another place and for
both row kinds, by
[242](0242-quote-the-person-s-own-words-so-a-row-answers-in-their-language.md).
The `next`-block half of the decision lives on in the block's own writer.

## Context

A human writes a task in their own language, and the model answered it in the
language of the prompt it was given -- English. Nothing in the runtime
statement said which language the reply should be in, so a Chinese question
came back answered in English, and an answer alternated between the two
depending on how the model read the request. The rest of the ground is
English, and the ground is what the model reads last before it answers.

## Options considered

- **Write the ground in each human's language.** The statement is the cached
  prefix; translating it per human would make the prefix unstable and the crate
  carry message tables it has no reason to own.
- **Let the human say it in `AGENTS.md`.** Works only for a tree that already
  has the words, and is not where a person looks for why the answer came back
  in the wrong language.
- **Name the rule once in the runtime statement.** One clause, no per-language
  table, the same bytes for every row. Chosen.

## Decision

The runtime statement's answer ending says the reply speaks the language the
human wrote in, while code, paths and tool arguments stay as they are. The
clause sits with the other ending rules, so the prefix stays byte-stable and no
tool description or prompt grows a language switch.

A Chinese task in the log translated more than its prose: the `next` block's
`left:` line and the move sentences came back in Chinese with the kinds spelled
`提交:` and `修复:` -- names `next::split` reads against a closed list, so the
block was prose and offered no key. The same clause now says the fence tag,
`left:` and the kinds stay as written while the sentences are translated:
translating the words a reader matches loses the offer, and the four kinds stay
one closed list rather than a table per language.

## Consequences

A Chinese, French or mixed task is answered in the language it was asked in,
and a file path or a shell command in that answer is still the literal text the
machine reads. The ground gains one sentence; the estimator stays under its
budget (`prefix-tests`).

Cost: a model that reads its own language from the tool results rather than the
task's words may still drift, since the rule names the language of the human's
writing and the harness cannot check what language an answer was written in.
Keeping the kinds untranslated is one more thing the model has to hold apart
from the prose it is asked to translate; a model that localises the whole block
still loses the offer, and the block's lines then read as words.
