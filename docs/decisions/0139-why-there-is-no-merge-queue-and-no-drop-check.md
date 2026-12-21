# 139. Why there is no merge queue, no resolve row and no drop check

Date: 2026-12-21

## Status

Accepted. Supersedes [89](0089-why-a-topic-is-a-work-line.md)
and [132](0132-why-every-topic-owns-a-git-worktree.md).

## Context

Pearl queued merges from a topic's worktree into the main line, ran them on the
idle root line, opened a resolve row at the root on conflict, synced the main
line into a topic before its row started, and checked a finished row's worktree
on `c drop` before removing it. Every one of those steps was a second version
control system with its own queue, its own failure states and its own keys.
Merge conflicts, rebases and worktree removal are git's job; a human reading
the repository already has git.

## Options considered

- **Keep the merge queue, resolve row and drop check.** They were a second
  version-control system with their own queue, failure states and keys;
  rejected.
- **Merge and sync quietly on the human's behalf.** Automatic rebases and
  conflict rows surprised the human and duplicated git's own conflict work;
  rejected.
- **Let a row end in a commit on its line and leave merges, rebases and
  worktree removal to plain git.** Chosen.


## Decision

1. `MergeRequest`, `merges`, `request_merge*`, `take_merge`, `requeue_merge`,
   `has_merges`, `finish_drop`, `clear_drop`, the runner's merge recovery, the
   resolve row and the merge/sync steps in `after_row` are removed.
2. `c` on a finished row only withdraws it from the list. No branch is deleted,
   no worktree is removed and nothing is merged; merging, rebasing and
   `git worktree remove` are plain git commands.
3. `pearl-tools::worktree` keeps only the facts and the commit: discover the
   repository, read the current branch/head and dirty paths, and
   `commit_worktree` (add all, refuse unmerged paths, commit). Creating or
   removing a worktree is the human's `git worktree`.

## Consequences

- The queue has no merge request, resolve row or drop check to recover or
  explain; `c drop` only takes a settled row off the list.
- `pearl-tools::worktree` keeps only discovery, branch/head/dirty facts and
  `commit_worktree`; creating or removing a worktree is the human's command.
- A line's branch keeps every commit even after its row is dropped, so nothing
  is lost when the list forgets a row.

Cost: landing a line is a human step with git; Pearl never merges or cleans up a
branch for them.
