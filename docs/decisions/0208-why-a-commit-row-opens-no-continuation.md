# 208. Why a commit row opens no continuation

Date: 2026-12-28

## Status

Accepted. Amends [207](0207-why-the-ceiling-continues-a-row-and-an-answer-does-not.md)
and [196](0196-leave-a-row-s-uncommitted-paths-to-the-next-row-on-its-line.md).

## Context

A commit row is a hand-off, not a task: Pearl opens it only to commit the
paths another row left uncommitted, and it runs a short budget (2 soft / 4 hard
rounds, lowered effort; ADR 196). The ceiling-continuation rule (ADR 207) did
not know that kind existed. In the log a commit row cut off at its four-round
ceiling opened `Continue "Commit the 1 path(s) row #27 left uncommitted: …"
after it reached its round limit`, and `Queue::continue_after` carries no
`commit_of` (nor the lowered effort), so the continuation ran as an ordinary
aggressive row: 32 rounds, high effort, no commit-row prompt, ending after 31
rounds and about a million prompt tokens with "the commit was already done in
the previous round". The row cost more than the work it continued.

Nothing needed the continuation: a commit row is never blocked again, so the
blocked row runs next whether or not the commit landed (ADR 196).

## Options considered

- **Let a continuation inherit `commit_of` and the lowered effort.** Still
  opens as many as fifteen four-round commit rows across the 64-round chain
  budget, each repeating a one-call hand-off the model just burned.
- **Stop aggressive flow from continuing at all.** Would lose the cut-off
  work-row handover that works; the problem is the commit row's identity, not
  the handover.
- **A commit row opens no continuation.** Chosen: the short hand-off budget
  ends the row, and the blocked row runs next either way.

## Decision

The runner's ceiling block skips a row whose `commit_of` is set, and notes on
it `round ceiling N reached; a commit row runs a short hand-off and opens no
row after it`. `Queue::continue_after` refuses a commit row with
`QueueError::CommitRow`, mirroring `QueueError::Oneshot`, so no caller can
hand a commit row's continuation a full row's budget. Ordinary work rows keep
the ADR 207 rule unchanged, in aggressive flow as before.

## Consequences

Aggressive flow still continues a cut-off work row on its own line; commit
hand-offs stay four rounds long and stop there. The blocked row leaves the
uncommitted paths to itself when the commit row could not land them, exactly
as a commit row that hit its ceiling before this change did.

Cost: a commit row stuck at its four rounds no longer gets a fresh
continuation to retry the commit; the next row on the line runs over the
uncommitted paths instead.
