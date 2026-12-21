# Every write is git's and the shell is confined

An agent that can edit your files can also run a shell, and the shell is where
the undo promise usually ends. PEARL does not keep a second history: every
write lands in a git worktree and undoing it is git's.

PEARL keeps both guarantees for every operation class, on all three operating
systems, with nothing for you to install:

- **Confinement** is the OS's own primitive: Seatbelt on macOS, Landlock on
  Linux, an AppContainer inside a kill-on-close Job Object on Windows. No VM,
  no FUSE, no kernel extension.
- **History is git's**: a row that ends is committed on its line's branch, a
  topic owns a git worktree of its own, and reverting a landing, a row or its
  files is `git reset`, `git revert` or `git restore` on the branch the human
  is reading. There is no second undo key, no before-image ledger and no
  second history to fall out of step with git; the model has no `revert` tool
  for the same reason — `git restore`/`git reset` on the line's worktree does
  it, and `f` reads what the row touched from git.
- **One tree per topic**: every topic owns a git worktree cut from the user's
  current branch, so its rows write, commit and test there with no lock and
  nothing another line wrote beside them. The main line drains queued merges
  when idle, and a conflict opens a resolve row instead of overwriting work
  (ADR 132).
- **Visibility**: the status row shows the window's fill and its fold count
  while work runs, so a fold is never a silent forgetting.
- **Reach**: git already holds the commit, the branch and the worktree, and
  `c drop` refuses a tree that is dirty or a branch the main line does not hold
  rather than merging or discarding silently.
- **Independence**: each line writes its own worktree, so what one line changes
  another line's git never mixes in, and what a row reports touching is read
  from git for that row's task alone.

**Nothing is approved.** There is no diff to sign and no confirm step to
dismiss: the work lands as it happens and git keeps it, so the way back is
`reset`, `revert` or `restore` when something went wrong. Approval asks for
attention at the moment it is cheapest to give and least useful; a revert asks
for it only when something did go wrong. The automatic check is the tests, what
the human reads is the report, and the gate is the commit (ADRs 48, 136).

The price is stated, not hidden: a command asks `git status` afterwards to
learn which paths it touched, and undoing a row's work is git's `restore`,
`reset` or `revert` on its line's branch. Effects outside the workspace
— a network call, a system setting — are confined, not rewound.
