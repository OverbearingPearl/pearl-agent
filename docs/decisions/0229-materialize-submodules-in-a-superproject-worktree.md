# 229. Materialize submodules in a superproject worktree

Date: 2026-12-30

## Status

Accepted. Complements [190](0190-dispatch-along-the-repository-hierarchy.md)
without changing line ownership.

## Context

A whole-family workflow is a normal task to place on a superproject workline:
update every family repository, publish releases and crates, and write the
release process down. `git worktree add` copies the superproject's files but
leaves every submodule directory empty. The row `7bf69e91` therefore found an
apparently empty family tree, spent many rounds inspecting other sessions and
the main checkout to understand the environment, and eventually worked in the
main checkout instead of its own line.

Each submodule still has its own baseline and its own dispatch targets. The
missing piece was only that a linked superproject worktree was not a complete
checkout of the family it records.

## Options considered

- **Tell the human not to put family tasks on a workline.** Rejected: the
  workflow is reasonable and the product should support it.
- **Clone or fetch every submodule over the network.** Rejected: slow, offline
  hostile, and unnecessary when the main checkout already holds the local
  submodule repositories and objects.
- **Keep working in the main checkout.** Rejected: it bypasses the line's
  worktree and leaves the line's branch meaningless.
- **Create local linked worktrees of the existing submodule repositories at
  the gitlink commits.** Chosen.

## Decision

- `pearl_git::submodule::materialize_worktree(repo, worktree)` reads the
  worktree's gitlinks and creates a detached linked worktree of each in-tree
  submodule from the main checkout's existing submodule repository, recursively.
  It uses no network and skips paths that escape the repository (`../...`) or
  whose main-checkout submodule was never initialized.
- `create_worktree` calls it after adding the superproject worktree. The runner
  also calls it when a row starts on an already existing worktree whose
  submodules are still empty, so lines created before this change are repaired
  on first use.
- `pearl_git::submodule::release_worktree(repo, worktree)` removes nested
  submodule worktrees before the superproject worktree is removed. It refuses
  a dirty submodule rather than discarding work, and recreates the empty
  gitlink directories after each removal so the superproject checkout stays
  clean for its own removal.
- Line ownership does not change: a superproject line still commits only its
  own paths; submodule work is shell/release-script work in the materialized
  tree or is routed to the submodule's own line.

## Consequences

- A superproject workline presents the same complete tree the main checkout
  does, so a family-wide task can inspect and run across every repository in
  its own worktree.
- The first row on a new line pays the local checkout cost; later rows see the
  submodule worktrees already in place and skip the work. Lines without
  submodules pay a single `git ls-files` check.
- Retiring a line removes its submodule worktrees as well as the superproject
  worktree; a dirty submodule keeps the line alive.

Cost: one local worktree checkout per in-tree submodule on first use, and a
recursive cleanup before a superproject worktree is reclaimed.
