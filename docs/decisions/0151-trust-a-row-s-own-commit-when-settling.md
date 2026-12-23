# 151. Trust a row's own commit when settling

Date: 2026-12-24

## Status

Accepted.

## Context

When a row settles, `after_row` needs to say whether any path the row changed
is still uncommitted, so the human learns that work was left in the tree. Until
this change the check always asked git: a cached `git status` snapshot if one
existed, otherwise `dirty_paths` on the row's worktree. That is correct and
expensive. Settling a row whose last write was its own commit still spawned
`git status`, which on the shared macOS host costs roughly 7 ms per process,
and several lines settling together multiply it.

The row already knows the answer in the common case. The commit tool returns
`CommitOutcome::Committed { head, paths }`, where `paths` is git's own list of
what the commit landed. If no write happened after the commit, and no shell
command ran after it, every changed path is clean and no status query is
needed.

## Options considered

- **Always ask git status.** Rejected: one process per settled committed row,
  and the answer was already produced by the commit.
- **Never ask after a commit.** Rejected: a file tool or shell command after
  the commit can leave new uncommitted work, and a row that commits only some
  of its changed paths must still report the rest.
- **Record the landed commit paths and trust them only while nothing wrote
  since.** Chosen. The trust is withdrawn by any later write, shell command or
  row reset, and every changed path must be covered by a landed path.

## Decision

`ToolRegistry` keeps `committed: Option<Vec<String>>`, set to the landed paths
of a successful `commit_own` and cleared at the start of `commit_own`, in
`file_tool` and `bash`, and on `for_task` and `for_root` reset. A shell marks
`ran_shell` so a command can never inherit a commit's clean claim even if it is
the last call. `committed_clean(paths)` is true only when the field is set and
every path in `paths` matches a landed path exactly or as a trailing path
segment (`path_matches`).

`after_row` skips the dirty-path query only when `!ran_shell &&
committed_clean(&changed)`. Otherwise it keeps the existing fallback: the
cached `dirty_snapshot` if present, then `dirty_paths`, filtered to the row's
changed paths.

## Consequences

- A row whose last write was its own commit settles without spawning
  `git status`; this is the common end of a committing row.
- A write after the commit, a shell command, a partial commit, or a reset
  clears the marker and keeps the old check, so late uncommitted work is still
  reported. The story
  `given_a_write_after_a_row_commits_when_it_ends_then_the_late_file_is_reported_uncommitted`
  pins that case.
- A path naming an absolute path under the worktree or with a `./` prefix still
  matches the repository-relative name git prints.

Cost: one cloned path list per successful commit and one suffix comparison per
changed path at settlement. The optimization depends on every write path
clearing the marker; that clearing is kept beside the writes it guards.
