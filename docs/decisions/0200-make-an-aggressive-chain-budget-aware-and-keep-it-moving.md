# 200. Make an aggressive chain budget-aware and keep it moving

Date: 2026-12-28

## Status

Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md)
and [188](0188-budget-an-aggressive-chain-instead-of-capping-each-row.md).
Cautious dispatch continuations remain unconditional under
[167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md)
and [181](0181-cap-the-ping-pong-at-a-fixed-number-of-rounds.md). Amended by
[201](0201-only-a-workline-is-never-a-dispatch-target.md): the chain budgets
and repeated-title counter are removed; aggressive chains stop on structural
repeats instead. Amended by
[202](0202-let-a-settled-dispatch-wake-its-continuation-and-refuse-a-repeated-failed-action.md):
a continuation now also refuses a move whose concrete action this chain already
failed with no tracked progress.

## Context

Aggressive mode is meant to behave like YOLO: the model decides its own next
move and keeps going without asking a human to type "continue". Measuring a
multi-line run exposed four ways that promise still broke.

1. **The chain budget reset at every split.** `chain_spent` walked only
   `opened_after`. A fan-out child has `split_from` and stands on another
   line, not `opened_after`, so its bills were invisible from the next row.
   The budget could therefore be spent again and again across submodule
   batches.
2. **An aggressive dispatch continuation ignored the budget.** Dispatch
   continuations were unconditionally allowed to turn their first `next`
   move into another row. With off-chain members unseen, a batch whose
   members had already spent the aggressive budget could still open one more
   ordinary row, making the budget advisory rather than authoritative.
3. **A row could stop just short of moving.** When an aggressive answer
   ended with a `next` block containing `left:` but no concrete move, the row
   completed and waited for a human to type "continue". That was an
   interruption the model itself could have avoided.
4. **The same move could repeat without bound within the budget.** A model
   that kept naming the exact same next move opened row after row with the
   same title, spending the chain without progress. The status line also
   still promised that the chain would take the next move even after the
   budget was spent, and self-answered `ask` / `request_image` reasons were
   discarded instead of being recorded.

## Options considered

- **Bound each row independently.** Rejected: it is the per-line accounting
  that let a chain split into fresh budgets.
- **Let dispatch continuations continue unconditionally.** Rejected: the
  off-chain batch is part of the same aggressive chain, so exempting its
  continuation lets the chain jump past its budget.
- **Hand a missing next move back to the human immediately.** Rejected:
  aggressive mode exists to avoid that keypress. A bounded nudge is enough
  to ask the model for a concrete move without looping forever if it refuses.
- **Keep opening rows until the token budget runs out when a move repeats.**
  Rejected: repeating the same title is a concrete loop signal, and spending
  the rest of the budget on it wastes the chain.
- **Detect semantic loops across paraphrased titles.** Rejected: it needs a
  model or heuristic that is not reliable. Exact trimmed title repetition is
  cheap and deterministic.
- **Persist a separate batch ledger in the runner.** Rejected: the queue
  already links rows with `opened_after`, `split_from` and `dispatch_group`;
  a deduplicated walk over those links is sufficient and does not add a
  second source of truth.
- **Deduplicated chain walk, budget-gated continuations, bounded no-move
  nudge, exact-title repeat guard, and truthful status/notices.** Chosen.

## Decision

`Runner::chain_spent` becomes a deduplicated worklist walk. Starting at the
row, it follows `opened_after`, and for every visited node with a
`dispatch_group` it adds all non-continuation members of that group. It sums
each node's round count and uplink tokens, caps the walk at 512 nodes, and
uses a visited set so shared links are counted once. A row reached through an
off-chain batch therefore contributes to the same aggressive budget as the
row that opened it.

In aggressive mode `chain_open` now gates every automatic continuation,
including a `dispatch_continuation`: once the chain has spent 32 rounds or
400,000 uplink tokens, the continuation completes with its next move as an
offer instead of opening another row. Cautious dispatch continuations stay
unconditional as ADR 167/181 require. Batch members still never self-continue
(ADR 189).

An aggressive ordinary row whose next block names only `left:` and no concrete
move is nudged in place at most twice, while the chain is open and before the
hard ceiling. The runner records `aggressive nudge n/2`, appends a harness
note naming the left work and asking for one concrete move or a plain finish,
reloads the messages and continues the same row. After two nudges it
completes with the original offer.

Before taking a next move in aggressive mode, `chain_title_count` walks the
row's `opened_after` chain (up to 64 rows) and counts rows that already carry
the trimmed title the move would create. If two rows already have it, the
runner records that the chain stopped, leaves the move in the answer as an
offer, and completes the row rather than opening a third identical row.
Coordinator dispatch continuations are exempt: a multi-submodule round
legitimately names the same task again, and the `DISPATCH_ROUNDS` cap remains
the bound for that ping-pong (ADR 181/189).

The aggressive status line now asks `chain_spent` before describing the
budget. While open it keeps the existing wording; once spent it says the
chain has spent its budget and that the next named move will be offered
rather than taken. Finally, self-answered `ask` and `request_image` calls in
aggressive or oneshot rows record their question or reason as a notice
(`ask (self-answered): ...`, `request_image (self-answered): ...`) instead
of dropping the text.

## Consequences

An aggressive chain's budget now covers the whole chain, including split
children that stand on other lines and the continuation that reviews them.
Splitting into submodules can no longer reset the budget or let a batch open
one extra round after the budget is gone.

An aggressive row that names left work without a move gets up to two
in-place chances to name one, so the common "I summarized but forgot the
block" case no longer requires a human keypress. If the model still names no
move, the bounded nudge hands the row back with its offer intact. A model
that repeats one exact move stops after two rows with the move left as an
offer instead of consuming the whole budget on the same title. The status
line tells the model the truth about the remaining budget, and self-answered
tool calls leave an audit trail.

Cost: `chain_spent` runs a bounded queue walk both when composing the status
line and when deciding continuation, and the no-move nudge can add up to two
model calls inside one row. The repeat guard catches only exact trimmed title
matches, not paraphrased loops; the token budget and the dispatch round cap
remain the backstops for those. Coordinator continuations are exempt from the
repeat guard, so a capped multi-submodule ping-pong still runs all eight
rounds. Cautious dispatch continuations are intentionally left unchanged, so
the aggressive budget is not a global continuation rule.
