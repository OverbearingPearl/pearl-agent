# 236. Ask the human before a draft is split or a row is dispatched

Date: 2026-12-31

## Status

Accepted. Amends
[232](0232-split-a-typed-draft-into-the-rows-it-names.md): the splitter still
decides from the text, but a split it read off the draft's *shape* is shown to
the human before a row is placed. Amends
[201](0201-only-a-workline-is-never-a-dispatch-target.md): dispatch still
targets any baseline, but a launch with a surface asks first. Amended by
[238](0238-tell-a-fanned-out-child-which-line-it-owns.md): a child a dispatch
fanned onto another line reads a note naming its own line before its words.
Amended by
[241](0241-read-a-draft-s-split-before-it-is-committed-and-cut-joins-whole.md):
the splitter no longer cuts a join at its bare punctuation, and the surface says
what a draft would split into before Enter, not only after it.
Amended by
[244](0244-hold-the-row-on-a-dispatch-question-and-never-route-a-row-pearl-wrote.md):
the dispatch question now blocks the row it was asked on, a question never
outlives its row, and a row PEARL wrote is never routed by its own title.

## Context

Both splits were silent. `pearl_core::split_tasks` read a typed draft and the
surface placed one row per task with nothing on screen naming what it had
decided; the runner read a row's text and moved or fanned it onto other lines
before any round ran. The same reading was also the one the human could not
see until after it had happened:

- A draft of a question plus pasted evidence was split because every pasted
  line read as an instruction, and a 63-line paste became eight rows.
- A row written on the superproject line and mentioning a submodule in its
  body was moved off that line, which the log records as three separate
  complaints ("I wrote this on the rust superproject line, why was it
  dispatched to pearl-vim alone?").

Recording the real drafts showed why a question on *every* split would be the
wrong shape: of 1264 drafts, 177 split, and 165 of those were a single line the
author had joined with `；` or `然后` themselves. Asking there would be a card
every seventh Enter, most of them about punctuation the human had just typed
on purpose. The guess is the multi-line shape read: the list, the
"every line is a task" reading, the lead-in.

## Options considered

- **Ask on every split.** Rejected: 93% of the splits in the log are the
  author's own separators, where the question adds a keypress about a decision
  they already made in the text.
- **Never ask and keep the heuristics conservative.** Rejected: the log shows
  the conservative forms still misfire on pasted evidence, and a silent wrong
  split is only noticed after the rows have run and spent money.
- **One confirm card for both splits.** Rejected: the two are at different
  layers. A row split happens while the draft is still in hand in the surface,
  with nothing in the queue yet; a dispatch happens inside the runner, which
  has the row, its text and the repository scan.
- **Make the splitter ask the model.** Rejected (already, ADR 232): a round
  for a punctuation question, and the same text can answer differently on
  another day.
- **A confirmation only for the guessed shape, and only where a human can
  answer.** Chosen: the card appears for a shape-read split, the runner asks
  through the queue's own question channel when a surface is attached, and a
  launch with nobody at the keyboard keeps working as it did.

## Decision

**A split read off the draft's shape is confirmed; a separator the author
typed is not.** `pearl_core::split_draft` returns the rows and a `guessed`
flag: `true` when the boundary came from the draft's shape (one instruction per
line or list item, a marked list, a dropped lead-in), `false` when it came from
a separator in the text. `split_tasks` keeps its old signature and returns the
rows alone.

**The surface shows the rows before placing one.** When a drafted task
(`a`, `i` or the oneshot action) would split and the split is guessed, the
surface opens the split card instead of placing anything. The card lists the
rows in order, numbered and cut to the card's width with `…`, so a long task
cannot run past the glass. `Enter` places them; `Esc` (or `n`, or backing out
with `C-c`) places the draft whole as one row, on the line and in the place it
was typed for, with its oneshot readings kept. Nothing is in the queue while
the card stands, so a dismissed card costs no row and no round. A separator the
author typed still places rows immediately.

**A dispatch asks the human through the queue, not through the model.** The
runner has already computed the target lines when it asks, so the question
names them: `dispatch this row to 2 lines: line:tokenizer, line:parser?`
followed by what `y` and `n` mean. `Queue::ask_dispatch` stops the queued row
in `AwaitingInput` with the question on it and remembers that the question is a
dispatch one; `Queue::answer` routes such a row to `answer_dispatch`, which
records the reply on the row (`dispatch_reply`) and queues it again instead of
steering the words into a conversation that never started. The runner reads
the reply with `take_dispatch_reply` on the row's next turn: `y` (or `yes`,
`是`, `好`, `对`, `可以`) carries out the dispatch that turn, anything else
keeps the row on its own line, records `dispatch_declined` and never asks
again. A oneshot row still dispatches nothing, a dispatched row still never
re-routes, and a launch with no surface attached (the one-shot CLI task) has
nobody to answer and auto-dispatches as before.

## Consequences

The two silent decisions that misfired become visible and refusable at the
moment before anything is placed: the split card lists the rows, and the
dispatch question names the lines. A wrong guess costs one Escape instead of a
queue of rows and a moved piece of work.

A shape-read split takes one extra keypress per draft, by design; the guessed
shape is the one the log shows misfiring, so the card is where it lands. The
row a human refuses a dispatch on runs on its line and its work stays there.

Cost: the split card is one more `Pick` page and one more field on `App`
(`pending_split`), and the dispatch question reuses the queue's existing
question state rather than adding a new one -- `dispatch_asked` / `dispatch_reply`
/ `dispatch_declined` are three fields on `Node`. The question is asked once
per row: a row that was asked and answered does not ask again in the same
work. A runner without a surface never asks, so it keeps the old behaviour on
purpose: a background launch has no human to answer a question.
