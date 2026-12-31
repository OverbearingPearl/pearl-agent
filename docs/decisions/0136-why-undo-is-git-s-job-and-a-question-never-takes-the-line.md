# 136. Why undo is git's job and a question never takes the line

Date: 2026-12-21

## Status

Accepted. Supersedes [66](0066-why-the-row-is-the-unit-of-undo.md) and the key
bindings in [71](0071-why-the-key-that-moves-a-row-also-stops-it.md) and
[72](0072-why-a-move-gives-the-run-back.md) that named `z` and `Z`. Amends
[28](0028-why-undo-replays-one-operation-instead-of-a-tree.md). Amended by
[250](0250-keep-the-question-on-the-line-while-the-answer-is-typed.md): a
question stays on the line while the answer to it is being typed, and names the
row being answered.

## Context

The surface had two undo keys: `z` replayed a row's before-images from a
content-addressed ledger, and `Z` put the last moved row back from a saved
place. Neither was pressed in real use -- the usage counters showed the named
undo keys among those never pressed -- while both kept large subsystems alive:
a copy of every written byte on disk, a move-restore slot in the tree, and
legend entries on a row already too narrow to hold its keys. A finished line is
a git commit, and git already keeps the history the human reverts with.

In the same surface, a task stopping to ask a question moved the cursor to the
row and replaced whatever was being typed with an answer line. A question
arriving in the background could take the keyboard from a draft mid-sentence.
Full-width punctuation from an input method (`！`, `？`, `：`, `／`, `　`) reached
no binding in normal mode, so a Chinese keyboard made `!` look broken, while the
docs claimed the surface must simply refuse full-width input.

## Options considered

- **Keep `z`/`Z` for compatibility.** They cost a ledger, a restore slot and
  two legend rows for keys nobody pressed, and their model of history conflicts
  with a line that ends in a commit.
- **Normalize every key, including a focused draft, to ASCII.** This would
  corrupt Chinese text typed in a draft.
- **Remove the undo keys and their plumbing; keep the model's own `revert`
  tool and the path ledger `f` reads; read full-width punctuation as commands
  only when no draft is focused; make a question news, not a modal.** Chosen.

## Decision

There is no undo key. `z` and `Z` are gone from the key table, the help screen,
the legend, the status row and the surface's bridges; `Queue::undo_move`,
`can_undo_move`, the `moved` restore slot, `QueueError::NothingToPutBack`,
`Queue::standing`, `standing_snapshot` and `watched_snapshot` are deleted.
Reverting a line, a landing or its files is git (`reset`, `revert`, `restore`).

`c` on a finished row with a worktree never queues a merge. It refuses a dirty
worktree or a branch whose commits are not in the main line and tells the human
to settle it with git; a clean, merged worktree is removed only after a second
`c`, because its branch is deleted with it.

`offer_question` never changes the cursor or the input mode. It writes one
notice ("<row> asks: <question> (s answers)") and leaves the keyboard where it
was; a declined question is not offered again.

When no draft is focused, a full-width ASCII variant (`U+FF01..U+FF5E`) is read
as its ASCII key and the ideographic space as the space bar. A focused draft is
never normalized, so full-width punctuation stays text in a sentence.

`!` has one meaning everywhere: resume every stopped row -- paused rows and
waiting questions -- and lift the launch hold from unfinished rows; running rows
and never-started `⋄` rows are left alone.

## Consequences

The surface has fewer keys and no second history to keep in step with git, and
the tree loses a field, an error, three snapshot methods and their tests.
Questions no longer interrupt reading or typing. A full-width IME keyboard can
drive the surface, and draft text is untouched.

Cost: a human who learned `z` or `Z` must unlearn them; the help screen names
git as the way back rather than a key.
