# pearl-instructions

The instructions a tree carries for the work in it, read from `AGENTS.md` files.

`discover(root)` walks the tree under the root the work stands in, reading
`AGENTS.md` at the root first and ones in subdirectories after it; a file nearer
the work speaks later and wins where two disagree. The walk stops at a nested
git checkout (a submodule or linked worktree), because that is a tree of its
own and its words belong to rows working there, not to the launch tree. `home()` names pearl's own
home (`PEARL_HOME`, or `$HOME/.pearl`) and `home_found(home)` reads the
user-level `AGENTS.md` kept there: words for every project, said before the
tree's own and losing to them where the two disagree. `block(root)` turns both
into the words the ground carries, or into nothing at all when neither says
anything.

## In the family

- **Built on:** nothing from PEARL.
- **Used by:** `pearl-runner`, `pearl-skills`.
