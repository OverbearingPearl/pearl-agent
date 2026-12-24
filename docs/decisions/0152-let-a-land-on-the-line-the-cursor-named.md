# 152. Let `a` land on the line the cursor named

Date: 2026-12-25

## Status

Accepted. Amends [149](0149-let-the-queue-cursor-rest-on-line-headers.md) on
what a key that adds a task may do to the line it names.

## Context

ADR 149 made the line under the cursor the only target and removed the global
current-line state. Three paths still moved a task off that line afterwards:

- `auto_line_for` forked a busy line unless the cursor rested on its header, so
  `a` from a row of a running line landed on `rust-2` instead of the line the
  cursor named.
- `route_submodule` retargeted the words to a submodule's line whenever the
  text named one, even from a line the human had explicitly chosen.
- `InputKind::Append` carried no line at all: the target was recomputed at
  `Enter`, and by then `carry_cursor` could have walked the cursor to another
  row whose line was no longer the one the words were written for.

The two rules contradicted each other in spirit: on a header the cursor was an
explicit choice, on a row of the same line it was not.

## Options considered

- **Keep the fork and narrow it to rows only.** Still two answers to one
  question, and a cursor watchable on a running line still loses its task.
- **Make routing a setting.** A knob for something the cursor already says.
- **Let the cursor decide, and let the runner know the rails.** Chosen. The
  surface never invents or retargets a line; `L` (or `l` + `L`) is the only way
  to fork, and a superproject row that turns out to touch a submodule is moved
  by the runner, which already refuses such writes and announces the move.

## Decision

`a` and `i` place the row on the line under the cursor, whether the cursor
rests on a header or on a row and whether that line is running. `prompt` freezes
the target line into `Input::line`, so a cursor that moves while the words are
typed cannot move the row; a kept draft keeps the line it was opened on.

`auto_line_for` and the surface-side `route_submodule` are gone. Submodule
lines are still discovered at launch and still readied when a task names two or
more submodules (a one-row-one-line refusal), and the runner still moves a
single-submodule task off a superproject line when it starts. Flow mode now
changes round budgets only.

## Consequences

The rule is one sentence and holds everywhere: the row lands on the cursor's
line. A human who wants parallel work presses `L`, which they already had.

Cost: adding a task to a running line no longer forks it, so a human who
relied on the automatic fork has to press `L` before typing; and a submodule
task shows on the superproject line until the runner steps and moves it.
