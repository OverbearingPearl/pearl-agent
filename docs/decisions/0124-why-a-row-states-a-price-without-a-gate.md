# 124. Why a row states a price without a gate

Date: 2026-12-20

## Status

Accepted. Amends [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

ADR 121 removed the first-round plan block with the rest of the old prompt
scaffolding: the plan was enforced as a gate, a missing one cost a retry round,
and the runner injected price reminders every round. The human-facing promise
went with it, and the report has shown `promised nothing` since. That was too
much: an estimate is how the human compares a row's spend with what it said,
and the round-level estimate added later is not a task-level promise.

## Options considered

- **Restore the gate and retry round.** Blocks work, adds a round to every
  unpriced row, and re-creates the prompt churn; rejected.
- **Leave no task-level estimate.** The user is asked to guess whether a long
  run is normal; rejected.
- **Make the estimate optional, non-blocking and calibrated.** Chosen. A
  short `plan` block beside the first tool call or answer is parsed into the
  row; a missing block is not retried; the row's prior settled rows give the
  next one a price anchor; handover states promised versus spent.

## Decision

The ground asks for one short `plan` block with rounds, tokens and minutes near
the start; it is explicitly not a gate and never pauses the work. The runner
parses it once, stores it on `Node.plan`, strips the block from the answer
(the price belongs above the bills, not in the prose), and does not retry a
missing plan. A plan-only answer continues the loop instead of settling empty.

The existing TUI `promised` line and the settled-row ledger are the contract:
`facts::price_anchor` reads the last settled rows' actual rounds, tokens and
minutes and, when priced rows exist, their promised-versus-actual medians; it
appears only in the first round's tail status line. `facts::handover` carries
the row's promise beside what it spent. The duplicate unused `Queue::priced`
path is removed; `Queue::settled` is the one ledger.

## Consequences

A row shows `promised ~N rounds, ~T tokens, ~M min` in the report without
paying a gating round or a prompt correction. Estimates can improve across
rows through the compact anchor, while the context prefix stays stable (the
anchor lives in the tail status line, only on the first round).

Cost: the ground prompt gains one short paragraph, and a model that places
the plan inside its final answer has that block stripped before display.
