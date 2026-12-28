# 210. Let a merge-commit row run the commit hand-off

Date: 2026-12-28

## Status

Accepted. Amends [196](0196-leave-a-row-s-uncommitted-paths-to-the-next-row-on-its-line.md)
and [208](0208-why-a-commit-row-opens-no-continuation.md).

## Context

When a non-fast-forward merge is staged but not committed, the merge row opens
a resolve row titled `Commit the merge of <branch>` and waits for Pearl's
commit tool to write the message (ADR 196). That row was a plain `resolve`
row, not a `commit_of` row, so the short commit hand added by ADR 196 and
extended by ADR 208 never reached it.

The log shows the cost: `7286bd7e` spent 25 rounds, 459,674 uplink tokens
(29.9k fresh, 429.8k cached), 36.8k output tokens and 4m38s writing one commit
message; `f3421f5a` 31 rounds and 427,147 uplink tokens; `4831f877` 21 rounds.
Each row opened a fresh conversation with no memory of the work, re-surveyed
the tree with `git status` / `git diff`, ran the test suite to convince itself
the merge was fine, and in aggressive flow would even auto-continue at its
ceiling like an ordinary task.

The row has exactly one tool call to make. Nothing about a merge commit needs a
task's budget or a task's effort.

## Options considered

- **Leave the merge-commit row on the ordinary budget.** The log says that is
  what burned 4m38s and 460k tokens for one `commit` call.
- **Commit the merge inside the runner without a model.** Rejected: Pearl does
  not invent a commit message and the repository's commit-msg hook must judge
  the one the model writes (ADR 196).
- **Mark the merge-commit resolve row as a commit hand-off.** Chosen: it runs
  the same short hand (2 soft / 4 hard), lowered effort, commit-only prompt and
  no-continuation rule as a commit row.

## Decision

`Node` gains `commit_only: bool` (false by default, not serialized when
false). `queue_merge_resolve` marks the resolve row when `what` is the commit:
`Queue::commit_only_to`. The runner treats `commit_of.is_some() ||
commit_only` as a commit hand-off (`is_commit_handoff`) wherever it treated
`commit_of.is_some()`: `round_budget` returns `(COMMIT_SOFT, COMMIT_HARD)`,
the effort is lowered, the status line says `this row only commits the staged
merge its title names: do not change files or run tests, do not re-survey the
tree; call the commit tool now or name what blocks it`, and the ceiling opens
no continuation. Conflicted merge resolve rows (`Resolve merge conflicts: …`)
are real work and keep the ordinary budget and continuation.

## Consequences

A merge that needs a commit message now settles in at most four rounds at
lowered effort instead of tens of rounds at launch effort, and the baseline
receives the merge sooner. The hook test pins `commit_only` and the round
count.

Cost: a merge-commit row the model cannot land in four rounds stops and names
its blocker rather than retrying on its own; the merge row opens another
resolve row on the next attempt as before.
