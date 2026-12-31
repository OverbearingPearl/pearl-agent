# 235. Retry a lost network by going on and a failed task by starting over

Date: 2026-12-31

## Status

Accepted.

## Context

ADR 228 made every retry start a fresh conversation: the attempt number rises,
`seed_messages` keeps only the entries of the current attempt, and the row's
task is written again. That answered the cost review — a row that had spent 26
rounds and 8.7M input tokens replayed all of it, and paid for it twice — but
it was written for a row whose *work* failed.

A row can also fail because the *world* failed. ADR 233 lengthened the backoff
ladder to seven waits and 63.5s, after which a lost socket still fails the
row. When the network is simply gone — a laptop lid, a lift, a hotel — the
human waits for the signal to come back and presses `R`. Under ADR 228 that
key then threw away every round the row had already run: the request that
failed was the request the next round makes, but the retry made it from
nothing, at the price of the whole conversation. Pressing `R` three times over
a flaky afternoon left three attempts' bills in the log and one attempt's
context in the request.

The two failures also differ in what the next request should say. A row that
failed at its work has a mistake worth naming: the model does not repeat one
it was never told about, and the fresh attempt has no other way to hear it.
A row that goes on with its own conversation already has everything: its
earlier rounds are in the request, and the round that failed is the one it
re-asks. `ask_with_retry` already relies on exactly that, re-asking a lost
socket seven times with the request byte for byte unchanged.

## Options considered

- **Leave `R` as ADR 228 wrote it.** Rejected: the only manual recovery from a
  lost network discarded the work of every earlier round, so the longest and
  most expensive rows were the ones a human could not save.
- **Keep both kinds of failure on `R` and carry a failure note in both
  cases.** Rejected for the resumed case: the note would be a `User` turn the
  model has to read before re-asking a request it already has, and it would
  break the byte-identical prefix that the provider's prefix cache and
  `ask_with_retry`'s own ladder both rest on. It also tells the model a thing
  the conversation already tells it.
- **Tell the model nothing in either case.** Rejected for the fresh attempt: a
  `format error` or a `Refused` that ends an attempt is not visible in the new
  conversation's messages, which start at the task, and a model that is not
  told tends to walk back into the same wall.
- **Classify on the error text at retry time.** Rejected: `Node::error` is a
  string written for a human, and matching phrases on it would drift from the
  runner's own `retryable_provider_error` the first time a message changes.
  The runner knows the failure when it fails the row, so it records it there.
- **Classify by failure kind, resume the world's failures, restart the work's,
  and carry one line only on the restart.** Chosen.

## Decision

- `FailKind` is `Environment` or `Task`. `Queue::fail` records `Task` and
  `Queue::fail_environment` records `Environment`; the normal-row loop fails a
  row with `fail_environment` when `retryable_provider_error` says the ladder
  could not outlast a failure the next request might not hit again.
- `Tree::retry` reads that kind. A `Failed` row whose failure was
  `Environment` **goes on**: `attempt` is unchanged, so `seed_messages` keeps
  every round the row ran, and a notice says the earlier rounds are kept. Every
  other retry — a failed task, a `Done` row, a `Cancelled` row — **starts
  over** as ADR 228 decided: `attempt` rises, steering is cleared, and the old
  rounds stay in the log for the record.
- A start-over carries one line into the fresh attempt, from
  `prompts::retry_note`: what failed, once, and that none of the rounds come
  back. It is taken from `Node::retry_note` by the runner when it writes the
  next request, so it is written once and never replayed again. A row that
  goes on carries nothing at all.
- `Node::task_logged` remembers that the current attempt's task is in the log
  already, so a run that goes on with an attempt — a resumed row, a restart, a
  row a lost network failed — does not put the task at the front of the
  conversation a second time (ADR 216).
- The failure note is a `Note` entry, which replay hands to the provider as a
  `User` turn. It is pinned by `tests/golden/retry-note.txt`.

## Consequences

A lost network costs the human one key press and no work: the row continues
from the round it stopped at, with the conversation it built. A row that
failed at its work still starts clean, and is now told in one line what the
attempt before it failed on.

- `R` no longer means one thing: on a failed row it depends on the recorded
  `FailKind`, which the surface does not yet show. A human who presses `R` on
  a row that failed with a lost socket gets the resumed behaviour, which is
  the one they wanted; the notice says so.
- A resumed row must still be safe to continue: the log stops at a clean
  boundary, because a round's tool calls are executed only after its request
  succeeded, so the conversation never ends in a half-answered round.
- One oneshot row keeps its conversation inside the call that runs it, so a
  lost socket fails it as a task failure and no resume is offered there.
- `Node` grows `fail_kind`, `retry_note` and `task_logged`, all
  `skip_serializing_if` empty, so an old snapshot reads back unchanged.

Cost: a resumed row re-asks the request that failed, so a row that fails for
hours pays for one request per press of `R`; and the classification is only as
good as `retryable_provider_error`, which must now describe "the world" as
well as "worth another go" — an endpoint that refuses the request itself is
still recorded as a task failure.
