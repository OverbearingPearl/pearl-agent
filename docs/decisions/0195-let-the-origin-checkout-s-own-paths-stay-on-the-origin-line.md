# 195. Let the origin checkout's own paths stay on the origin line

Date: 2026-12-28

## Status

Accepted. Amends [190](0190-dispatch-along-the-repository-hierarchy.md).
Amended by [201](0201-only-a-workline-is-never-a-dispatch-target.md): the
origin-path rule still wins over routing now that dispatch is free in every
other direction.

## Context

Auto-dispatch routes a row by the submodule names in its text. A parent
release row says "run `./release_one.sh pearl-terminal 0.1.5` and then deliver
pearl-tui 0.14.5" -- the submodule names are arguments to a script that lives
in the parent repository. The scan saw several submodule names and fanned the
row out onto the submodule lines, where the script does not exist and the
superproject pointers are never committed. A title that edits
`crates_versions.py` at the parent root showed the same failure.

The words alone cannot tell an argument from a destination. The checkout can:
`./release_one.sh` and `crates_versions.py` exist in the origin repository's
root, outside every submodule, while a bare submodule name or a path under a
submodule belongs to that submodule.

## Options considered

- **Keep routing on names only and let the model move rows back.** The row
  that names the release command is the one that should have run it; moving
  it away costs a round and usually a second row. Rejected.
- **Require the title to say "parent" or "superproject".** A wording rule is
  a heuristic that drifts by language and phrasing, and a quiet title has no
  such word. Rejected.
- **Stop routing when a named token resolves to origin-owned work.** Chosen:
  scan the task text's path-like tokens, resolve them against the origin
  checkout, and when one is an existing file or an existing path written with
  a separator, outside every submodule repository, treat the task as the
  origin's own work and keep the row on its line. A token that names nothing
  on disk leaves the ordinary submodule scan in charge.

## Decision

`pearl_git::worktree::names_origin_work` extracts ASCII path tokens from the
task text, canonicalises each against the origin repository root, and returns
the first token that is inside the root, outside every submodule repository,
and either an existing file or written with `/` or `\`. `runner.rs` asks it
only when `named_submodules` already found a hit. When it answers, the row is
neither fanned out nor moved: it stays on its own line, and a notice names the
origin path and the submodule names that did not move it. A continuation still
never auto-routes, as before.

## Consequences

A parent row that drives a script or edits a root file stays on the parent
line even when its arguments name several submodules, and the release command
runs where it lives. A task naming a submodule path or a bare submodule name
still routes exactly as ADR 190 states.

Cost: one canonicalise per path-like token on rows that already name a
submodule; a title naming a nonexistent root file still falls back to the old
routing. The stories pin the parent release script with two submodules and
with one, and the path resolver's file, directory, submodule-path and bare-name
cases.
