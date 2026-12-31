# 246. Give a Windows row its own read grant, a cmd shim editor and a lockless status poll

Date: 2026-06-11

## Status

Accepted. Amends
[243](0243-why-a-confined-windows-row-reads-its-toolchain-and-not-its-drive.md)
on what a policy that grants no write still reads, and
[47](0047-why-a-windows-grant-names-a-program-and-not-a-tree.md) on what a
grant allocates.

## Context

ADRs 18 and 243 settled that a Windows confined row reads the system trees, the
workspace, the scratch and cache roots, and the directory its program stands
in. Reading the code against that decision turned up four gaps that only
Windows has, and one that only Windows pays for.

`spawn_confined` granted the workspace with `write: true` under
`WorkspaceWrite` alone. Under `ReadOnly` and `ScratchOnly` nothing granted the
root at all, so a read-only row could not open the very tree it was launched
to read: the AppContainer default is "nothing was granted", not "reads are
open". Unix and macOS read through their own rules and never had the gap.

`grant_path` allocated twice per grant and freed neither block.
`GetNamedSecurityInfoW` hands back a security descriptor the caller owns, and
`SetEntriesInAclW` hands back a new ACL the caller owns. Both are heap blocks
with no owner but the pointer, so every grant leaked one descriptor and one
ACL.

On Windows the editor PEARL starts is often not an executable. `code`,
`cursor` and their kin ship as `.cmd` shims on `PATH`, and `CreateProcessW`
appends only `.exe`: handing a shim to `Command::new` fails with "not a valid
Win32 application", which the surface reports as the editor "would not start".
The resolution added in ADR 239 found the shim and then could not run it.

The surface polls `git status` every fifteen ticks. On Windows the loser of a
race between that poll and a row's own `git commit` is worse than on Unix: git
takes `index.lock`, the commit fails, and a lock file another process still
holds open cannot be removed -- so the repository keeps a stale lock. Unix pays
none of this and keeps the call it had.

Windows spells AltGr as `CONTROL|ALT`. The character such a chord produces --
`@` on a German layout, `~` on a French one -- therefore arrives as
`Ctrl+Alt+@`, and every editor style's printable-character fallback refuses a
character that carries a modifier: the character was simply never typed.

`strip_root` matched the root against a path by folded prefix alone. `C:\work\repo`
is a string prefix of `C:\work\repo2`, so an absolute path in a sibling
directory was answered as `2\file`: a relative name for a file the root does
not hold.

## Options considered

- **Leave the read gap and document it.** Cheaper, but `ReadOnly` then means
  "cannot read" on one platform, and the policy's own name says otherwise.
- **Grant the workspace whole with an inheriting write ACE under every
  policy.** Wrong direction: `ReadOnly` must not write, and an inheriting
  descriptor on a large tree is the cost ADR 47 measured.
- **Have the shell resolve the editor through `cmd /C` on every platform.**
  One path, but it changes Unix, which needs nothing here.
- **Have the UI stop polling git on Windows.** Removes the race by removing
  the feature; the changed-file count is part of the ground the surface shows.
- **Each gap fixed inside the Windows branch alone.** Chosen.

## Decision

- A confined Windows launch grants the workspace **read** (`write: false`,
  inheriting) under every policy that does not already grant it write, so
  `ReadOnly` and `ScratchOnly` read their own tree. No write is added.
- `grant_path` frees the security descriptor and the new ACL on every path out
  of the call, including the two error returns.
- An editor that resolves to a `.cmd` or `.bat` shim is started through
  `cmd /C` with the whole line in one quoted raw argument; an `.exe` still goes
  to `Command::new` untouched. Off Windows nothing changes.
- The status poll passes `--no-optional-locks` to `git status` on Windows
  alone, so a poll never writes the index and never takes `index.lock`.
- `strip_root` requires the matched root prefix to end at a separator (a drive
  root already does), and answers `None` for a sibling whose name merely
  begins with the root's.
- A character that arrives on Windows with both CONTROL and ALT and that the
  editor's own table did not bind is inserted into the draft as itself, so an
  AltGr layout types. The keymap is asked first, so an editor that binds
  `C-M-@` (Emacs does) keeps its binding.

## Consequences

A read-only Windows row can read its workspace, the grant path no longer leaks
a descriptor and an ACL per directory, `$EDITOR=code --wait` starts on Windows,
and the status poll cannot fail a row's commit by holding the index lock.
`strip_root` no longer mistakes a sibling directory for a child of the root.

Cost: a Windows `Ctrl+Alt+<char>` that no editor style binds now types the
character instead of being ignored -- which is what an AltGr layout needs and
what no chord table loses. One more `grant_path` call per confined spawn on Windows, and one more
`cmd` process per external-editor launch when the editor is a shim. Both are
paid on Windows only; the Unix branches are byte for byte what they were.
