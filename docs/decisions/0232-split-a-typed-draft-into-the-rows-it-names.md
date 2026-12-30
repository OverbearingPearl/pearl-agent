# 232. Split a typed draft into the rows it names

Date: 2026-12-30

## Status

Accepted. Amended by
[236](0236-ask-the-human-before-a-draft-is-split-or-a-row-is-dispatched.md): a
split read off the draft's shape is shown to the human before a row is placed,
and only a separator the author typed is acted on directly.

## Context

A human can type two or three unrelated requests in one draft. A row is one
context, one budget and one answer, so bundling them lets the longest topic
inflate every later round. In the 182-round `deepseek-flash` row on 2026-12-30,
a oneshot bug fix and a Windows audit shared one row; the first half burned 82
rounds before the first edit.

The runner already auto-dispatches a row whose text names several repositories
(ADR 201), but that reads repository names, not topics. Two subjects in one
repository stayed one row. The user asked for clear multi-task drafts to be
split directly, without a confirmation or a model round deciding whether to
split.

## Options considered

- **Ask the model to classify every typed draft.** Rejected: it adds a round
  and latency to ordinary tasks, and the same text can be split differently on
  another day.
- **Propose a split and wait for the human.** Rejected: the user asked for the
  split to happen directly, and a modal on every multiline draft is noise.
- **Create one workline per topic.** Rejected: a workline is a branch and
  worktree, with a merge later. Most multi-topic drafts do not need a branch
  each, and read-only work never needs one.
- **Read the structure the author already wrote and place one row per task on
  the same line.** Chosen: no model call, no confirmation, no branch.

## Decision

`pearl_core::split_tasks` breaks a draft on boundaries already visible in its
text: one non-empty line per task, bullet/numbered list markers, semicolons,
and explicit Chinese/English "then/also" joins after punctuation. A short
lead-in ending in a colon before a marked list is dropped. A piece that carries
no word -- a separator or bare marker left at the draft's edge or between two
separators -- is dropped rather than made a row of its own. Fenced code blocks
and wrapped paragraphs without those boundaries stay one row, and at most
eight rows come from one draft.

The decision reads the draft as it stands at Enter and keeps no state between
keystrokes: a separator typed and then deleted is not in the text sent, so the
draft names one task and lands as one row.

The surface applies the split when a human places a new task (`a`, `i` or the
oneshot action), not to steering, answers or redirects. Children keep their
written order, land on the line the draft named, and inherit the oneshot
readings when the draft was a oneshot one. Staged pictures keep the draft in
one row because the pixels cannot be divided. Reading the structure costs
nothing and never spends a model round; existing repository dispatch still
runs on each child when its text names another line.

## Consequences

A draft that plainly asks for two things becomes two rows on the same line:
each has its own context, ceiling and answer, and rows still run in order.
A oneshot draft with several tasks becomes several oneshot rows.

Cost: the splitter is a heuristic, not understanding, so unusual prose can be
split at a boundary the author meant as one task; the human can merge or delete
the children, and conservative checks keep code fences and wrapped prose
together. No workline is created, so no extra branch or merge is paid.
