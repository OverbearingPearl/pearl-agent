# 186. Make aggressive run without a human and let a oneshot row finish inside itself

Date: 2026-12-27

## Status

Accepted. Amends [129](0129-why-the-round-limit-opens-the-row-the-answer-named-and-why-pearl-s-own-rows-are-drawn-dim.md)
and [169](0169-bound-a-row-at-32-rounds-and-continue-only-at-the-hard-limit-or-dispatch.md).
Amended by [187](0187-keep-the-soft-nudge-and-hand-the-row-back-at-the-hard-limit.md):
an aggressive row keeps the soft nudge and only the hard limit hands the row
over; oneshot rows are unchanged. Amended by
[204](0204-let-a-next-block-say-whether-its-move-is-needed.md): a block marked
`need: no` leaves its move as an offer even in aggressive mode.

## Context

A `line:pearl-agent` run in `aggressive` mode interrupted its own work again
and again. Rows ended at 22, 24, 26 and 31 rounds with a `next` block whose
first move was still an offer, so the human had to type "继续" and, when the
block named a choice, "你来决定". The human's clue was that thinking effort
was set to `max`; the log shows effort was not the cause. Effort changes how
long the model thinks and how much it writes. A refused effort word already
falls back to `auto` for that row and retries without a human, and nothing in
the runner branches on effort to stop a row.

Three harness decisions caused the interruptions:

1. `aggressive` derived `(round_soft, round_hard) = (16, 32)` and told the
   model at round 16 to "start concluding". The model obeyed by writing a
   summary and a `next` block long before the work was done.
2. Only a row at its hard limit or a dispatch continuation turned its first
   `next` move into the next row. Any ordinary answer from an aggressive row
   left the move as an offer and waited for the human, which is ADR 129's
   cautious contract rather than the YOLO behaviour the human asked for.
3. `ask` and `request_image` always parked the row and waited for a human,
   even in aggressive mode, so the model could not decide a question itself.

Separately, the new oneshot row needs the opposite trade: it must settle
inside its own row, opening no rows and dispatching nothing except its merge
back to the baseline, and its own ceilings must be the only harness limit that
stops it. When the human leaves the round and spend ceilings at infinity, a
oneshot row must keep working until the model finishes or the network fails.
When no cost reading exists, the surface cannot name a spend unit; the human
still needs two real numeric ceilings -- rounds and fresh uplink tokens with
cache excluded -- rather than ladders or a guessed currency.

## Options considered

- **Keep aggressive cautious at heart and only tune the soft prompt.**
  Rejected: the human still has to press "继续" for every ordinary `next`
  move, and a question still stops the row.
- **Make aggressive ignore every limit and never open a separate row.**
  Rejected: one unbounded row loses the handover and the 32-round cap that
  keeps a runaway chain visible, and a oneshot row is the one that is meant
  to stay in place.
- **Let aggressive take its own next move and decide its own questions, while
  keeping the 32-round row cap as a handover point.** Chosen. Any answer's
  first `next` move opens the next row; the loop, not the human, keeps the
  work moving. The hard cap still ends one row after 32 and hands the named
  move to the next row, so the chain stays visible and cancellable.
- **Let a oneshot row keep working inside itself, bounded only by the ceilings
  the human typed.** Chosen. It is the same loop's own continue, not
  `continue_after`, and the queue refuses every dispatch, split and
  continuation that would open another row.
- **Expose a spend ceiling even without a cost reading.** Rejected: an amount
  with no unit cannot be checked and would either false-stop or never stop.
  Rounds and fresh tokens are exact counts the runner already has.

## Decision

Aggressive rows drop the soft "start concluding" nudge
(`round_soft = usize::MAX`) and keep the 32-round hard cap. After every
ordinary answer, the runner takes the first move of its `next` block and calls
`queue.continue_after`, completing the row without the block; the new row
carries the line's history like every continuation. Aggressive also answers
its own `ask` and `request_image` tool calls instead of parking the row, and
the status line tells the model not to hand a decision back and, when the work
is unfinished, to end with a `next` block naming the first move. A row is
still never opened without a named move: an answer with no block is the
model's statement that the task is finished. Cautious keeps `(8, 16)`, offers
its moves, and still waits for a human.

A oneshot row is fixed to the aggressive pace but settles inside its own row.
`step_task` derives `(usize::MAX, words.rounds.unwrap_or(usize::MAX))` for it.
When an answer leaves a gap or names a move, the loop appends a harness
instruction and asks again **in the same row**; `ask` and `request_image` are
answered by the harness; `queue.dispatch_to_line`, `place_split_from` and
`continue_after` refuse a oneshot source so no row or dispatch can open, while
a merge back to the baseline remains allowed. An answer with neither a gap nor
a move completes the row. Provider and network failures still fail the row,
the one interruption the contract allows.

The oneshot page carries model, effort, window, ttl, rounds, fresh tokens and
-- only when a cost unit is known from the settings, live balance or a rate
card -- spend. Rounds and tokens are typed positive integers; spend is a typed
positive decimal (up to nine fractional places) with a currency or `credits`
unit. Empty input, `0`, a negative number and the infinity words (`∞`, `inf`,
`infinity`, `unlimited`, `none`, `-`) all mean positive infinity, and all
ceilings start there. Invalid input is refused and kept in the prompt. Spend
is never converted between units: a reported USD invoice counts only against a
USD ceiling, and a card estimate counts only when house, model and currency
match. A bill that cannot be priced is not guessed at; it does not false-stop
the row unless the known share already reaches the ceiling. Fresh tokens sum
`bill.added`, falling back to uplink minus cached for older bills.

## Consequences

Aggressive now behaves like YOLO for ordinary work: the model takes its own
next move, answers its own questions and keeps opening continuation rows,
while the 32-round cap still bounds each row and keeps the handover visible.
The cost is more automatic rows and the fresh prefix each one pays. Effort is
orthogonal: `max`, `high` and `low` use the same continuation path, so raising
or lowering it changes latency and token volume, not whether the loop stops.

A oneshot row with infinite ceilings finishes by itself or fails on a provider
error. It opens no line and dispatches nothing but its merge back to the
baseline, so a human who asked for one row gets one row. When no cost reading
exists, the page offers rounds and fresh tokens instead of an uncheckable
amount, and the human types the exact number rather than picking a rung.

ADR 129's "only the hard limit continues itself" and ADR 169's aggressive
`(16, 32)` with a soft conclusion are narrowed: the hard limit still hands over
a named move, but aggressive now takes every named move and the soft nudge is
gone. Cautious keeps both records' behaviour.

Cost: more automatic aggressive rows with a fresh prefix each, one extra
harness nudge inside an unfinished oneshot row, and typed ceiling validation in
place of a fixed ladder.
