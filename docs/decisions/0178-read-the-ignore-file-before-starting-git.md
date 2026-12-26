# 178. Read the ignore file before starting git

Date: 2026-12-26

## Status

Accepted. Amends [174](0174-read-the-launch-tree-once-before-the-first-frame.md):
the override removal in `pearl_sandbox::git_command` and the batched per-repository
probe list from 174 are what make 174's git path necessary whenever this fast path
does not take the work.

## Context

Since 174 the ignore check costs one `git check-ignore` process per repository
before the first frame — about 11 ms on an empty repository and 115 ms on a
synthetic fifteen-submodule tree. That process re-reads configuration and
ignore plumbing git already knows, on a launch the human is waiting for, to
confirm something that the repository's own `.gitignore` usually states outright.

## Options considered

- **Keep asking git for every launch.** Correct on every rule shape, but a launch
  on a set-up tree pays one process per repository even when nothing is missing.
- **Parse `.gitignore` in Rust and trust the answer.** Wrong for nested ignore
  files, global excludes, negation and `.git/info/exclude`; rejected by 174 and
  still rejected here.
- **Read `.gitignore` as a shortcut, hand every other case to git.** Covers the
  common set-up repository with one file read and keeps git the judge for
  anything unusual.

## Decision

`ignore::covered_by_file` reads the repository's own `.gitignore`; when it names
every `RULES` line verbatim and holds no `!` negation, `uncovered` reports no
missing lines without starting git. Every probe is a top-level path, so no
nested `.gitignore` can reach it, and `.git/info/exclude` and global excludes
rank below the repository's `.gitignore`. A missing line, any `!` line, an
unreadable or absent `.gitignore` falls through to the batched `git check-ignore`
call of 174 unchanged.

## Consequences

A repository whose ignore rules are already written pays one file read instead
of a git process at launch; the line list and `.gitignore` prompt are still
settled before the first frame. Git still decides every question the file cannot
answer, and the launcher-env story still reads the tree's own rules.

Cost: a rule line spelled differently (for example a glob that covers several
probes) still starts git; the fast path is an exact-line check, not an ignore
engine.
