# 142. Why a line may write the main working tree it merges back into

Date: 2026-12-22

## Status

Accepted. Amends [138](0138-why-rows-are-flat-and-a-line-is-a-fixed-worktree.md)
and restores the merge half of
[132](0132-why-every-topic-owns-a-git-worktree.md) that
[139](0139-why-there-is-no-merge-queue-and-no-drop-check.md) dropped.

## Context

A line runs in its own linked worktree under `Policy::WorkspaceWrite`, and the
write root named only the tree, the repositories under it (a submodule's
`.git/modules/...`) and the scratch and cache roots. A linked worktree's
git directory is outside the tree, so a row could commit — but the merge back
into the branch the human has checked out writes the *main* working tree, which
is a sibling directory and named by none of those rules. The merge failed with
`unable to unlink old '…': Operation not permitted`, and the human had to run
`git merge pearl/pearl-agent-2` by hand, which is the manual step the queue was
built to remove.

## Options considered

- **Leave it and ask the human to merge.** This is the state after
  [139](0139-why-there-is-no-merge-queue-and-no-drop-check.md); rejected because
  the end of a line is a merge and a product that stops one command short of it
  has no automatic merging at all.
- **Run the merge outside the sandbox.** It would work, but it splits "what a
  row may write" into two answers that depend on which code path runs, and the
  policy is meant to be one sentence.
- **Name the main working tree of the same repository.** The first entry of
  `git worktree list --porcelain` is exactly that directory: the checkout the
  human has open and the branch a line merges back into. Chosen.

## Decision

1. `repositories_of` adds the main working tree of `root`'s repository — the
   first entry of `git worktree list --porcelain` — to the writable subpaths
   under `WorkspaceWrite`, on every platform. A plain checkout is its own main
   working tree and gains nothing, because the tree's own rule already covers
   it.
   The entry is resolved to the directory checked out there (`rev-parse
   --show-toplevel`), because for a submodule the first entry is the
   superproject's `.git/modules/...` repository and not the checkout a merge
   writes into.
2. Nothing else is widened: an unrelated checkout next door, a sibling clone, or
   any directory that is not the first worktree of this repository stays out of
   reach.
3. The rule is written where `repository_dirs` is written, so the story that
   lists repositories and the story that commits in a linked worktree's main
   tree read the same answer.

## Consequences

- `git merge --ff-only pearl/<line>` from inside a row's worktree lands without
  the human touching the checkout, which is what the merge queue relies on.
- A row can now write the human's working tree. This is a deliberate widening:
  the merge is the line's endpoint, and every other write a row makes still
  stays inside its own worktree.
- The macOS, Linux and Windows profiles all inherit the rule from
  `repository_dirs`, so no platform-specific branch was added.

Cost: the final merge is no longer a step the human performs, so its safety
rests on the queue's own checks (the line is idle, `attempts` is bounded, a
conflict aborts rather than half-lands).
