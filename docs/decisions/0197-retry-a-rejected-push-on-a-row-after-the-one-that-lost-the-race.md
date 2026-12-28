# 197. Retry a rejected push on a row after the one that lost the race

Date: 2026-12-28

## Status

Accepted.

## Context

A model pushes from `bash`, so a push is not on the runner's code path.
Two lines of one repository can finish and push to the same remote branch;
the second push is refused as non-fast-forward or `[rejected] ... (fetch
first)`. The commits are already in the line's branch, the row settles Done,
and the rejection is left as a tool output nobody acts on. The remote stays
behind.

A wrapper in `pearl-git` cannot catch a `git push` the model types into the
shell, so the retry has to come from a fact the row leaves behind.

## Options considered

- **Serialize whole rows by repository.** Removes the race but also removes
  the parallel worklines that make multiple lines useful, and a long build on
  one line would stop another line of the same repository. Rejected.
- **Scan the task title for `push` and wrap the shell command.** A heuristic
  over wording and shell syntax, and the model can still push another way.
  Rejected.
- **Record git's own rejection from the shell capture and queue one retry
  row after the row that lost.** Chosen: the bash tool reads the rejection
  from git's output (`[rejected]`, `failed to push some refs`, `fetch first`,
  `non-fast-forward`, `stale info`), clears it if a later push in the same row
  lands, and `after_row` queues a resolve row after the row whose title says
  to fetch, rebase and push again. The retry row names the rejection, and
  because it is a resolve row it never chains another retry.

## Decision

`ToolRegistry` keeps `push_rejected: Option<String>`, set from git's error
vocabulary in the shell capture and cleared by a later `Everything up-to-date`
or `To ... -> ...` push in the same row or when the next row starts.
`after_row` reads it and, unless the row already settles itself (`resolve` or
`oneshot`), opens one resolve row after it on the same line through
`Queue::resolve_after`, carrying the rejection line in the title and a notice
on the row. A rejected push from a retry row or a oneshot row only produces a
notice.

## Consequences

A push that loses a race is retried automatically by the next row on the same
line, which reads the previous row's answer and handover and can fetch,
rebase and push again. The retry is one-shot, so a branch that is protected or
diverged in a way rebase cannot fix ends as a settled row with a notice, not
as an endless chain.

Cost: the shell capture is matched against git's rejection lines once per
bash call, and one extra model row is spent per rejected push. A rejection
whose output was already truncated away before the bash tool sees it is
missed; the closing "failed to push some refs" line is at the tail and is the
one kept.
