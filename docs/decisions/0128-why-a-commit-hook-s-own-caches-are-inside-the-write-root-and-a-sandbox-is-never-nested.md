# 128. Why a commit hook's own caches are inside the write root and a sandbox is never nested

Date: 2026-12-19

## Status

Accepted

## Context

A row working in a repository could not commit, and the refusal was not about
the repository. ADR 64 already grants the git directories a submodule or a
linked worktree keeps outside the tree. What failed were the two things a
commit runs *after* git has done its part.

The project's hooks are pre-commit's: the `checks` hook runs `make lint`, the
`tests` hook runs `make test`. pre-commit stashes the working diff before a hook
runs and restores it afterwards, and it writes both the patch and its own log
under `$PRE_COMMIT_HOME`, which defaults to `~/.cache/pre-commit`. The hooks
themselves run cargo, which opens `~/.cargo/.package-cache` on every invocation
and writes the registry on a fetch. Neither directory is the tree, neither is a
scratch root, so both writes were refused with `Operation not permitted` -- and
the message names a cache file, so the row read it as the sandbox denying the
commit.

The second failure is structural. `make test` runs `pearl-sandbox`'s own
stories, which apply Seatbelt, Landlock or an AppContainer token; `make lint`
drives them too. None of the three stacks: a second boundary cannot be created
from inside the first, and macOS answers `sandbox_apply: Operation not
permitted` before the inner command's own code runs. Measured live: a push ran
46 failing tests, every one of them a confined child that could not confine.

## Options considered

- Grant `~` wholesale: one line, and every application's cache, key and config
  becomes writable by a command.
- Point `PRE_COMMIT_HOME` and `CARGO_HOME` into `target/` for the launch's
  children: keeps every byte inside the tree, but costs a cold registry and
  re-downloads the crates the machine already has, and it only helps the two
  tools named.
- Name the caches the tools themselves write, resolved, per platform: a small
  set of directories, each one a cache that can be rebuilt.
- Make the inner sandbox fail loudly and tell the row to use `--no-verify`: the
  row then commits without its hooks, which is the discipline the hooks exist to
  keep.

## Decision

`cache_dirs()` names the tool caches a hook writes -- `$PRE_COMMIT_HOME` (or
`~/.cache/pre-commit`) and `$CARGO_HOME/.package-cache`, `/registry` and `/git`
(or the same under `~/.cargo`) -- and `Policy::WorkspaceWrite` grants them on
all three platforms beside `scratch_dirs()` and `repository_dirs()`.

A confined child is marked with `PEARL_CONFINED=1` in its environment. A spawn
that finds the mark does not apply a second boundary: it runs the program
unconfined. The outermost boundary is still in force over the whole process
tree, so nothing is granted that the launch did not already grant, and a
sandboxed test suite can run inside a hook.

## Consequences

A commit in a row runs its hooks and passes them, and `--no-verify` is no longer
the only way to land a commit. The row keeps the discipline the repository asks
for instead of the one the sandbox left reachable.

What the grant allows: a command can write the pre-commit stash directory and
the cargo registry cache, so it can poison a crate the next build fetches. That
is the same surface ADR 18 already accepted on the write side, bounded by
loopback-only network.

What the nesting rule gives up: inside a confined child, a program that asks
pearl to confine a grandchild gets no inner boundary. The outer one still
applies. A test that asserts an inner refusal from inside a confined run cannot
be written, which is why the stories that prove confinement spawn from the
unconfined test process.

Cost: two directories outside the tree are writable under `WorkspaceWrite`,
the cache grant is per-tool and must grow with the hooks, and the Windows
spawn path does not yet set `PEARL_CONFINED` because `CreateProcessW` is called
with the inherited environment.
