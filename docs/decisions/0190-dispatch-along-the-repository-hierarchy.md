# 190. Dispatch along the repository hierarchy

Date: 2026-12-28

## Status

Accepted. Amends [167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md).
Amended by [192](0192-let-the-line-that-dispatched-own-its-continuation.md): any
line that dispatched -- default baseline, submodule baseline or workline -- is
owed its continuation back on that line. Amended by
[201](0201-only-a-workline-is-never-a-dispatch-target.md): the hierarchy
restriction is removed; only a workline is never a dispatch target.

## Context

The ping-pong loop ADR 189 fixed showed the dispatch directions were too
free: a submodule baseline routed against the launch superproject, so it
could name a sibling submodule and move or fan a row onto it; a workline
could not dispatch at all; and each edge needed its own guard -- the one-shot
`split_from` marker against a submodule row fanning out again, the `same` repo
check against a row moving onto its own line, the launch-root override for a
submodule baseline's routing root. The fan-out marker only stopped the fan-out
from happening a second time; the shape of the loop -- two sibling submodule
baselines handing work back and forth -- stayed legal.

The line hierarchy already says what dispatch may be: every line belongs to a
repository, and a repository's submodule baselines stand below it. A baseline
has no worktree; a workline is a branch of the same repository that merges
back into its baseline.

## Options considered

- **Keep routing submodule baselines against the launch superproject and keep
  the one-shot guards.** Siblings can still dispatch to each other, so the
  loop shape stays and every new edge needs another guard. Rejected.
- **Forbid worklines from dispatching at all.** That is the current state and
  makes a fork a dead end for work that names a submodule. Rejected: a workline
  is the same repository's branch and may hand work down to its baselines.
- **Let a baseline dispatch to a workline.** No current edge does, and the
  target would be a checkout that has to merge back before the result is on
  the repository's main line; keep dispatch targets baselines only. Rejected.
- **Let a line dispatch only to submodule baselines of its own repository.**
  Chosen: the routing root is the row's line's repository, so the superproject
  baseline (or a workline forked from it) reaches the superproject's submodule
  baselines, a submodule baseline reaches only its own nested submodules, and
  sibling submodule baselines can never reach each other. Targets are baselines,
  so a baseline never dispatches to a workline. Chosen.
- **Drop the ping-pong round cap now that siblings cannot reach each other.**
  The superproject baseline and its submodule baselines may still ping-pong,
  so a model that keeps asking would run forever; the cap and the
  `dispatch_continuation` one-shot guard stay. Rejected.

## Decision

The runner routes an auto-dispatched row against the repository of the line it
stands on, not against the launch superproject: `route_root` is the line's
`repo` (falling back to the launch root). A line therefore dispatches only to
submodule baselines of its own repository -- several named submodules fan out
onto each named baseline, one named submodule moves the row -- and a submodule
baseline reaches only submodules nested inside it. Worklines route like
baselines of their repository: `L` no longer makes a row's text run as written.

`Queue::dispatch_to_line` and `Queue::place_split_from` refuse a workline
target with `QueueError::NotBaseline`: a dispatch lands only on a baseline, so
a baseline cannot dispatch to a workline either.

The one-shot `!is_split` routing guard and the `same` repo check are removed:
a split child on a submodule baseline cannot name a sibling as a submodule of
its own repository, so it cannot fan out or move again; the row on its own
baseline is never a hit because the repository scanned is index 0 and the scan
never returns it. `split_from` stays as the coordinator's anchor pointer and
the continuation's batch record, no longer as a routing guard. The one-shot
`dispatch_continuation` title guard and `DISPATCH_ROUNDS` stay: the
superproject baseline and its submodule baselines may still ping-pong.

A batch dispatched from a submodule baseline still names the default baseline
as its origin and returns its continuation there (ADR 167). Workline rows that
name submodules move or fan out onto the submodule baselines; the workline
itself stays planned and materializes on its first remaining row.

## Consequences

Dispatch follows one rule: a line reaches only its own repository's submodule
baselines. Sibling submodule baselines cannot dispatch to each other in either
direction, a workline may dispatch to baselines, and a baseline never
dispatches to a workline. The routing code loses the launch-root override and
the two routing guards, and the queue enforces the baseline-only target once
for every caller.

Cost: a submodule baseline row that names a sibling now runs on its own line
as written instead of being handed to the sibling; a workline row that names
submodules leaves the fork for the submodule baselines, so the fork's worktree
is not materialized for that row. The regression stories pin both directions:
multi-submodule text pasted on a submodule baseline stays put, a sibling name
does not move, a workline row moves or fans out onto submodule baselines, a
nested submodule is still reachable from its parent submodule baseline, and a
workline target is refused.
