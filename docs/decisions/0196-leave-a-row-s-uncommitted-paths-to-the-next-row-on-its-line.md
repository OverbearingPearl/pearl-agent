# 196. Leave a row's uncommitted paths to the next row on its line

Date: 2026-12-28

## Status

Accepted. Extends [151](0151-trust-a-row-s-own-commit-when-settling.md).

## Context

`after_row` reported `git: N changed path(s) left uncommitted on <branch>`
and did nothing else. The next row on the same line ran over the dirty
checkout, stacked its own changes on top of the previous row's, and could
commit both under one message -- or lose track of which change belonged to
which row. On a shared log a row that changed a file and finished without
committing left the next row to guess.

The dirty paths are a fact the row already computed at settlement. Recording
them on the row and blocking the next same-line row until a commit row lands
them keeps the work visible and the line honest without Pearl committing on
its own or inventing a message.

## Options considered

- **Keep only the notice.** Leaves the checkout dirty under the next row and
  gives that row no signal. Rejected.
- **Block the line forever until a human commits.** Deadlocks an unattended
  line and puts a git chore on the human. Rejected.
- **Record the uncommitted paths on the row, block the next same-line row,
  and leave the commit to a Pearl-opened commit row.** Chosen: the runner's
  next-row selection opens a resolve row ahead of the blocked row; the commit
  row adopts exactly those paths for the commit tool, and the parked row runs
  after it. A commit row is never blocked again, so a model that does not
  commit cannot make Pearl open commit rows without end.

## Decision

`Node` gains `uncommitted: Vec<String>` (capped like `changed_paths`) and
`commit_of: Option<NodeId>`. `after_row` records the dirty paths through
`Queue::uncommitted_to` and says they are left for the next row on the line to
commit. When `step_from` chooses a row, `Queue::blocking_uncommitted` returns
the nearest earlier row on the same line when it has uncommitted paths and
neither row is already a commit row; the runner opens a resolve row before the
chosen row with the path list in its title, sets `commit_of`, notices on the
blocked row, and runs the commit row in that step. `ToolRegistry::adopt_paths`
seeds the commit row's own path ledger with the blocked row's paths so the
commit tool commits exactly them. When the commit row settles, `after_row`
clears the blocker's recorded paths only when git no longer reports any of
them dirty.

## Consequences

The next row on a line never starts its own work over the previous row's
uncommitted changes: a commit row runs first, commits them through the commit
tool, and the original row resumes. A line with no next row keeps the dirty
paths recorded on its last row for the human or a later row.

Cost: one Pearl-opened model row per row that leaves changes uncommitted; the
commit row spends a round to write a message. If it fails or leaves paths
dirty, the leftover stays recorded on the original row and the next row is not
blocked again, so the loop stays bounded.
