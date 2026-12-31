# 238. Tell a fanned-out child which line it owns

Date: 2026-12-31

## Status

Accepted. Amends
[213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md),
[214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md)
and [236](0236-ask-the-human-before-a-draft-is-split-or-a-row-is-dispatched.md):
a new note the model reads is added to the prompt set, so the golden lock and
this record move with it.

## Context

A dispatch that fans a row onto several lines copies the row's text into every
child: `place_split_from` builds each child as `Request::task(title)` with the
parent's whole text. Every child therefore reads the *whole original draft*,
including the parts written for its siblings' repositories, and nothing in the
prompt says the text was copied or that another row owns the rest.

The log shows this misfiring rather than staying theoretical. Of 59 children in
21 fan-out batches, 23 (39%) hit a write outside their own tree
(`path escapes the root`, `Operation not permitted`, sandbox refusals); one
answered that its sandbox rejected a write into a sibling repository, and
another cloned the repository into `/tmp` to commit and push there, leaving
`origin/main` diverged. Sibling rows also duplicated the same work: three
children edited the same `Cargo.toml` for the same rev bump and produced two
equivalent commits that did not know about each other. Nowhere in any row's
context did the words "copied", "other lines", or "only your part" appear, so
the model had no fact to act on -- it saw one draft and one tree and reasoned
correctly from a false premise.

The prompt must not move the shared cache prefix: ADR 216 keeps every row's
static head byte-identical, and a per-row line name in the static block would
break it. Nor may the row's `title` change: `canonical_work(title)` is what
`place_split_from` and `work_in_chain_on_line` use to recognise the same work
in a chain, and rewriting the title would make one draft's children
unrecognisable as the same work.

## Options considered

- **Rewrite each child's task text to only its own part.** Rejected: the
  splitter is a structural heuristic and cannot cut prose into sentences that
  belong to a line without dropping a shared constraint ("run `make lint` at
  the end"), and the text a human typed is not the surface's to edit.
- **Say "only do the part that concerns you".** Rejected: that is still an
  instruction to guess at ownership, and the log shows the guess goes wrong the
  other way -- work this tree cannot write is attempted rather than reported.
  The runner already knows which line this is, so it should say that.
- **Put the line name in the static prompt head.** Rejected (ADR 216): a
  per-row byte in the shared head breaks the cache prefix every row serves.
- **A `Note` entry before the row's own words, only on a cross-line child.**
  Chosen: it rides the existing `Role::Note` channel (replayed as a user
  message, shown by no surface view), so the line name is a per-row byte in
  the conversation rather than in the cached head.

## Decision

A row that a dispatch fanned onto another line carries one extra message before
its own words:

> This row owns line:{name}. The task text below is the whole original draft,
> copied to every line the draft names; the parts about other lines belong to
> their own rows. Do the work that belongs to this row's tree; if the draft
> asks for work this row cannot write, report it instead of trying. Constraints
> that apply to the whole draft still apply here.

**Only a cross-line child carries it.** The condition is `split_from.is_some()
&& dispatch_group.is_some()`: `place_split_from` sets the group only when the
child landed on a line other than the parent's, so a same-line split -- whose
child already holds only its own single task -- reads no note at all. A single
move (`dispatch_to_line`) rewrites no text and needs none either.

**It is a fact, not a filter.** The note states which line this row is, that
the draft was copied, and that the rest belongs to other rows; it does not ask
the model to decide what "concerns" it. The last sentence keeps a constraint
that applies to the whole draft from being dropped, which is the failure mode
an ownership filter would introduce. The words live in
`pearl_runner::prompts::split_child_note`, are locked by the golden file
`split-child-note.txt`, and are appended by the runner through
`Store::append(Role::Note, ...)` before the row's `User` entry.

The surface renders nothing new: `Role::Note` is not drawn by any `pearl-ui`
view, so the queue panel and report read exactly as before and no line row
grows longer.

## Consequences

A fanned-out child is told what is true about its own text: the draft is the
whole draft, its siblings own the other parts, and this row's tree is the one
to work in. A draft that asks for work outside this row's tree is reported
rather than attempted, which is the behaviour the log's `/tmp` clone and
diverged push did not have. A same-line split and a single move are unaffected
and keep reading only what the human typed.

Cost: one extra `User`-role message (a few dozen tokens) at the start of a
cross-line child's conversation, and one more golden file to update when the
prompt set changes. The note is per-row text, so it is sent on every request a
child makes; it is deliberately a `Note` entry rather than part of the static
head so the shared prefix stays byte-identical (ADR 216). The condition is
structural, so a child that a later change lands on its parent's own line does
not receive a note it does not need.
