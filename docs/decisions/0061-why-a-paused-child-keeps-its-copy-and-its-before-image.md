# 61. Why a paused child keeps its copy and its before-image

Date: 2026-11-30

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

Architecture says a row that has spent its rounds stops where it stands in
`Paused`, says how many it spent, and `␣` gives it another stretch: the work up
to there is real, and failing it throws that away with a reason only the log can
read. A fan-out child was the one row that did not keep that promise. It spent
its rounds, the runner turned the limit into an error, and the row settled
`Failed` with a sentence that offered a key which does nothing on a failed row.
The human was left with a copy of the trunk under `.pearl-children/` and no
route back to it.

The reason the child failed was mechanical. Its work lands by diffing the copy
it was given against the copy as it now stands (ADR 49), and that before-image
lived only in the process that copied the trunk. A child resumed by a later
launch would have had nothing to diff against, and landing it would have
recorded the human's own edits as the child's work.

## Options considered

- **Fail the child and say the copy is on disk.** Honest about the sentence
  and useless to the person: a directory of half-finished work that nothing in
  the product can read, resume, or land.
- **Resume the child from the trunk as it stands.** The child was handed a tree
  and worked in it; resuming against a tree that has moved since makes every
  earlier file it read a different file, and the landing diff would call the
  human's edits the child's.
- **Persist the before-image beside the child's log.** The base is part of the
  child's record, written where the child's rounds are written, and read back
  when the row is given another stretch -- by this process or the next.

## Decision

A child that spends its rounds settles `Paused`, with the same sentence a
task's row gets and the `␣` key that really buys it another stretch. Its copy
and its log are kept. The before-image `spawn` took is written beside the log
as `parent-<child>.base.json`, so a resumed child -- after a restart as much as
in the same run -- lands against the tree it was given.

The runner routes a queued row with a parent that is not a topic to
`resume_child`, which reopens the child's log, reads its base, and runs it with
the child's own hands and copy. It appends one line saying this is a later
stretch instead of writing the ground sentence and title again, so the rounds
are one conversation with a seam rather than two conversations with the same
opening. A child that is still paused while its parent asks is reported to the
parent as paused, not as cancelled or absent.

Two rules follow from that, and both were found by opening the product again
rather than by reasoning about it.

A paused child is out of its parent's hands. `Tree::complete` used to settle a
parent only when every child had reached a terminal state, so a parent with one
paused child sat `Running` for as long as the person was away, and the answer it
had already written never became the row's. The parent now settles when every
child is settled or paused (`children_out_of_hand`), which is what the fan-in's
report already said; a topic keeps the stricter rule, so a line of work does not
go `Done` while one of its parts waits.

A reopened list holds every unsettled row, and the press that goes on from a
paused row is the word that lifts that hold. Without it the first `␣` after a
launch only released the row and nothing ran -- the row said "space gives it
another 64" and one press did nothing the person could see. The `Queued` branch
already worked this way; `Paused` now does too.

## Consequences

The sentence on the row is true for a child, and the work of a spent stretch is
not thrown away. A fan-out's disk cost is now a copy plus two files per child
for as long as the human leaves the row paused; that is the price of a pause
that can be resumed.

A settled child's sidecar is left in place after it lands, because the log is
kept and the before-image is what makes a landing checkable later.

A parent can finish while a child of its own is paused, so the answer it
settles on was written before that child's question was answered. The fan-in
line says so, and the child's own row is still there to go on from.

Cost: a paused child holds a whole copy of the trunk, and the log's shelf now
holds two files per child instead of one.