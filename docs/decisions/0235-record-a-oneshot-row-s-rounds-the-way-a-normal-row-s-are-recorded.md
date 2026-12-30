# 235. Record a oneshot row's rounds the way a normal row's are recorded

Date: 2026-12-31

## Status

Accepted

## Context

The report draws one round line for every row (`round N  <note>  <bill>`) and
the same blocks under `T`, so the two loops were already sharing a renderer.
What they were not sharing was what a round records.

A normal row records each round through the round helpers: the note comes from
`work` (the call the model asked for, or `answer <first sentence>` when it
answered), the round's `turns` come from `round_turns` (the words beside the
call, the call, and then the result written by `heard_round`), a failed tool
call marks the round with `mark_round`, and the tool time is added by
`add_time`. A oneshot row did none of that: its note was a clipped
`bash: "command"` string built in the loop, its `turns` were empty (so the
`├─ ` progress sentence never appeared and `T` opened a round with nothing
under it), its tool result was counted as characters but not stored on the
round, a non-zero exit left no `✗ code` mark, and the tool time never reached
the bill. Two rows in the same report therefore showed the same kind of work
in two different shapes, and which shape a human saw depended on which key they
had used to place the row.

Nothing about mini-swe-agent's control flow requires that: its own loop has no
report. The difference was in how the rounds were recorded, not in what the
loop does.

## Options considered

- **Leave the oneshot row's rounds as they are and say so.** Rejected: the
  report is one document about one queue, and a reader cannot be asked to
  remember which shape belongs to which row kind. A failed round with no mark
  is also a reading the human loses.
- **Give oneshot rows their own number format or their own line shape.**
  Rejected: the inconsistency is the problem, not a design.
- **Record oneshot rounds through the same helpers as normal rounds.** Chosen.

## Decision

- A oneshot row's round note is `work(&completion, ..)` over its bash call,
  not a hand-built `bash: "<json>"` string.
- Its round carries `round_turns`, and each observation joins the round's turn
  through `heard_round`, so the progress sentence is drawn under the round line
  and `T` opens the same `said`, `call` and `result` blocks as a normal round.
- A bash call that did not do what was asked marks the round through
  `mark_round`: a non-zero exit as `✗ <code>`, and a call the harness could not
  run (timeout, refused spawn) as the refusal's own words.
- The round's tool time is added by `add_time`, so the readings add up.
- `Queue::note_tool_output` is removed: the observation now enters the round
  through `heard_round`, which counts the characters itself.
- What a oneshot row does not change is its control flow: mini-swe-agent's
  prompts, its single `bash` tool, its JSON observations and its ceilings. A
  round is still one request, and the row still settles inside itself (ADR
  186). Only what each round records is shared.

## Consequences

Both row kinds draw one kind of round line, and `T` opens the same blocks on
either, so the report reads the same however the row was placed.

Cost: a oneshot row's bill now carries its turns and its result text, so a
settled oneshot row's log and memory hold the observations it already kept on
the wire; the report draws a few more rows under `T` on a oneshot row, and the
note is no longer clipped at 80 characters in the loop because the pane fits it
to the window instead.
