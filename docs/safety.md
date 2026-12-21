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
- **History is git's**: a row that ends is committed on its line's branch, a
  topic owns a git worktree of its own, and reverting a landing, a row or its
  files is `git reset`, `git revert` or `git restore` on the branch the human
  is reading. There is no second undo key and no second history to fall out of
  step with git. The model also has a `revert` move backed by a before-snapshot
  ledger: edits keep a per-file snapshot and every shell op captures the tree
  on both sides, so a model that wrote over its own work can put it back.
- **One tree per topic**: every topic owns a git worktree cut from the user's
  current branch, so its rows write, commit and test there with no lock and
  nothing another line wrote beside them. The main line drains queued merges
  when idle, and a conflict opens a resolve row instead of overwriting work
  (ADR 132).
- **Visibility**: the status row shows the window's fill and its fold count
  while work runs, so a fold is never a silent forgetting.
- **Reach**: the model's `revert` needs no op id and waits for no round to
  finish. The human does not need it: git already holds the commit, the branch
  and the worktree, and `c drop` refuses a tree that is dirty or a branch the
  main line does not hold rather than merging or discarding silently.
- **Independence**: a row owns its before-snapshots, so the model taking one
  row back never touches another's, and a path written after that row refuses
  the revert.

**Nothing is approved.** There is no diff to sign and no confirm step to
dismiss: the work lands as it happens and git keeps it, so the way back is
`reset`, `revert` or `restore` when something went wrong. Approval asks for
attention at the moment it is cheapest to give and least useful; a revert asks
for it only when something did go wrong. The automatic check is the tests, what
the human reads is the report, and the gate is the commit (ADRs 48, 136).

The price is stated, not hidden: a command pays for a second tree walk to learn
which paths it touched, a row's writes come back newest-first, and a path
changed after the row wrote it refuses the undo. Effects outside the workspace
— a network call, a system setting — are confined, not rewound.
