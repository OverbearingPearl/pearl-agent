# 90. Why a line may write only its own scratch

Date: 2026-12-11

## Status

Superseded by [132](0132-why-every-topic-owns-a-git-worktree.md).

## Context

ADR 89 put several work lines in one launch with one writer of the trunk. A
line waiting for the write lane is not idle: it can read, search, build and
run tests. Those commands need somewhere to put a compiler's intermediate, a
script and its output. The two policies in force had no place for that.
`ReadOnly` refuses every write, scratch included (ADR 18), so a waiting line
could not test what it read. `WorkspaceWrite` hands it the trunk, which
defeats the lane.

The system temp directory looks like the answer and is not. It belongs to
every process on the machine, and the shell capture was already named from a
counter local to each tool registry: two lines both claimed `.pearl-out-0`,
one read the other's output and removed the other's report. Sharing the undo
ledger had made those counters unique; the directory itself was still shared.

Whether a shell command writes cannot be read from its name. `git status &&
cargo build` starts with a read, `awk` can run another program, and `find -exec`
can edit a file. The project already has a reading whitelist, but ADR-level
practice has kept it where a wrong guess costs nothing: naming a round.

## Options considered

- **Keep two policies and make every command take the write lane.** Safe and
  simple, and it removes the reason for concurrent lines: every build would
  serialize on the lane.
- **Widen `ReadOnly` to allow scratch.** That would break the promise that a
  read-only launch leaves nothing behind, which a story already locks (ADR 18).
- **Classify shell commands by name and trust the answer.** A command
  admission table shrinks the product, and a whitelist used as a safety
  boundary is wrong for the chained and scripting cases above.
- **Add a third policy whose write ground is one line's private scratch, and
  let the OS enforce it.** A command whose words look read-only takes the fast
  path; if the guess is wrong the OS refuses the write and the model reads why.

## Decision

`Policy::ScratchOnly` grants reads everywhere and writes only in a directory
owned by one line. Each forked tool registry gets its own scratch root; the
shell capture, the Windows script and the build's intermediate files live
there. A call that needs the tree asks for the write lane and is handed
`WorkspaceWrite` for that one call. The file tools keep the same boundary
inside the process, since no OS confines them.

The reading whitelist is an optimistic fast path, not a security boundary.
The sandbox is the boundary: a command guessed to read that writes outside
its scratch is refused by Seatbelt or Landlock, and the report names the
policy that refused it. No command is forbidden for being unfamiliar.

## Consequences

A waiting line can build and test without touching another line's files, and
two captures can no longer collide. Linux applies Landlock's network rights
as before; the scratch rule is one more path rule in the same ruleset. Windows
grants the private root to the AppContainer SID, and macOS names it in the
Seatbelt profile.

The surface names this policy as `scratch-only`, and the ground tells the
model it must take the write lane before changing the tree. The report gets a
sentence naming what the policy allows when a write is refused.

Cost: a command guessed to read that actually writes loses a round to a
sandbox refusal before the model asks for the lane. Windows needs a real grant
on the line's directory, which costs one ACL operation per line. The private
scratch roots live on disk after the launch; cleaning them is a separate
problem from keeping the lines apart.
