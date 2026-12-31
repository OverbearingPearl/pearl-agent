# 249. Keep the question on the line while the answer is typed

Date: 2027-01-01

## Status

Accepted. Amends
[136](0136-why-undo-is-git-s-job-and-a-question-never-takes-the-line.md), whose
decision gave `offer_question` the line only while nothing was being typed.

## Context

A run that stops on `ask` leaves the row in `AwaitingInput` and the bottom row
carries `<row> asks: <question> (s answers)` (ADR 136). Press `s` to answer and
that sentence went away: `handle_normal_key` clears the notice as its first act
and `offer_question` returned at once whenever the mode was not `Mode::Normal`,
so the notice was never written again while the words were being typed.

What the human was left with is a row that says `answer: ` and nothing else.
The question itself is still on the queue row — shortened to one line, cut at
the glass — and on the report, one pane away. Someone answering a paragraph-long
question had to look away from the caret to reread it, and a question the row
shortens (`? which file should I…`) could not be read where it was asked at
all. The one moment the question matters most is the one moment it left.

Two smaller faults came with it. The hint said `(s answers)` while the answer
draft was already open, where `s` has nothing to open. And the notice named the
first waiting row the queue finds, which is not the row the draft was opened on
when two rows ask at once: the question over the caret could be another row's.

## Options considered

- **Leave the row and the report as the only place the question is read.**
  Rejected: that is the state the human is complaining about. The row is a
  summary cut at the glass and the report is not where the eye is while typing.
- **Move the question into the draft row itself (`answer: <question>` as text
  to delete).** Rejected: the words being typed would start with a question the
  human did not write, Enter would send it back as the answer, and `Esc` would
  have to know which part of the buffer was not theirs.
- **Open a second, read-only line and grow the prompt area by it.** Rejected:
  the layout already gives the notice a wrapped block sized to the window, and a
  second body with its own wrap and truncation is a second place a long question
  is cut.
- **Let `offer_question` carry the question of the row being answered while the
  answer draft is focused.** Chosen: the notice is already the line a question
  is written on, the draft row keeps its own single purpose, and nothing new is
  drawn.

## Decision

`offer_question` no longer returns at once for a focused draft. An open
`InputKind::Answer(id)` draft asks the line to carry that row's question for as
long as the caret is in it; every other draft — a new task, a note, a rewrite —
and a draft put down with `Tab` still leaves the line where it is. Pressing `s`
on a row whose question was put down with `Esc` does put that question back on
the line: the human is answering it now, and reading it is the point of the
line.

The row that question belongs to is the one the draft's `InputKind::Answer`
names, not the first waiting row the queue finds. `offer_question` reads it
through the same state test the queue uses (`AwaitingInput`), so a row that
settles while its answer is being typed drops its question off the line the
same way it always did.

With the draft open the line is written `<row> asks: <question>` and no key
hint follows: `s` has nothing left to open while the answer row is already
there. The `(s answers)` / `(s on its row answers)` hint is unchanged for every
other case.

## Consequences

The question is on the glass for the whole time the human is answering it,
wrapped and truncated exactly as it was before the first keystroke, and the row
named is always the row the words are going to. The notice above the draft row
takes the rows it already takes, so a long question on a short window leaves
fewer rows for the report while the answer is typed.

Cost: the notice is now written by two callers instead of one — the frame loop
and the focused answer draft — so `offer_question` carries a branch on the mode
and a test for the row it is answering.
