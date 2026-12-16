# 49. Why a landing is computed against the copy the child was given

Date: 2026-11-29

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

A fan-out child works in its own copy of the workspace (ADR 15). The copy made
the children parallel; it also meant that nothing a child changed could reach
the trunk, so a writing child reported work the tree did not hold, and the
children were made read-only to keep the report honest. That removed the false
`Done` but left `subagent` usable only for reading, which is not the work the
tool promises.

ADR 48 says work is accepted by landing, not by review: the landing is the undo.
So the question is not whether a child's files should come back but how pearl
computes what the child changed, with no git in the loop — pearl works in any
directory, and a landing that needs a repository is a landing half the promises
cannot make.

## Options considered

A whole-tree baseline taken at spawn and restored on undo was the shape ADR 13
once used for shell; ADR 88 later made a shell undo per-path. It is also the
shape that erases the parent's later
writes when the sync point is acceptance rather than execution, which is exactly
why a shared tree cannot be reverted.

Diffing the copy against the trunk at settle is wrong in the other direction: the
copy holds the trunk as it was at spawn, so every file the parent touched while
the child ran would look changed or deleted by the child, and the landing would
put stale bytes over live ones.

Recording a fingerprint of each file in the copy at spawn and comparing at settle
costs one read of the tree per child and answers both questions at once: what the
child changed (differs from the base) and whether the trunk has moved on (differs
from the base). The bytes are read only at landing, and the before-images are the
bytes the trunk held, so the undo is an ordinary op.

Using git worktrees or `git diff` to compute the same thing was rejected for the
same reason worktrees were deferred: not every directory is a repository, and a
landing that vanishes with `.git` is not the landing ADR 48 promised.

## Decision

A spawn records the fingerprint of every file in the copy it handed the child,
with the same walk and skips as a baseline (`Baseline::images_of`). When the
child settles, the runner diffs the copy against that manifest: a path whose
fingerprint differs, a path that is new, and a path that disappeared are the
child's changes. Before any of them is written, the trunk must still match the
base for that path — a file the parent changed meanwhile, or a path the parent
created, refuses the landing whole, names the path, and leaves the trunk
untouched. Nothing is merged and nothing is overwritten.

The landing is one entry in the ops ledger (`Entry::Landing`), carrying every
path's before-image and after-fingerprint, so one undo puts all of them back and
a later edit of one of the paths refuses the undo whole rather than restoring
half a landing. A child with the parent's policy has the parent's hands; the copy
is what keeps two children from colliding, not a read-only rule.

## Consequences

The child's report and the tree now agree: what the tool says it changed is what
one `z` takes back. A conflicting landing is visible as a note on the child and
the parent's report still carries the answer the child gave, so a refused landing
is not a failed task. Deletions and created directories land like writes.

The copy stays on disk after the landing; the undo does not need it, and removing
it is a cleanup problem rather than part of the promise.

Cost: every spawn reads the tree twice (once to copy, once to fingerprint), and a
landing refuses rather than merges, so two children editing one file is a question
for the human, not a merge pearl performs. That is the right refusal for now, but
it means delegation is parallel only where the work is separable by file.