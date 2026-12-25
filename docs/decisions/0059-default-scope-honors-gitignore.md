# 59. Default scope honors gitignore

Date: 2026-11-30

## Status

Accepted. Amended 2026-12-25: `X` takes a path back out when it is prefixed
with `-`, and a worktree scope mirrors the launch scope's exceptions both ways
so a withdrawn exception does not stay widened per line.

## Context

A run needed one sentence from the source and issued a repository-wide
`grep -rn .` through the shell. The worker kept scanning for minutes because
`target/` held 53 GB of build output; the same search through pearl's own tool
would have skipped it. The two walkers already knew part of the answer:
`search.rs` and `baseline.rs` each carried a copy of
`[".git", "target", "node_modules", "dist", ".cache"]`, but nothing outside
that list was a boundary. A file a person had put in `.gitignore` was still
work pearl would find, copy into a baseline and offer to the model.

There was also no single place to say what was in reach. `read` and `edit`
accepted any path under the root, `search` and `baseline` used their private
lists, and the header named the root and the sandbox but not the discovery
rule. A key that widened what the agent may read would have been invisible
without a place to show it.

## Options considered

**Parse `.gitignore` in each walker.** The smallest patch and the wrong shape:
two copies of the list became three, and nested ignore files, `.git/info/exclude`
and global excludes would each have to be grown by hand.

**Trust `.gitignore` alone.** Build output would then be in reach whenever a
repository forgot to ignore it, and pearl's own log could enter a baseline at
the moment the command that recorded it was running. Version control and the
tool's own state are boundaries for a different reason than a person's ignore
rules.

**Make every explicit path obey the ignore rules.** Reading `.gitignore`
itself, a local `.env` while diagnosing configuration, and a generated fixture
then all need a special case. A named path is an act by whoever named it;
discovery is the thing that needs a default.

**One scope object, read by every discovery walker, with visible exceptions.**
Git answers what it ignores through `git status --ignored`, so no ignore
grammar is reimplemented. The human can put a path back with a key, and the
header carries the count of exceptions for as long as they stand.

## Decision

Discovery is one scope shared by the surface and the runner:

- the default hides git's ignored paths and the operational directories
  (`.git`, `target`, `node_modules`, `dist`, `.cache`) whatever git says;
- `search`, baselines and workspace copies read the scope rather than
  carrying their own lists;
- `X` at the surface opens a prompt that names a path to put back into
  discovery, or takes one back out when the path is prefixed with `-`, and the
  first line shows `scope+N` while that many exceptions stand (the default
  needs no furniture);
- an explicitly named file can still be read and edited; the scope governs
  what is found, not what a person or the model asked for by name;
- `.git` cannot be named as an exception: a keyboard key does not open the
  vault of version control;
- pearl's own runtime and scratch files (`.pearl-*` and the `pearl-*` records)
  are hidden whatever git says and whatever exception is named, so a search
  cannot land in the conversation log or a shell capture;
- a named directory outside discovery is reported as such rather than looking
  like an empty search, and a walk that skips hidden paths says how many it
  skipped;
- `X` is shown in the bottom legend and in the `?` key screen, not only on its
  own prompt.

## Consequences

An ignored file is no longer found by `search`, captured in a baseline, or
copied into a child's workspace until a human puts it back. The header makes
each exception visible, so a reader can tell what the agent can discover
without reading the code. A shell command can still walk anything the sandbox
permits; this decision bounds pearl's tools, not the child process.

Cost: one `git status` per scope refresh, cached until `.gitignore`, the root
or `info/exclude` moves, an exception changes, or a tree-changing tool asks
for a fresh read; and the discovery rule is now state shared by two handles,
so a future walker that walks the tree without asking the scope reopens this
decision.
