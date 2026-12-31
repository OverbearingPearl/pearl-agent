# 241. Read a draft's split before it is committed and cut joins whole

Date: 2026-12-31

## Status

Accepted. Amends
[236](0236-ask-the-human-before-a-draft-is-split-or-a-row-is-dispatched.md):
the splitter no longer cuts a join at its bare punctuation, and the surface
says what a draft would split into before Enter, not only after it. Amended
by
[252](0252-ask-before-splitting-on-a-joining-word.md): a split whose boundary
is a joining word rather than a bare semicolon now asks first.

## Context

A human typing a Chinese draft reported three things: they had typed a Chinese
semicolon and, even after deleting it, the draft still split; the split was
wrong; and nothing on screen said a split was coming.

Reading the code and the log found two real faults behind that report:

- `first_separator` checked `;` / `；` before it checked the `；然后` and `；另外`
  joins, so the punctuation always won. `修 bug；然后深挖 windows` came out as
  `修 bug` and `然后深挖 windows`: the joining word landed at the head of the
  row that follows, which is precisely the "split the wrong way" the report
  described. The same order bug hit every Chinese join in the table.
- A mark the author is talking about was a boundary too: `grep -n 'foo;bar'`
  split inside the quotation and `` `let a = 1; let b = 2;` `` split inside the
  code span. The splitter guarded backticks and double quotes but not single
  quotes, and no case looked at what surrounded the mark.
- A split the author's own `；` made was acted on with no on-screen word at
  all: the card only appears for a shape-read split (ADR 236), and the draft
  hint said nothing about a split either, so the rows were in the queue before
  the human knew the draft had been read as several tasks.

The report's "even after I deleted it, it still split" was checked and is not
a deletion fault: the buffer drops the mark on every key style (`Plain`,
`Emacs`, `Vim`), at every caret position, and at least one test already held
that. What the human saw was the silent `；` split landing before they could
read the draft back.

## Options considered

- **Ask on every split, punctuation included.** Rejected again: ADR 236's log
  showed 165 of 177 splits are the author's own separator, and a card on each
  would be a modal every seventh Enter.
- **Drop semicolon splits entirely.** Rejected: they are 93% of the splits that
  happen and the author wrote them on purpose.
- **Match joins after the punctuation by peeking at what follows.** Rejected:
  the join table already names the joining word; ordering the table before the
  bare mark is the whole fix.
- **Keep the surface silent until Enter and let the card name the rows.**
  Rejected: a punctuation split has no card, so the only place the reading can
  be seen before it is acted on is the draft's own hint.
- **Cut joins whole, leave quoted and token marks alone, and name a draft's
  rows in its hint.** Chosen: the splitter reads what the author typed without
  cutting a word, and the surface says `N rows -- ⏎ splits` (the author's own
  separator) or `N rows -- ⏎ asks first` (a shape-read split) while the draft
  is still being typed.

## Decision

`first_separator` matches the join table before the bare `;` / `；` it starts
with, and skips a single-quoted span the way it already skipped backticks and
double quotes. An ASCII `;` glued to ASCII word characters on both sides
(`a;b`, `src/a;b`) is a character of one token and splits nothing; `；` still
splits wherever it stands, because Chinese is written without spaces.

`App::draft_hint` reads `pearl_core::split_draft` for a task draft with no
staged pictures and, when it would make more than one row, says how many and
whether Enter acts on it (`⏎ splits`) or asks first (`⏎ asks first`). The
hint is the only place the split is named before Enter; the card is unchanged.

## Consequences

A draft joined with `；然后` or `；另外` is cut without the joining word at the
head of a child, and a semicolon inside a quotation or a token no longer opens
a row. A human sees the row count before Enter, so a split can be taken back
with an edit rather than discovered in the queue.

Cost: the hint reads the draft on every drawn frame. The splitter walks the
text once and allocates only when it splits, and the hint is what the draft
row already computes per frame; no model round is added. `；` between two
Chinese characters still splits, so a draft that talks about the mark itself
(`把这个；号换成，号`) is still read as two rows and is taken back with Esc.
