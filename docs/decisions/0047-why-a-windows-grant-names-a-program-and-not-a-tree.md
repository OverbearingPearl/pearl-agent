# 47. Why a Windows grant names a program and not a tree

Date: 2026-11-29

## Status

Accepted, completed by
[243](0243-why-a-confined-windows-row-reads-its-toolchain-and-not-its-drive.md)
on what the grant's two flags mean and on dropping the unused drive-root loop.
Amended by
[246](0246-give-a-windows-row-its-own-read-grant-a-cmd-shim-editor-and-a-lockless-status-poll.md)
on what a grant allocates.

## Context

A container on Windows touches nothing it was not granted, so a command that
runs `git` or `cat` needs the directory their libraries sit in. The first version
granted every directory on `PATH`, each with one inheriting descriptor: an
AppContainer start then took 349 seconds in a fresh workspace, and the timing
built into the sandbox put 59 of those seconds on `C:\Program Files\Git\ucrt64\bin`
alone and 94 more on `System32`. A descriptor with inheritance is propagated by
the system to every object the directory already holds, so its price is the size
of the tree, not the size of the grant.

The other half of the same lesson: `ALL APPLICATION PACKAGES` is what makes the
system's trees readable, and it is a token group rather than a capability.
Naming `S-1-15-2-1` in `SECURITY_CAPABILITIES` fails `CreateProcessW` with
`The parameter is incorrect`, and the container is not improved by it.

## Options considered

- **One inheriting descriptor per program tree.** What the first version did.
  Correct and unusably slow: minutes of the first command of a session.
- **One descriptor per file, over every tree on `PATH`.** Bounded per call but
  thousands of calls: `ucrt64\bin` and `System32` still cost a minute each.
- **A capability SID naming all app packages.** Rejected by `CreateProcessW`, and
  the container already carries the group.
- **One descriptor per file, over the directory of the program the command names.**
  Chosen.

## Decision

The sandbox grants the directory the named program stands in, file by file, with
non-inheriting descriptors, and the directories above it protected so a runtime
can resolve where it stands. A name with a path goes where it says; a bare name is
found on `PATH`. Nothing under `%SystemRoot%` is granted, because the container
reads it through the packages it carries, and no drive root is touched at all:
setting a descriptor there walks the whole volume.

## Consequences

Measured on the Windows runners after the change: the profile and the job object
under a millisecond, the program's directory 4 ms, the workspace's write grant
263 ms; the sandbox family's twenty-one stories pass.

Cost: a program that needs a library from a directory nobody named will not find
it, so a command that runs a launcher which then starts something elsewhere can
still be refused until that program is named. And the read side of the policy is
no longer "anything the user can read" on Windows -- it is the system's trees and
what a named program stands beside.
