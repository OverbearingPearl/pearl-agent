# 243. Why a confined Windows row reads its toolchain and not its drive

Date: 2026-06-11

## Status

Accepted. Amends
[18](0018-why-the-sandbox-bounds-writes-and-not-reads.md) on the Windows read
side, and completes
[47](0047-why-a-windows-grant-names-a-program-and-not-a-tree.md).
Amended by
[246](0246-give-a-windows-row-its-own-read-grant-a-cmd-shim-editor-and-a-lockless-status-poll.md)
on what a policy that grants no write still reads.

## Context

ADR 18 bought Windows read parity with one `FILE_GENERIC_READ` ACE on the
workspace's drive root and the system drive, so that "reads are open on all
three platforms" stayed true. ADR 47 then measured what a descriptor on a large
directory costs: the system propagates an inheriting descriptor to every object
the directory already holds, and a fresh workspace paid 349 seconds for it, with
94 of those on `System32` alone. Its decision was that a grant names the program
the command runs, file by file, and that no drive root is touched at all.

The tree ended up with both stories: `read_roots` still asked for the drive
roots, and the loop that granted them tested `Path::new("C:\\").parent().is_some()`,
which is false for a drive root, so in practice nothing was granted and the
program-directory grants were the whole of it. Two records disagreed and the
code silently followed the newer one.

There is a second defect in the same grant path. `grant_path` made every ACE
inheritable and, for `inherit: false`, marked the DACL protected instead. A
protected DACL strips the inherited entries the object already had, so a
"non-inheriting" grant removed access the object had before it.

## Options considered

- **Restore the drive-root ACEs ADR 18 describes.** True read parity, but it
  reinstates the cost ADR 47 measured and writes an inheritable ACE on a volume
  root -- the one grant ADR 47 explicitly ruled out.
- **Keep the drive-root loop but fix `parent().is_some()` so it fires.** Same
  cost as the first, now by design rather than by accident.
- **Drop the drive-root grant and grant what a program needs.** Chosen.

## Decision

On Windows a confined row reads the system's trees through the
`ALL APPLICATION PACKAGES` group it already carries, and reads what it was
granted: the directory the named program stands in and every directory above it
(so a runtime can resolve its own root), the files in that directory, the
workspace, the scratch roots and the cache roots. No drive root is granted.
`read_roots` and the loop that never fired are gone.

`inherit` now means what its name says: an inheriting ACE uses
`SUB_CONTAINERS_AND_OBJECTS_INHERIT`, a non-inheriting one uses
`NO_INHERITANCE`, and the DACL is never marked protected. A grant can therefore
add access and cannot take any away. `already_granted` compares the ACE's
inheritance flag with the request rather than only checking that an inheriting
ACE exists, so a later non-inheriting request is not answered by an earlier
inheriting one.

macOS and Linux read through their own path rules and are untouched.

## Consequences

One story on the Windows read side instead of two, and the cost ADR 47 measured
stays out of the first command of a session. A program whose library lives in a
directory nobody named is refused until it is named, which is ADR 47's stated
cost and now also ADR 18's Windows half.

Cost: Windows reads are narrower than "anything the user can read" -- the
toolchain home, user-installed tools and global git config outside a named
program's directory are readable only through the system trees or a grant -- so
ADR 18's "one policy means one thing everywhere" holds for writes and the macOS
and Linux read rule, not for Windows reads.
