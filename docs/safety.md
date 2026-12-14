# Every write can be taken back

An agent that can edit your files can also run a shell, and the shell is where
the undo promise usually ends: an edit can be hooked, but a command is arbitrary
code. Most tools pick one — confine the shell, or snapshot the edits — and the
guarantee stops at the boundary of whichever they picked.

PEARL keeps both guarantees for every operation class, on all three operating
systems, with nothing for you to install:

- **Confinement** is the OS's own primitive: Seatbelt on macOS, Landlock on
  Linux, an AppContainer inside a kill-on-close Job Object on Windows. No VM,
  no FUSE, no kernel extension.
- **Revert** is a before-snapshot: edits keep a per-file snapshot; every shell op
  captures the tree on both sides and keeps the paths it changed; a child's
  files land as one op. `z` takes the focused row's writes back together,
  newest first — changed files go back, created files are removed, deleted files
  return. A path changed since the row wrote it refuses the whole undo and names
  the path, whether a write or a command made it. The bytes wait on disk under
  content-derived names, so a long run keeps one copy of each unchanged file
  instead of one per command, and pearl's own log is never part of an undo.
- **Fan-out**: the model splits a task with `subagent`; the children run at the
  same time in their own copies and their answers come back in the same round.
- **One writer of the tree**: a line that is not writing works in its own
  scratch, where the operating system lets it build and test but not touch the
  tree. A call that needs the tree takes the write lane inside its round; the
  row says it is waiting, then carries on without being re-asked (ADR 90).
  Fan-out children are outside this lane: they write copies and land by
  fingerprint.
- **Visibility**: the status row shows the window's fill and its fold count
  while work runs, so a fold is never a silent forgetting.
- **Reach**: `z` takes the focused row's writes back from the keyboard and says
  how many paths came back; the model has the same move through `revert`, with
  no op to name. Neither waits for a round to finish.
- **Independence**: a row owns its before-snapshots, so taking one row back never
  touches another's, and a path written after that row refuses the undo.
  Subagents run at the same time, each in its own workspace copy, so one child's
  revert cannot reach another's tree (ADR 15).

**Nothing is approved.** There is no diff to sign and no confirm step to
dismiss: the work lands as it happens and `z` takes it back. Approval asks for
attention at the moment it is cheapest to give and least useful; a revert asks
for it only when something went wrong. The automatic check is the tests, what
the human reads is the report, and the gate is the undo (ADR 48).

The price is stated, not hidden: a command pays for a second tree walk to learn
which paths it touched, a row's writes come back newest-first, and a path
changed after the row wrote it refuses the undo. Effects outside the workspace
— a network call, a system setting — are confined, not rewound.
