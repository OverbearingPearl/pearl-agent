# 231. Tell the human what a normal row is doing

Date: 2026-12-30

## Status

Accepted. Amended by
[251](0251-keep-progress-updates-interactive-and-language-rules-on-visible-prose.md).

## Context

A normal row runs FreeHand's one-loop shape and, by ADR 155, does not replay
its earlier `reasoning_content` on later requests. Reasoning is kept for the
human and for cost, but the next request sees only the assistant's prose and
tool calls. A model that thinks for pages and then calls a tool without writing
a sentence loses its own conclusions between rounds: in the 182-round
`deepseek-flash` row on 2026-12-30, the model wrote no user-facing prose while
it spent 50 minutes and 82 rounds re-deriving the same oneshot endpoint design
before its first edit. The human saw tool calls and the final answer, not the
findings or decisions in between.

FreeHand's interactive sessions already solve this with `progress_updates`:
a static paragraph asks for one short sentence before the first tool call and
at key moments, and a bounded harness reminder nudges a row that has gone
quiet. The update rides the same response as the next tool call; the web
surface renders it as assistant text and leaves reasoning out of the
conversation UI.

## Options considered

- **Replay the reasoning so the model remembers its own plan.** Rejected: it
  is the cost ADR 155 was written to avoid, and the human still wants the
  short version, not the whole thought.
- **Keep the final answer as the only user-visible output.** Rejected: a row
  can work for an hour before it has one, and the model still loses its own
  conclusions between tool calls.
- **Spend a round asking a model whether to split or what to report.** Rejected:
  it taxes every ordinary task, and the split case is decided from the shape
  of the text locally.
- **Ask for short assistant prose beside tool calls, remind a silent row, and
  show that prose in the report.** Chosen. It follows FreeHand's interactive
  default while keeping the no-reasoning-replay rule, and the reminder rides
  the next request instead of starting its own round.

## Decision

- The normal prompt carries FreeHand's progress-update paragraph as a static
  block. It asks for one short sentence before the first tool call and at key
  findings, direction changes and blockers; it asks for findings, decisions
  and next steps rather than internal deliberation, in the person's language,
  beside the next tool call.
- A normal row counts consecutive tool-call replies with no assistant prose.
  After five silent replies, or after sixty seconds without prose, it appends
  one harness reminder to the next request, at most three times; a reply with
  prose resets both the wait and the budget. The reminder never starts a round
  of its own.
- The assistant's prose on a tool-call round is logged as the assistant entry's
  content (not a placeholder) and kept in the bill's first turn, so it survives
  replay and is available to the report.
- The report shows that prose by default on the round line; opening the round
  with `T` still lays out the full `said`, `call` and `result` blocks.
- Reasoning is still not replayed. Oneshot rows keep mini-swe-agent's prompt
  and control flow unchanged.

## Consequences

The human sees what a normal row found and decided while it is still working,
and the next request carries the model's own one-sentence update, so it is less
likely to re-derive the same design from scratch. The prompt grows by one
static paragraph, shared by every normal row and stable for prefix caching.
The reminder adds a short user note only when the row has actually gone quiet,
and at most three times per silence.

Cost: the normal system prompt is longer by the progress paragraph, and a
model that follows it writes a few more output tokens per round. A row that
goes quiet can carry up to three short reminder notes. In exchange the row
leaves a human-readable trail and the model gets a cheap memory of its own
plan without replaying the full reasoning.
