# 141. Why the side question is gone and the surface is two panes

Date: 2026-12-21

## Status

Accepted. Supersedes [14](0014-why-an-aside-is-not-a-queue-node.md).

## Context

The `/btw` aside was a second, ephemeral conversation held outside the queue.
It needed its own reader, its own surface state, its own focus rules and its own
key (`b`), and when it answered in the background it could take the caret from
the words the human was typing. The queue already has a durable place for a
question and a key that waits for the human (`s`); a second channel made the
screen harder to explain and the focus harder to trust. The surface also still
listed help for a "root" and "report" pair that no longer existed, and the
flattened queue kept helper methods (`scope`, `place_level`, `lifted`,
`depth_of`, `settled_children`, `preempt`, `Event::ChildSettled`) whose only
purpose had been the removed tree.

## Options considered

- **Keep `/btw` as a second channel.** It needed its own reader, state, focus
  rules and key, and could take the caret from a draft; rejected.
- **Turn `/btw` into an ordinary row only.** `s` already asks a durable question
  and waits for the human, so a second command adds nothing; rejected.
- **Remove the aside and the dead tree-era helpers, keep the surface to the
  queue and the report.** Chosen.


## Decision

1. The aside and `/btw` are removed. A question is a row (`s` asks it, answers
   a waiting one), and no background answer takes the caret from a draft.
2. The surface has two panes, the queue and the report. Help and the key table
   name those two and nothing else; the row and help are built from the same
   table.
3. Dead hierarchy helpers and the unused preempt event are removed. A row is
   assigned to a line with `assign_line`, and a row's end commits in that
   line's worktree.

## Consequences

- A question is a queued row with one history, one focus rule and no way to
  steal the caret from words being typed.
- Help and the legend describe exactly two panes and their real keys; the dead
  `scope`/`level`/`lifted`/`preempt` helpers no longer mislead maintainers.
- The queue's API is smaller: rows are assigned to lines with `assign_line`,
  and a settled row's work stays in its line's branch.

Cost: a quick side question now appears in the queue and its answer is part of the
directory's history rather than an ephemeral chat.
