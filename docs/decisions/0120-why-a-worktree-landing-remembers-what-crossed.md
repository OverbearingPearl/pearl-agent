# 120. Why a worktree landing remembers what crossed

Date: 2026-12-16

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

The worktree feature promised a second root a topic could land home as one
undo. The first landing worked, but the edges around it did not. A worktree
was cut from `HEAD`, so uncommitted trunk work was missing from the tree and
looked like a conflict on the first landing. A partial landing carried the
clean paths but left the base untouched, so editing one of those paths again
made the next landing call the trunk moved. A refused path opened a resolve
row at the launch root with no link back to the topic or its tree, and even a
resolved worktree could never cross because the trunk still differed from the
old base. A missing worktree or base returned an error through `step_task`,
which killed the serving runner and left the landing row running; a landing
could also run while the topic still had parts in flight. Finally, the TUI
said the landing row needed another key press even though the runner picks it
up on its own.

## Options considered

- **Leave landing as a single compare against the creation base.** Simple,
  but every partial landing and every resolved conflict has no next step,
  which is the opposite of a landing the human can finish.
- **Remove the worktree on any conflict.** Loses the work the conflict was
  about, and makes the resolve row pointless.
- **Advance the base only when the whole landing succeeds.** Keeps the
  original base for the next attempt, so the clean paths that already crossed
  stay conflicts for ever.
- **Advance the base for every path that has reached the trunk, and on a
  resolve row's settlement move its path's base to the trunk.** Chosen. The
  next landing sees only the paths still unresolved as conflicts.

## Decision

A new worktree is mirrored from the launch working tree after `git worktree
add`, so tracked edits, untracked files and deletions are in both the tree and
its base. The base records the tree after the mirror.

A landing records, in order, the paths that already match the trunk, the clean
paths it writes and records as one undo, and the paths it refuses. After a
successful write (and test gate) the base advances for the first two groups;
a failed suite still rolls the writes back and advances nothing. A resolve row
carries the topic marker in its steering, runs with the tools rooted in that
topic's worktree, and when it settles as Done its path's base moves to the
trunk's current bytes. The human's next landing then carries the resolved
worktree content instead of refusing it against the original base.

Landing waits for the write lane when a launch has one, refuses a topic with
unfinished parts in words instead of racing them, and catches mechanical
failures on the landing row: the row fails with the reason, the binding and
tree stay, and the runner keeps serving the next row. The TUI checks the same
unfinished work and tree health before queueing, and its notice no longer
asks for a key press the queued row does not need.

## Consequences

A partial landing is resumable, and a conflict has a path from resolve row to
a completed landing. A dirty trunk no longer surprises a fresh worktree, and
one missing tree no longer stops the launch.

Cost: a resolve row completes by advancing its path's base, so a model that
finishes the row without changing the path makes the next landing carry the
old worktree content; the resolve prompt therefore names the file and the
landing action. Mirroring a tree copies the working files once on entry, and a
topic with held or queued parts must settle or cancel them before it can land.
