# 129. Why the round limit opens the row the answer named, and why PEARL's own rows are drawn dim

Date: 2026-12-20

## Status

Accepted. Amended by [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md).

## Context

A row stopped at the hard round limit (`ROUND_HARD`) and handed the human a
list of jobs: it had written the fix, not run it, and ended by naming the
next moves for someone else to start. The limit is the harness's own budget,
not the human's; a row that spends it owed a finished row, not a to-do note.

ADR 121 shortened the ground and dropped the drunk-reading path that ADR 67
had tied to automatic continuation, so `continue_after` -- which still exists
in `queue.rs`, and still places the new row beside the row it continues --
went from having no caller to having none at all. ADR 121's supersede list
still carries 67. The `next` block came back in `154c7a9`, but only as an
offer: `M-1..M-3` on the answer. What did not come back was the row that takes
the first move by itself.

What the truncation looks like is exactly what ADR 67 called reading drunk:
`facts.rs` appends `hard turn limit reached: answer now without tools`, the
runner sends no tools that round, and the model can only write. The shape is
the same; the name is not, and the ground no longer has the concept.

## Options considered

- Leave the offer as it is and let the human press `M-1`: no new machinery, and
  ADR 62's "offered, not sent" holds exactly. It also leaves the round limit's
  cost on the human's side of the ledger, every time.
- Continue on any answer that carries a `next` block: the offer becomes an
  instruction, and the next row's words become the model's instead of the
  human's -- undoes ADR 62 outright.
- Continue at the hard round limit only, and write what PEARL opened on the row
  itself so it cannot be mistaken for something the human typed. The row stays
  visible and cancellable, so the human keeps the veto at the level they
  already had it.
- Mark the origin with a glyph in the badge column: the badge column is read
  for states, and a second meaning in it costs the first.

## Decision

`runner.rs`'s `step_task`, when `base_rounds + rounds >= ROUND_HARD`, splits
the answer's `next` block; if it names a move, the runner calls
`queue.continue_after(id, first_move)` and completes the row with the block
removed. The first move is taken; the whole block goes with it, so the row
offers no key for what it has already handed over. No other row continues
itself: a row that ends normally and says it is unfinished still offers its
moves and waits.

`Node` gains `opened_after: Option<NodeId>` -- the row this one continues, or
none for a row the human typed. `continue_after` is the only writer, so the
field cannot say anything but what it is: a row the human did not type. It is
a field on the row and not a mark in the title, because the title is the
request the model reads and a mark there would be a word no one wrote.

The list paints the difference and nothing says it in words: a row with
`opened_after` is drawn dim, `style::dim()` over the whole row including its
badge; a row the human typed stays bright. A running, failed or awaiting-input
row keeps the weight its state gives it whatever opened it, and the cursor row
keeps its own, because work still going is news. Every human row is bright and
every PEARL row is quiet, which reads at a glance without a glyph losing its
first meaning.

## Consequences

A row that hits the limit no longer leaves a job with the human; the chain
continues until something changes the tree or a human stops it. The human's
veto is the row itself: it is in the list, it is visibly not the human's line,
and it can be taken, stopped or steered.

What it costs is cache and money. Each new row starts a fresh prefix, so the
90-odd percent cache hit a long row rides is lost at every handover, and the
row opened by a truncation is one whose own author was just told it could not
think clearly. The first move is that author's guess. The field also adds one
more `Option<NodeId>` to the snapshot shape; it is serde-defaulted, so logs
written before it read back as all-human rows, which is what they were.

ADR 67 stays superseded for its drunk trigger, which no longer exists; the
part of it now standing again is that a row that cannot go on opens the row
after it, and that is this record's decision, not 67's. ADR 62's "offered,
not sent" still holds and is narrowed here: the first move is sent only at
the hard limit, where the row cannot run it itself, and only with the row it
opens visible beside the row that ended.

Cost: rows multiply without a human saying yes, at the round limit only, and
each one pays a fresh prefix; the human reads the dim row to know the request
was PEARL's and not their own.
