# 132. Why every topic owns a git worktree

Date: 2026-12-21

## Status

Accepted. Supersedes [90](0090-why-a-line-may-write-only-its-own-scratch.md)
and [130](0130-why-a-wait-on-the-write-lane-is-ended-by-the-human-and-not-by-a-clock.md),
and amends [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

Topics run as parallel work lines, but after ADR 121 all of them wrote one
shared tree. The harness then carried a write lane, a scratch-only policy, a
per-line wait message, a ledger check refusing a file another line wrote, a
path-scoped commit index, a carried-path warning, and a detached test tree --
all to keep two lines from stepping on one another in a tree that was never
meant to be shared. The cost was contention: a long build or a shell command
held every other topic out of the tree, and a conflict between two topics was
a refused edit instead of work that could be merged.

Git already has the isolation primitive: a worktree per topic with its own
branch and its own index. What was missing was a rule for the root line, for
keeping the worktrees in step with the user's branch, and for bringing work
back. A launch also had to be clear about which repository it belongs to: the
root may be a repository itself, a submodule whose repository lives outside
its tree, or a plain directory that only contains repositories, and none of
those may be mistaken for another.

## Options considered

- **Keep the write lane and harden it.** Every safety check above exists only
  to share one tree; keeping it leaves the contention and the code.
- **Let topics write copies and land by path.** ADR 49's landing duplicated
  every file and could not use git's own merge; a worktree shares the object
  store and lets git do the three-way merge.
- **Create worktrees lazily per row without sync or merge rules.** Two topics
  would silently diverge from the user's branch and their commits would never
  return.
- **Require the launch root to be a repository root and give every topic its
  own worktree, with automatic commit, sync, merge and LLM conflict rows.**
  Chosen. The shared-tree guards disappear; the only remaining rule is that a
  topic's branch and the main line keep meeting through git, with a resolve
  row when they conflict.

## Decision

Pearl requires its launch root to be a git repository's own top level. A plain
directory, even one containing repositories, and a subdirectory of another
repository are refused at startup. A submodule answers with its own top level,
so it is its own repository. Topic worktrees live under the repository's
common git directory (`pearl-worktrees/<topic-id>`), never in the working
tree, so `git status` and the `ci/` subtree's bootstrap and pull behavior see
nothing extra.

The root work line works in the launch directory on the user's current branch.
Every topic gets a worktree and a `pearl/topic/<id>` branch from that branch
before its first row enters `Running`; the binding lives on the topic node in
the queue snapshot.

Before a topic row opens, the runner reads the user's current branch commit
afresh and merges it into the topic's worktree when it moved. When the merge
conflicts, a resolve row is opened at the front of the topic and the original
row waits for it; the model resolves the files and the merge is committed when
that row settles. When a topic row ends -- answered, failed or stopped -- any
change in its worktree is committed whole on its branch and a merge is queued
for the main line. The main line takes the oldest queued merge whenever it has
no root row to run, and a merge conflict opens a resolve row at the root the
same way. Both directions are bounded; after repeated unresolved conflicts the
merge is aborted and the conflict paths are named on the topic.

Dropping a finished topic is a final check, not an immediate removal. The
surface asks whether the worktree is clean and whether its branch is already
in the user's current branch: if both hold, the topic leaves at once and its
worktree and branch are removed; if the worktree is dirty, `c` refuses and
names the uncommitted work; if the branch still has unmerged commits, the topic
stays on the list marked `merging to drop`, queues one last merge, and shows
that state on its row while `c` is no longer offered until the merge lands.
The runner removes the topic only after that merge succeeds and the final check
still passes; an aborted merge or a worktree that became dirty keeps the topic
and names why.

With each topic owning its tree there is no write lane, no scratch-only line,
no cross-line edit refusal, no path-scoped commit index, no carried-path
warning and no detached test tree. A topic row's tools run workspace-write in
its worktree; the default line's tools run workspace-write in the launch
directory. The model is told that topics commit and merge on their own.

## Consequences

Two topics write, commit and test at full speed in separate trees. A row's
work is never lost to a failure, and merges wait for the main line instead of
racing it. The shared-tree safety code and its stories are gone.

Cost: each topic keeps a worktree and a branch on disk until the human removes
them, launches outside a repository root now fail, and a merge or sync that
conflicts spends model rounds on a resolve row before the work can continue.
