# 247. Retry a mid-stream break once and bill the round it lost

Date: 2026-12-31

## Status

Accepted. Amends [125](0125-why-answers-stream-and-the-wait-is-read-as-ttft-and-tpot.md)
and [233](0233-wait-a-minute-out-before-a-lost-network-fails-a-row.md).

## Context

ADR 125 ruled that the loop retries only before the first content delta: once
an answer has started, a failure ends the round rather than sending a second
billed request. That reasoning was written while a round was a single
`complete` call, where a retry meant paying twice for an answer the person had
already read.

Streaming made the common failure a different one. A response body cut in the
middle — `provider: transport: error decoding response body`, the message
reqwest gives whenever the body stops — arrives *after* the endpoint answered
and the stream had started. So `first_seen` was true, the ladder in
`ask_with_retry` (seven waits, 63.5s, ADR 233) was skipped entirely, and the
row failed at once.

Two things went wrong with that:

- **The recovery was strictly more expensive than the retry.** The row failed
  as `Environment` (ADR 237), and the human pressed `R`, which re-asked the
  byte-identical request — the same prompt, paid for again — only after
  noticing the failure. Every automatic retry would have cost the same money
  and none of the waiting for a person.
- **The money the break cost was invisible.** The loop billed a round only
  when it held a `Completion`. A break mid-answer produced none, so the prompt
  the endpoint had already charged for left no bill, no gauge charge and no
  log line. A log read afterwards showed a row that stumbled for free.

ADR 125's own premise — a retry after content arrived pays twice for the same
round — is true, but `R` pays that too, and a break is not a second answer
being bought: it is the same request asked again because no answer arrived.

## Options considered

- **Leave it as ADR 125 decided.** Rejected: the most common transient failure
  in a streaming world was the one the ladder could not touch, and the
  recovery was a person pressing `R` for the same money.
- **Re-run the whole pre-delta ladder after a mid-stream break.** Rejected: the
  ladder exists to outlast an outage before anything was spent. After the first
  delta the prompt is already paid for, so a minute of waiting buys nothing a
  second request would not; and a break that repeats is the endpoint's, not
  the world's.
- **Retry any failure after the first delta, refusals included.** Rejected: a
  refusal or a decode failure is the endpoint's answer about this request and
  would come back the same. Only a broken wire is worth asking again.
- **Bill the lost round from an assumed usage.** Rejected: the provider's own
  count arrives in the last chunk, which is the chunk the break took. The
  prompt is billed at the loop's own estimate and the partial answer is not
  counted, and the note says so.
- **One extra request after the first delta, only for a transport failure, and
  the lost round on the bill.** Chosen.

## Decision

- `ask_with_retry` treats a failure after the first content delta as its own
  case: when `retryable_broken_stream` says so (`ProviderError::Transport` and
  nothing else) and no mid-stream retry was spent yet, it asks again once,
  after `retry_delays_ms[0]`. A second break, a refusal, an empty response or a
  decode failure ends the round as before. The pre-delta ladder is unchanged.
- The retry is written both to the live line and to a durable notice, and it
  says the round it lost is on the bill.
- `round_began` is reset to the moment the second request goes out, so the
  answer that lands is measured against the request that carried it.
- The second request is a request like any other: if it too breaks before its
  first delta, the ladder of ADR 233 applies to it unchanged.
- `bill_lost_round` charges the lost round: `up` is the loop's own estimate of
  the prompt, `down` is zero, images are counted, and the note is
  `answer cut mid-stream: prompt counted at the loop's estimate, partial answer
  not counted`. It is stamped, named for the house and the model, and charged
  to the `Gauge` like any other round. The meter is deliberately not taught
  from this figure: a sample the round made up would move every later
  estimate.
- A oneshot row benefits from both halves; its `queue.fail` classification is
  unchanged, since a oneshot row keeps its conversation inside the call that
  runs it (ADR 237).

`docs/architecture.md` names the one post-delta retry beside the ladder.

## Consequences

A wire cut mid-answer costs one round's prompt and no human attention: the row
asks again once and finishes. Two breaks in a row fail the row, and the human
pressing `R` is then the only recovery.

- The bill shows a `cut mid-stream` line whose prompt figure is an estimate
  rather than the provider's count; its down figure is zero. Both are stated in
  the note so it is not read as an invoice.
- That estimate enters the row's totals, the oneshot ceilings and the spend
  windows, so a row that breaks repeatedly stops at a ceiling it would not have
  reached while the breaks went unbilled.
- `pearl-runner`'s meter never learns from a cut round, so a long run of them
  leaves the calibration where it was.

Cost: a row that breaks mid-answer pays for one prompt it discards, on top of
the one that finishes it, and the bill for that prompt is the loop's estimate
rather than the endpoint's count.
