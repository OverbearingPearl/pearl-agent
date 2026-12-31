# 245. Keep the line of a row waiting on an answer in the running view

Date: 2026-12-31

## Status

Accepted. Amends
[244](0244-hold-the-row-on-a-dispatch-question-and-never-route-a-row-pearl-wrote.md):
a row stopped on a question is at work, so its line stays in the `running
lines` view.

## Context

`running lines` (`RowsShown::Running`) read a line as running when it held a
row in `NodeState::Running` and nothing else. A row stopped on the `ask` tool,
or on the dispatch question ADR 236 and ADR 244 gave it, is in
`AwaitingInput`: the runner is waiting on that row and holds its lane, and
nothing else on the line may run until the answer arrives.

Pressing `Tab` twice therefore hid the one line the human owed an answer on.
Unless the cursor happened to rest on that line (the cursor's line is pinned)
or it was the default line, the line -- and the question on it -- disappeared
from the queue, which is the opposite of what the view is for: it exists to
show what is at work right now, and a line blocked on the human is at work.

## Options considered

- **Leave the view as it is and rely on the question notice at the bottom.**
  Rejected: the notice says a question is open but not which work it holds,
  and the line cannot be reached with `Tab` or read beside its rows.
- **Widen the view to every unsettled row.** Rejected: a queued row is not at
  work, and the view would then hold nearly every line again, which is what
  the filter exists to cut.
- **Pin the line of every unsatisfied question in the UI, outside the queue's
  scope.** Rejected: the pin would have to be repeated in the surface, in the
  picker and in the jump keys, and the queue's own view would disagree with
  what the surface draws.
- **Read "running" as "at work": `Running` or `AwaitingInput`.** Chosen.

## Decision

- `RowsShown::Running` counts a line whose row is at work: `NodeState::Running`
  or `NodeState::AwaitingInput`. One helper (`at_work`) answers both readings,
  the per-line test and the one-pass list, so the two cannot disagree.
- This is the runner's own `halted` test read the other way round: the runner
  waits on `Running` and `AwaitingInput` rows alike, so those are the rows
  whose line is held.
- The wording the surface and the docs use for the view says "a row at work
  (running, or waiting on a question for the human)"; the view's own name,
  `running lines`, does not change.

## Consequences

A question now keeps its line in every view: `Tab` past the running view no
longer hides the work a question is holding, and the line can be reached and
read while the answer is pending. The line overview's counts, the frame's
running count and the row badges are unchanged -- they still read the row's own
state, and a waiting row still wears `?`.

Cost: the running view now shows a line whose only row is waiting on the
human, so the view's name (`running lines`) names one state the line may not
be in. That is the same reading `Queue::moving` already gave, which treats a
row in `AwaitingInput` as moving work.
