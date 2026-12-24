# 137. Why there is no before-image ledger and no revert tool

Date: 2026-12-21

## Status

Accepted. Supersedes [28](0028-why-undo-replays-one-operation-instead-of-a-tree.md),
[32](0032-why-a-before-image-waits-on-disk.md),
[35](0035-why-an-unchanged-file-is-recognised-by-its-timestamp.md),
[49](0049-why-a-landing-is-computed-against-the-copy-the-child-was-given.md),
[61](0061-why-a-paused-child-keeps-its-copy-and-its-before-image.md) and
[66](0066-why-the-row-is-the-unit-of-undo.md). Completes
[136](0136-why-undo-is-git-s-job-and-a-question-never-takes-the-line.md).

## Context

Removing `z` and `Z` from the surface left the machinery behind them standing:
`pearl-tools` kept `Ops` (an in-memory ledger of every write and every command),
`SnapshotStore` (a content-addressed copy of every file before it changed),
`Baseline` (a full workspace walk on both sides of every shell command) and a
`revert` tool the model could call. The machinery was the largest part of the
hand layer: a tree walk per shell command, a copy per changed byte on disk, an
op record per write, and a second history of the workspace that disagreed with
git the moment either one moved. The human never pressed the undo keys that
drove it, and a line's worktree already commits every change, so `git restore`,
`git reset` and `git revert` answer the same question with history the human is
already reading.

## Options considered

- **Keep the ledger behind the model's `revert` tool.** It still paid a
  workspace walk per shell command, copied every changed byte and kept a second
  history that disagreed with git; rejected.
- **Replace the ledger with per-file snapshots only.** The copies and walks
  would shrink, but there would still be two histories and a bespoke recovery
  path beside git; rejected.
- **Delete the ledger and let a line's commit and plain git be the only
  history.** Chosen.


## Decision

1. `Ops`, `SnapshotStore`, `Baseline`, the `revert` tool, `ToolRegistry::take_back`,
   `Runner::take_back`, `Workspace::with_store`/`with_snapshots` and the
   `revert`/`revert_all` methods are removed. Undo is git's, on the line's
   worktree and branch.
2. A shell command no longer captures the tree on either side. Its output lands
   in a per-call ignored scratch file (the OS temp directory on Unix; a unique
   `.pearl-out-<pid>-<n>` in the workspace root on Windows) and is read back
   into the answer, then removed.
   After a command succeeds, the registry asks `git status --porcelain -z` which
   paths changed and records them for the row's task.
3. A write records its own path; a `commit` call records the paths of the commit
   it made and counts one commit. `paths_of`/`commits_of` answer per task, so a
   report for one row never picks up a later row's work.
4. The `commit` tool commits the whole of the line's worktree (`git add -A` plus
   `git commit`), because a worktree belongs to that line alone.
5. `f` in the surface reads the row's changed paths and commit count from the
   queue, which the runner filled from git.

## Consequences

- Every shell command loses two full workspace walks; memory and disk no longer
  grow with the number of commands or the size of untouched files.
- There is one history: git. A model that wrote over its own work gets back with
  `git restore`/`git reset`, the same way the human does.
- Tests for the ledger, baseline, revert and take-back stories are gone; the
  memory stories now only assert that a run holds no per-write copy.

Cost: a model that overwrites its own work must recover through git in the shell
rather than a dedicated tool, and old logs that mention `revert` no longer find
that tool.
