# 209. Why both flows share one round budget

Date: 2026-12-28

## Status

Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md),
[188](0188-budget-an-aggressive-chain-instead-of-capping-each-row.md),
[200](0200-make-an-aggressive-chain-budget-aware-and-keep-it-moving.md),
[206](0206-read-the-status-row-from-the-last-minute-s-worst-and-default-to-cautious-flow.md)
and [207](0207-why-the-ceiling-continues-a-row-and-an-answer-does-not.md).

## Context

ADR 169 halved the budgets to aggressive `(16, 32)` and cautious `(8, 16)` when
the continuation still depended on the model writing a `next` block: a short
row could stop the chain mid-work, so aggressive bought reach with a longer
row. ADR 207 bound the continuation to the objective ceiling cut and ADR 188
and 200 budgeted the chain (64 rounds, 400,000 uplink tokens), so the model no
longer decides whether a cut-off row goes on.

The log after aggressive was switched back on at 00:04 showed rows running 31
and 32 rounds as the norm, not the exception, and the soft nudge from round 16
stopping none of them. A round costs about ¥5, four fifths of it output
tokens; the extra 16 rounds per row were the spend. The ceiling continuation
gives aggressive its reach without the longer row, so the difference in the
row budget is rope nobody needs.

## Options considered

- **Keep aggressive `(16, 32)` and cautious `(8, 16)`.** Leaves aggressive
  buying the same reach twice: a longer row and an automatic handover.
- **Give cautious aggressive's `(16, 32)`.** Raises the cheap default instead
  of lowering the expensive mode.
- **Give both flows `(8, 16)` and let aggressive reach via the continuation.**
  Chosen: the budget is about when a row is asked to wrap up, the flow is
  about what happens at the ceiling, and the chain budget bounds the rest.

## Decision

`ROUND_SOFT = 8`, `ROUND_HARD = 16` in both flows; `round_budget` no longer
takes the flow. Aggressive keeps its own three things: it answers its own
`ask` and `request_image` calls, its status line tells the model not to hand
the decision back, and a row cut off at its hard ceiling opens the next row on
the same line (`queue::continue_after`). Cautious stops at the ceiling and
hands the line back to the human.

The chain fuse is 32 rounds and 1,000,000 uplink tokens. A 16-round row spends
roughly 400,000 to 500,000 uplink tokens, so the old 400,000 cap would have
tripped during the first row and the continuation would never have opened; a
two-row chain of 32 rounds at about 30k tokens a round fits in 1M, and the
round cap is the usual stop while the token cap catches an unusually fat row
sooner.

## Consequences

Both flows run the same ordinary row: 8 rounds of soft nudge, forced answer at
16. Aggressive reaches beyond one row only through the continuation, which
opens at the ceiling while the chain has budget, and the chain stops after at
most two 16-round rows (32 rounds) or 1,000,000 uplink tokens. Commit rows
keep their short hand (2/4) and never continue (ADR 208); oneshot rows keep
their typed ceilings. A realistic 30k-token-a-round aggressive row (tested in
`continue-tests`) still auto-advances at its ceiling, and a row at 80k
tokens a round spends the whole token cap in its own 16 rounds and opens no
continuation.

Cost: a long task now hands over every 16 rounds instead of every 32, so it
opens more continuation rows and pays the few rounds each continuation spends
re-orienting; the chain cap is the only bound on how many.
