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
