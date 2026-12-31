# 228. Start a retried row with a fresh conversation

Date: 2026-12-30

## Status

Accepted. Amended by [237](0237-retry-a-lost-network-by-going-on-and-a-failed-task-by-starting-over.md):
a row whose *world* failed goes on with its own conversation instead.

## Context

The cost review of row `7bf69e91` found that pressing retry did not start a
fresh conversation. Its first attempt ran 26 rounds and stopped without an
answer; the retry then replayed all 26 rounds and the duplicate task text at
the top of the request. The second attempt began at 43,745 tokens of context
instead of roughly 3,000, and every later round paid for the abandoned work
again. The row reached 104 rounds and 8.7M input tokens while still running.

The cause was structural: `step_task` appends the row's title on every run, and
`seed_messages` replays every log entry for the row's `context_tasks`. The log
is append-only and has no way to tell one attempt's entries from another, so a
retry could not drop the previous attempt without deleting history.

## Options considered

- **Delete the previous attempt's log entries.** Rejected: the log is the
  append-only record of what was spent and said, and rewriting it loses audit.
- **Delete or rewrite the row's transcript file.** Rejected: normal-row replay
  is rebuilt from the log, not read back from the transcript file, so this
  would not stop the old rounds from coming back.
- **Give each row an attempt number and filter replay by it.** Chosen.

## Decision

- `Node` carries `attempt: u32`, zero by default and serialized only when
  non-zero. `Queue::retry` increments it when the row is queued again.
- Log entries carry an optional `attempt: u32`, zero when absent so old logs
  read as the first attempt. The runner sets `Store::in_attempt` from the row
  before it appends the title, steering and every round of that run.
- `Runner::seed_messages` keeps an entry only when its attempt equals its
  row's current attempt. Entries of other rows on the line are still read at
  their own current attempts, and settled rows still collapse to handovers.
- The row's cumulative cost ledger and the bills in the log are not erased:
  the money was really spent and remains visible to the total ledger and
  telemetry. They are simply not replayed as conversation.

## Consequences

- A retry starts with the line's prior settled handovers and one copy of the
  task, not the failed attempt's tool rounds or duplicate title.
- A first run is unchanged: both the row and its old-log entries are attempt
  zero.
- A restart that resumes a row without a human retry keeps the same attempt
  and still resumes its conversation.

Cost: one `u32` on the node and one on task-scoped log entries, plus one map
lookup per entry while seeding a request.
