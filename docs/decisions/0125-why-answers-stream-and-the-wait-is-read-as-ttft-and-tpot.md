# 125. Why answers stream and the wait is read as ttft and tpot

Date: 2026-12-20

## Status

Accepted. Supersedes [116](0116-why-gemini-starts-with-generatecontent.md). Amended by [126](0126-why-stream-is-the-provider-s-one-method.md), and by [247](0247-retry-a-mid-stream-break-once-and-bill-the-round-it-lost.md) on the failure after the first delta: that one is asked again once.

## Context

The provider contract returned one `Completion` from `complete`; ADR 116
recorded that Gemini spoke `generateContent` first and left
`streamGenerateContent` for a streaming contract. A round's only time reading
was `ms`, the human's whole wait from before the fold and any retry, so a
slow round could not be told apart into waiting for the first token and
producing the rest. The dashboard showed per-round latency and throughput, but
throughput counted prompt tokens and waiting together and read as if it were
generation speed.

## Options considered

- **Keep whole answers and derive tpft from `ms / down`.** Rejected: it folds
  prefill, retries and the fold into every output token, so the number is
  biased and not comparable across rounds.
- **Stream only the default OpenAI-compatible wire first.** Rejected for this
  round: behaviour would depend on the endpoint a person happened to pick, and
  every wire lives in one workspace that moves together.
- **Add a streaming contract implemented by all four wires.** Chosen:
  `Provider::stream` takes a callback for `Delta::Text`, `Reasoning` and
  `ToolCall` fragments and still returns the whole `Completion`, so the
  runner's round, bill and log shapes do not change. The trait's default
  answers whole through `complete`, so mocks and wires without deltas need not
  change. `pearl-provider::sse` owns the shared event frame; each wire owns
  its payload reassembly and offline SSE fixtures.
- **Put per-round timing in the status bar.** Rejected: the status bar is the
  session's glance, not one round's diagnostic. It shows the session's mean
  `ttft` and `tpot` once a streamed round exists, as the lowest-priority
  items so a narrow window drops them first. The in-flight round line in the
  report carries the live reading: `first 0.8s` joins `3s so far` when the
  first delta lands. Telemetry's Flow card carries the means and the curves.

## Decision

Every wire streams. `stream` forces its streaming path regardless of
`request.stream`; `complete` keeps its old behaviour and still refuses
`stream=true` on the wires that refused it. A server that answers a streaming
request with `application/json` is read as one whole completion with no
deltas. `Cost` grows `ttft_ms` and `gen_ms` as `Option<u64>` sums over the
rounds that streamed: the first is the wait to the first non-empty delta, the
second the span from that delta to the last. `None` means unmeasured (a log
written before streaming, or a wire answering whole) and is left out of
averages rather than counted as zero. TPOT is `gen_ms / down` in ms/token;
the session mean is taken from the Gauge's measured charges.

The runner retries only before the first delta; once content has arrived a
failure ends the round rather than sending a second billed request. Amended
2026-12-31 by [247](0247-retry-a-mid-stream-break-once-and-bill-the-round-it-lost.md):
a broken wire after the first delta is asked again once, and the round it lost
is billed. The
timeout stays per attempt (`REQUEST_TIMEOUT_SECS`) and cancellation keeps its
existing semantics (the completion is awaited and billed, then the answer is
discarded if the row was halted). `btw` streams on the same helper. Incremental
answer text is carried by the contract but not rendered yet; the report's
in-flight line and the dashboard are the visible changes.

## Consequences

The flow card says `ttft` and `tpot` with measured values or `—`, and its
curves include `ttft` and `tpot`; the old mixed `speed` reading is gone. The
status bar shows the session means when present. A provider that ignores
`stream` still works with no timing, and old logs replay with unmeasured
rounds.

Cost: each wire carries its own SSE reassembly state machine and fixtures;
Gemini tool-call ids generated across streaming chunks count calls in arrival
order rather than the part index of a whole response; a streamed round still
waits for the whole answer to settle the row, so the human's gain is the
first-token reading, not early cancellation; and answers are still written to
the log whole at the round boundary.
