# 234. Clip a working round's line beside its bill and frame its progress sentence

Date: 2026-12-30

## Status

Accepted

## Context

A round's line in the report wrapped its note under itself however long the
note was: `round 17  bash cargo nextest run -p pearl-runner -- --nocapture`
took three rows, and a forty-round row turned the report into a page of
wrapped commands, each with its readings stranded on the last row. The
readings are the thing the eye compares down the page, and wrapping pushed
them out of a column.

The progress sentence a normal row writes beside its tool calls (ADR 231) was
drawn dim, indented four cells, on its own row under the round's line. Dim is
the weight the surface gives furniture, and a model's own sentence about what
it is doing is not furniture: it was the quietest thing on the page, and
nothing said where one round's aside ended and the next round began.

## Options considered

- Keep wrapping every note and accept the ragged right of readings. Rejected:
  the readings are what the report is read for, and a wrapped line moves them
  row by row.
- Cut the note at a fixed glance width in the runner. Rejected in ADR 232's
  predecessor: the runner does not know the pane, and a narrow pane then shows
  a cut that a wide one could have shown whole.
- Cut the note at the pane width, with `…`, leaving the bill its own cells on
  the right: chosen, for a round that worked.
- Wrap the whole refusal of a failed round under itself: kept. A round's
  outcome is the news the human came for -- `✗ path escapes the root: …` --
  and cutting it with an ellipsis would hide the reason it failed.
- Frame the progress sentence in `├─` / `│` rule and close the last row with a
  stretch of rule to the pane's edge, in the report's normal ink: chosen.

## Decision

`lay_round` takes whether the round failed. A round that worked lays one row:
the lead, then `fit::head` of its note in the room the bill and the two-cell
gap leave, then the bill flush right. A pane with less than eight cells left
for the note beside the bill (`ROUND_NOTE_LEAST`) gives the note its own row
and closes the round with the readings flush right under it, because a head
cut below that is an ellipsis that names nothing. A failed round lays its
refusal out word by word under itself, whole, as before, with the bill closing
the last row or a row of its own.

`progress_lines` draws the sentence in `Style::default()` -- the report's
normal ink, not `style::dim()` -- opened by `  ├─ `, carried on by `  │  ` when
it wraps, and closed on its last row by ` ────` to the pane's edge in the rule
style.

## Consequences

A working round is one row, and the readings line up down the page. A note
longer than its room is cut with `…`; the whole command is still one `T` away
in the round detail's `call` block. The progress sentence reads as the model's
own words rather than as furniture, and the rules mark where each aside starts
and stops.

Cost: two branches in `lay_round` (a `broken` flag) and one floor
(`ROUND_NOTE_LEAST`) for a pane too narrow to hold a word beside the bill, and
`fit::head` in place of the wrap for a round that worked.
