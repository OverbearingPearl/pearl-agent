# 95. Why a topic can work in its own tree

Date: 2026-12-12

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

ADR 89 made a topic a work line. A topic's rows now run beside the default
line and beside other topics, but all lines still write one trunk. A line that
needs the tree waits for the write lane; two topics that touch the same file
cannot make progress together. The human asked for a way to put one topic in
a separate tree without changing how the queue is read.

`git worktree` supplies the separate tree, and ADR 64 already treats a linked
worktree's git pointer as part of its write root. Git itself is the cheap
part. The expensive assumption is that one launch has one root: the tools,
the undo ledger, the report and the recovery snapshot all read it from the
launch. Turning a topic into a second root has to say where each of those
lives, or the surface and the runner will disagree about which tree a row
worked in.

The merge is the other trap. `git merge` makes a commit and moves refs that
ADR 64 does not cover, so `z` could not take it back. It also blends two
versions of a file into bytes nobody promised, while the human reads a report
rather than a diff. Fan-out already solved the same problem for a child's
copy: ADR 49 lands changed paths one at a time against the base the child was
given, refuses a path the trunk moved on, and records one undo. Worktree
landing must be that mechanism, not a second one.

One question decides the rest: where do a worktree's writes go? If they join
the main ledger, a row in the worktree could change the trunk's undo history
while it is still isolated, and a landing would have two owners. If they stay
in their own ledger, `z` inside the worktree takes back only that tree's
writes, and the landing enters the main ledger once, as one op.

## Options considered

- **Use `w`/`W` for the switch.** Already bound to window cycling and the
  window picker in all three key maps. It would move the screen behind the
  human's hand. `o`/`O` are the free lowercase/uppercase pair and match the
  existing `z`/`Z` and `m`/`M` convention.
- **Create the worktree under `/tmp`.** Cheap and gone on a reboot, which is
  exactly when a human needs to find the work they left there. The main
  repository's `.git/pearl-worktrees/<topic-id>` is outside `git status`,
  inside the write root ADR 64 already covers, and survives with the repo.
- **Treat a worktree as a third topic form.** ADR 63 settled `✚` as the mark
  of a container. The work has the same form and lifecycle as any other
  topic; only its root differs. Keep `✚` and light a `⌁` beside it.
- **Merge with `git merge`.** Uncovered refs and a blended diff. Rejected.
- **Let the model report a merge without a landing.** The report would be a
  claim the machine did not check. Rejected for the same reason ADR 49
  refuses a review in place of an undo.
- **Share one ledger between the trunk and the worktree.** Convenient for
  the surface's `z`, wrong for isolation: an op would name a path in a tree
  the op did not write. Rejected.

## Decision

A topic may carry a worktree binding: the worktree's path, the repository it
came from, and the base the topic started against. The binding lives on the
node, so a queue snapshot carries it and `q` followed by a new launch finds
the same tree. At restore, a binding whose directory or repository identity
is gone is an error the human reads, not a binding Pearl silently drops.

`o` on a topic whose launch root is a git repository moves that topic into a
worktree under the repository's `.git/pearl-worktrees/<topic-id>`. Entering
pauses the topic's parts, binds the tree, and goes on from their saved frames,
so no round is sent twice. `O` queues one visible landing row for that topic;
the runner performs the landing and reports what it did. Entering an existing
binding is idempotent: it reuses the tree and its base rather than taking a
new one, so the second landing does not land the first one's work again.

A topic in a worktree has its own ops ledger and tool registry rooted at that
worktree. Its rows write there, `z` takes back writes there, and its path
reports name that tree. Landing compares the worktree against the base and
carries the paths that differ and whose trunk bytes still match the base.
Those clean paths cross into the trunk as one recorded op even when another
path moved there first. A moved path is never overwritten: it stays in the
worktree, is named in the report, and gets a bounded resolve row. The
worktree is removed and the binding cleared only when no path was refused.
Git builds and removes the tree; it never performs the landing.

The worktree line is a line like any other: its rows stay serial, and it does
not contend for the trunk's write lane because it is not writing the trunk.
Fan-out remains its own mechanism inside whichever tree the row stands in.

## Consequences

Two topics can now work in separate trees at the same time, each with a
report that names only its own paths. The surface marks a bound topic `✚⌁`
and the help names `o` and `O`. A human who exits and returns finds the
binding, or a sentence saying the tree is gone.

Cost: each bound topic adds a worktree and a base capture, and landing walks
the worktree's changed paths against the trunk. A landing larger than the
resolve-row limit leaves the remaining conflicts in the worktree, named in
the report, rather than filling the queue with rows. A topic whose worktree was
removed behind Pearl's back is unusable until the human clears the binding;
that refusal is deliberate, because guessing a new tree could lose work.
