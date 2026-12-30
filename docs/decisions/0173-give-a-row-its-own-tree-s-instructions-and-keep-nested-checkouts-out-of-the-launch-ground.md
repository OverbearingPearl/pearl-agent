# 173. Give a row its own tree's instructions and keep nested checkouts out of the launch ground

Date: 2026-12-25

## Status

Accepted. Amends [157](0157-keep-commit-messages-and-instructions-off-hidden-model-calls-and-off-the-repeated-prompt.md)
and [124](0124-why-a-row-states-a-price-without-a-gate.md).

## Context

The runtime statement is paid on every request of every row. In the post-v0.16.0
log the System entry was 7,487 characters, and for a superproject launch it
carried three nested repositories' `AGENTS.md` files (`pearl-agent`,
`pearl-emacs`, `pearl-keys-playground`). Those words describe work in those
repositories, not work in the superproject, yet a row targeting the superproject
read them on every round. The walk in `pearl-instructions` descended into any
directory, so a nested git checkout -- a submodule or a linked worktree -- was
treated as a subdirectory of the launching tree.

The same statement also carried three sentences that prescribed how to work:
`Prefer read, search, edit and write over shell redirection`, `read takes paths
for several files at once`, and `Keep reasoning brief and do not restate code or
plans you already have`. They were paid on every round, duplicated the tool
descriptions, and did not stop the measured behavior: the log still held 57
repeated reads and 110 `sed -n` shell reads after v0.16.0, and runtime memory
for repeated reads (ADR 170) is what actually removed the extra bytes.

Stopping the walk at a nested checkout fixed the superproject leak but exposed
the other half: a row running on a submodule line checks out the submodule
itself, so it must still receive that submodule's contract. The System ground is
written once at the launch root and cannot name every possible row's tree.

## Options considered

- **Keep walking into nested checkouts.** The launch ground stays simple, but
  every superproject row pays for sibling repositories' contracts on every
  request and reads instructions for a tree it cannot write to; rejected.
- **Stop the walk and leave submodule rows without their own AGENTS.md.** This
  removes the cost but strips the submodule's actual contract from the only
  rows that work there; rejected.
- **Rewrite the System entry per row.** It breaks the stable system prefix and
  makes every row's first request a cache miss; rejected.
- **Stop the walk at nested checkouts and attach a row-local note when the row
  works in another tree.** Chosen. The launch prefix stays stable, a
  superproject row sees only the launch tree, and a submodule row gets its own
  contract once as a `Note` after its request.

## Decision

1. `pearl_instructions::walk` does not descend into a directory that holds a
   `.git` directory or file. A nested checkout is a tree of its own and speaks
   for itself, not for the launch root.
2. When a row's root differs from the launch root, the runner compares the
   row's tree instructions and tree skills with the launch root's. If they
   differ, it appends a `Note` after the row's request naming the row's tree
   and carrying only that tree's `AGENTS.md` words and `.agents/skills` names.
   `Note` replays as a user turn, is not spared by a fold, and folds away with
   the row's interior once the row settles, so later rows do not pay for it.
   A worktree of the same tree produces the same words as the launch root and
   therefore adds no note.
3. The runtime statement drops the three over-prescriptive sentences. It keeps
   the runtime contracts only: permission and refusal, the commit tool, image
   and surface behavior, the `plan` and `next` blocks, and the answer language
   and length.
4. The statement adds one runtime fact learned from the failure log: a
   superproject row cannot write into a submodule and should target the
   submodule's line first.

## Consequences

A superproject launch whose submodule trees carry instructions no longer pays
for them in the System prefix; the observed 7,487-character statement becomes
the launch tree's own words plus the short runtime body. A submodule row still
receives its own contract, once, in the row's own context instead of on the
shared prefix. The launch ground remains byte-stable for the life of the log,
so the provider prefix cache is not disturbed.

Deleting prompt rules does not remove the tool descriptions and runtime memory
that already enforce read/search/write selection and repeated reads; those act
at the tool and request layers whether or not the model is reminded every
round. A row in an unrelated tree with its own instructions now carries one
extra bounded note on its first request, clipped by the same instruction caps
and gone from later rows once the row folds.

Cost: one small disk walk per row whose root differs from the launch root, and
one extra note message on the first request of a row that works in a different
tree. The shared System prefix shrinks by every nested checkout's instruction
files and by the removed sentences, paid by every round of every row.
