# Every write is git's and the shell is confined

An agent that can edit your files can also run a shell, and the shell is where
the undo promise usually ends. PEARL does not keep a second history: every
write lands in a git worktree and undoing it is git's.

PEARL keeps both guarantees for every operation class, on all three operating
systems, with nothing for you to install:

- **Confinement** is the OS's own primitive: Seatbelt on macOS, Landlock on
  Linux, an AppContainer inside a kill-on-close Job Object on Windows. No VM,
  no FUSE, no kernel extension.
- **History is git's**: a row commits through Pearl's commit tool on its fixed
  line's branch, each line stands on a git worktree of its own, and reverting
  a row or its files is `git reset`, `git revert` or `git restore` on the
  branch the human is reading. There is no second undo key, no before-image
  ledger and no second history to fall out of step with git; the model has no
  `revert` tool for the same reason — `git restore`/`git reset` on the line's
  worktree does it, and `f` reads what the row touched from git.
- **One checkout per line**: a workline owns a linked git worktree created with
  `git worktree add` (or adopted from a checkout), so its rows write, commit and
  test there with no lock and nothing another line wrote beside them. A baseline
  has no worktree and runs in its repository's own checkout for that one line,
  so rows on that line stay serial. The runner syncs a workline by rebasing it
  onto the repository's current commit and queues each workline's merge as a
  row on the baseline of the same repository, so that baseline's serial queue
  runs it once the source line is idle; a submodule workline merges into its
  submodule baseline, never the superproject's default line. Baselines never
  request a merge: their rows commit directly to their branch. A merge commit or
  a resolved sync is committed only through Pearl's commit tool, which asks
  the model to write a meaningful message from the diff when the call omits
  one, so the repository's commit-msg hook can refuse it. Worktree removal
  stays conservative: Pearl reclaims only an empty workline whose branch has
  landed and whose checkout is clean, and never removes a baseline, unmerged or
  dirty work (ADRs 138, 139, 142).
- **Visibility**: the status row shows the model's fixed context window and
  current fill, alerting at the compression line, so older history is never
  silently summarized out of sight; the row's session keeps the
  pre-summary transcript.
- **Reach**: git already holds the commit, the branch and the worktree. `c` on
  a finished row only withdraws it from the list, not the branch or worktree;
  a workline's work lands by merge into its own repository's baseline and its
  worktree and branch are reclaimed only after its rows are gone and git proves
  the branch landed, so nothing is discarded silently.
- **Independence**: each workline writes its own worktree, so what one line
  changes another line's git never mixes in, and what a row reports touching
  is read from git for that row's task alone.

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
