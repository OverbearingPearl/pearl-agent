# 116. Why Gemini starts with generateContent

Date: 2026-12-15

## Status

Superseded by [125](0125-why-answers-stream-and-the-wait-is-read-as-ttft-and-tpot.md).

## Context

Gemini's native API offers two endpoints for the same turn:
`generateContent` returns one JSON response, and `streamGenerateContent`
streams chunks over SSE. PEARL's `Provider` contract currently returns one
`Completion` from `complete`; it has no event or stream type. The native
`pearl-gemini-generate-content` crate needs to ship a useful first wire today
without inventing a second interface that the runner cannot consume.

## Options considered

- **Implement `streamGenerateContent` and buffer the stream into one
  completion.** It adds SSE parsing and hides the latency benefit while
  making semantics depend on reassembly rules nobody consumes yet.
- **Add a streaming `Provider` contract now.** It would touch the runner,
  tests, and every protocol crate in the same change as the new Gemini wire.
- **Implement the non-streaming `generateContent` endpoint first.** It fits
  the current contract exactly; `streamGenerateContent` waits for a streaming
  contract.

## Decision

`pearl-gemini-generate-content` speaks only native `generateContent` at
`models/{model}:generateContent`. A request with `stream=true` is refused by
the provider before the network. `streamGenerateContent` is not hidden behind
a buffering adapter and will be added when the provider contract grows a
streaming API.

## Consequences

Gemini native calls return a whole completion, consistent with the rest of
the family. A caller that needs token-by-token output from native Gemini waits
for streaming support; the OpenAI-compatible Gemini endpoint remains available
through the chat-completions wire while the native streaming endpoint waits.

Cost: native Gemini cannot stream tokens today, and adding streaming later
means extending the contract and the Gemini crate with a second endpoint rather
than changing one URL.
