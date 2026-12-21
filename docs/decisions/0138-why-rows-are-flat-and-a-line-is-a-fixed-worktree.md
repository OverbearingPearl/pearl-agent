# 138. Why rows are flat and a line is a fixed worktree

Date: 2026-12-21

## Status

Accepted. Supersedes [11](0011-why-the-view-is-single-focus-and-flat.md),
[81](0081-why-a-row-typed-into-a-line-waits-like-every-other-row.md) and
[132](0132-why-every-topic-owns-a-git-worktree.md).

## Context

The queue was a tree: root rows, topics, nested parts, promote/dissolve, levels
to narrow into, and a lifted "hand" that carried a row while it was edited. The
hierarchy was the largest source of state and of surprise: a row's place was
not a row, keys meant different things at different levels, and every edit had
to answer questions about parents, children and aims. Meanwhile the only real
concurrency boundary was git: the work that could run beside other work was
always a separate worktree and branch.

## Decision

1. The queue is a flat list of rows. A row has no parent, no children and no
   level; `Form::Topic`, narrowing, `Position::Into`/`Root`, `promote`,
   `dissolve`, `take`/`place` lifting and the held-hand mode are removed.
2. A **Line** is a first-class fixed work line: an id, a name, a repository
   root, a worktree path, a branch and a base commit. Every row belongs to one
   line (defaulting to the default line: the launch directory on its current
   branch). `Line` lives in `pearl-core`; `pearl-runner` claims a line while
   one of its rows runs, so rows on one line stay serial and different lines
   run in parallel.
3. A row's end commits its changes in its own line's worktree on that line's
   branch. A plain directory outside git still runs rows and makes no commit.
4. The list shows a line mark (`⑂ name`) only when more than one line exists;
   the report always names the focused row's line.
