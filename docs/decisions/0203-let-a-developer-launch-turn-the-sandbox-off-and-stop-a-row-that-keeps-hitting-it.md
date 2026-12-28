# 203. Let a developer launch turn the sandbox off and stop a row that keeps hitting it

Date: 2026-12-28

## Status

Accepted

## Context

Using PEARL to change PEARL itself keeps meeting the sandbox: a command that
needs a path or a program outside the workspace is refused, and a row that
cannot finish its task indoors turns each refusal into another round. In
aggressive flow the next probe also opens a continuation row, so one dead end
becomes a chain of rows paid for round after round. ADR 202 refuses a `next`
move that repeats a concrete action already failed with no progress, but a
model probing a different path each round is not a repeat, and there was no
launch a developer could use to work on the tree without the boundary.

The boundary is the promise every human launch makes (ADR 18, ADR 55, ADR 87).
It must not become a setting a model can argue a human into, and it must not
be open unless the person at the keyboard explicitly asked for it.

## Options considered

- **An undocumented flag with no gate.** Rejected: strings on the binary,
  shell history and copied command lines all carry it, and a process that
  merely forwards arguments could open the boundary by accident.
- **A key in the kept knobs (`sandbox = false`).** Rejected for the reason
  ADR 55 and ADR 87 give: a kept setting outlives the launch, so one time a
  human is talked into it and every launch afterwards has it.
- **Debug builds only.** Rejected: a developer running the release binary for
  speed would have no way to ask for the same launch.
- **Let the model ask for it.** Rejected: a tool that requests full access is
  the model asking for a privilege, and the human's answer arrives after the
  work has already failed.
- **Special-case self-modification of the PEARL tree.** Rejected: a boundary
  that opens when it recognises a repository is a rule a task can imitate by
  naming that repository, and it hides the decision instead of stating it.
- **A hidden launch flag, gated to a developer confirmation, plus a refusal
  fuse on the row.** Chosen: `--no-sandbox`, honored only in a debug build or
  when `PEARL_DEV=1` was set by the person at the keyboard; three refusals in
  one row earn a harness message and a further refusal ends the row.

## Decision

`--no-sandbox` is a global launch flag marked `hide = true`, so it stays out
of the public help and is not a product surface. `plan()` accepts it only when
`no_sandbox_allowed(cfg!(debug_assertions), PEARL_DEV)` is true: a debug build
carries it for the work, and a release build honors it only with `PEARL_DEV=1`.
`usage`, `price`, `render` and `compact` refuse it the way they refuse
`--allow-network`, because they open no process for it to open.

When accepted, the launch's policy is `Policy::Full` and it is threaded from
`plan()` through `log_with_policy`, `spawn_runner_with*`, the surface's
`with_place` and `ground`, so every place that names the boundary agrees:

- stderr prints a warning before the surface opens or the one-shot run starts;
- the surface header reads `full-access`;
- the ground says `This launch may write anywhere.`;
- the launch mark in the log carries `sandbox:off` beside `net:on` when both
  were given. An ordinary launch carries neither, so the mark stays silent.

The runner bounds the dead end regardless of the flag. Each tool result whose
notice starts with `sandbox:` increments the row's refusal count. At
`SANDBOX_REFUSAL_LIMIT` (three), the runner records a notice and appends a
harness user message saying the boundary is fixed for this launch: do not
retry the refused path or look for another way around the sandbox; either
abandon this direction or adjust to an approach inside the allowed ground, and
finish without a next block if none exists. That gives the model one round to
change course. A refusal after that message ends the row with an assistant
message naming the refused calls, without another request. Once the fuse has
tripped, `sandbox_fused` disables both the oneshot in-row continuation and the
aggressive flow's `may_continue` and no-move nudge, so no next move can open a
continuation row either.

## Consequences

A launch that used `--no-sandbox` runs every shell command and write as the
current user, with no OS confinement: it can modify files outside the tree,
reach system settings and start programs the sandbox refuses. The stderr
warning, header, ground and launch mark exist so that state is never silent.
The flag is still discoverable by reading the binary or the source, which is
why it is gated rather than merely hidden; the gate is a developer
confirmation, not a security boundary against someone who can set the
environment of the process.

The fuse trades a little freedom for a bounded bill: a row that legitimately
meets three sandbox refusals before finishing is stopped and handed back with
its next move as an offer, where a human can decide whether to continue. The
refusal detector reads the notice prefix the tools already attach, so a new
refusal path that forgets the `sandbox:` prefix would not be counted.

Cost: a release binary needs `PEARL_DEV=1` remembered before `--no-sandbox`
takes effect, and a model that probes different outside paths quickly now
ends its row instead of exploring -- which is the point, and is why the loop
says so in words before it stops.
