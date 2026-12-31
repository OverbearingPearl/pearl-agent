# 244. Hold the row on a dispatch question and never route a row PEARL wrote

Date: 2026-12-31

## Status

Accepted. Amends
[236](0236-ask-the-human-before-a-draft-is-split-or-a-row-is-dispatched.md):
the dispatch question now blocks the row it was asked on, and a question
never outlives the row that carried it. Amended by
[245](0245-keep-the-line-of-a-row-waiting-on-an-answer-in-the-running-view.md):
a row stopped on a question is at work, so its line stays in the `running
lines` view.

## Context

ADR 236 gave the dispatch confirmation a question on the row and stopped the
row in `AwaitingInput`. The runner did not wait: it wrote the question with
`ask_dispatch` and returned `RowStep::Asked`, so the step ended there. Three
things followed, all of them visible in the running product:

- **The line kept running past the question.** The row was `AwaitingInput`,
  so `next_queued` skipped it and the line's next row was handed to a lane.
  Work on a line run out from under a question about where that work belongs.
- **The question outlived the row.** Nothing cleared `question` when a row
  finished, failed or was cancelled, so a question that was never answered
  stayed on the row and on the bottom line for good.
- **A row PEARL wrote was routed by its own title.** A commit row opens with
  `Commit the 1 path(s) row #68 left uncommitted: winnow; ...` and a resolve
  row with `Resolve merge conflicts: ...`. Those words are a list of paths,
  not a request to move the work, but the dispatcher read them exactly like a
  human's task. The live queue still held one such row: a commit row for the
  `winnow` submodule, stopped forever on `dispatch this row to line:winnow?`.

## Options considered

- **Keep the question non-blocking and clear it when the row settles.**
  Rejected: the line still runs the next row while the question stands, which
  is the half the human cannot repair afterwards.
- **Block the row but keep the three fields on `Node`.** Rejected as a shape,
  not as an idea: `dispatch_asked` / `dispatch_reply` / `dispatch_declined`
  are still the state, but only because the question is asked before any round
  runs and so cannot ride on the `ask` tool's steering.
- **Ask through the `ask` tool itself.** Rejected (as in ADR 236): a dispatch
  happens inside the runner before a conversation exists, so there is no turn
  for the answer to be steered into.
- **Hold the row for as long as the question stands, and route only what a
  human wrote.** Chosen.

## Decision

- `wait_for_dispatch` asks the question and stays on the row, polling the
  reply, until the human answers or the row is taken away. The line and its
  lane stay busy for that whole time, exactly as they do while a row waits on
  the `ask` tool: the rows queued behind the question do not run.
- A row taken away while its question stands is **declined**, not asked again
  on its next attempt. A question a human walked away from is not one to keep
  asking.
- A question never outlives its row: `complete`, `fail` and `cancel` clear
  `question` and `dispatch_asked`; `retry` also forgets `dispatch_reply` and
  `dispatch_declined`, so the new attempt is asked afresh; `resume_stopped`
  drops the dispatch flag with the question.
- `Queue::ask` (the model's question) clears `dispatch_asked`, so the answer
  to a tool question is never read as a routing decision.
- A row PEARL opened to commit another row's paths or to resolve a merge is
  never routed: `commit_of`, `commit_only` and `resolve` join the provenance
  that stops a row from being dispatched by its own text.
- The surface stops showing a question whose row is over, and `Esc` puts a
  question notice down for good instead of the next frame restoring it.

## Consequences

The question now blocks the work it is about: no row on the line runs until
the human answers, so the answer decides where the work is before any of it
has been spent. A question nobody answers ends with the row instead of
standing on the screen, and a commit or resolve row is never moved or split
because the file it touches is named after a submodule.

Cost: a dispatch question now holds a lane and a line for as long as it
stands, so answering it is on the critical path of that line's work, the same
way a row waiting on the `ask` tool already is. The surface keeps one more
piece of state (`asked_on_line`) to know which question it put on the line
itself.
