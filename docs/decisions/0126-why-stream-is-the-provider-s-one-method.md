# 126. Why stream is the provider's one method

Date: 2026-12-20

## Status

Accepted. Amends [125](0125-why-answers-stream-and-the-wait-is-read-as-ttft-and-tpot.md); supersedes [9](0009-why-one-provider-interface.md).

## Context

0.6.0 of `pearl-provider` carried `stream` beside `complete`: `complete`
returned one whole `Completion`, `stream` reported deltas through a callback
and returned the same shape, and the trait's default `stream` fell back to
`complete`. `pearl-agent` already called only `stream`. Every wire therefore
kept two request/parse paths, the wire-level `CompletionRequest.stream` flag
sat in the public contract, and a caller reading `complete` could not tell
that a streaming path, a fallback, or unmeasured timing was underneath.

## Options considered

- **Keep `complete` as a derived default method** calling `stream` with an
  empty callback. Rejected: it is a second entry that hides which primitive
  the caller is using, adds documentation and test surface, and would need a
  second breaking change later if removed.
- **Keep both as required wire methods** (the 0.6.0 shape). Rejected: two
  implementations per wire drift; parity tests exist only to catch that drift.
- **Make `stream` the only method and keep the whole request inside it.**
  Chosen: one contract, one implementation path per wire; a caller that wants
  only the final result passes an empty callback and says so at the call site.

## Decision

`Provider` has two methods: `stream` (required) and `house` (default). `stream`
hands each piece to `on_delta` and returns the whole `Completion`; there is no
`complete`. `CompletionRequest` loses its `stream` field; each wire's request
builder takes an internal stream flag instead. `Delta` is unchanged.

Each wire keeps the whole request and parser as an internal fallback inside
`stream`: when an endpoint refuses streaming (404/405, or 400/422 whose
message names streaming) or answers a JSON content type to a streaming
request, the wire sends one whole request (for Gemini, `generateContent`
instead of `streamGenerateContent?alt=sse`), reports no delta, and returns the
parsed completion. A fallback round has no first-token or generation timing,
so the dashboard and status bar treat it as unmeasured. Refusals other than
"streaming unsupported" keep their classification and are not retried as whole
requests. `pearl-protocols` keeps its protocol names; the Gemini crate keeps
its published name and documents both endpoints.

Callers that want one whole answer write `provider.stream(request, &mut |_|
{}).await`. Family mocks implement `stream` and ignore the callback unless
they exercise deltas.

## Consequences

One contract, one method to document, test, implement and mock; the runner and
`btw` need no change; `pearl-chat` changes its single call site from `complete`
to `stream` with an empty callback. Published provider versions (0.5.1,
0.6.0) stay on crates.io for pinned consumers; 0.x minor is breaking, so no
consumer is moved without an explicit upgrade. The migration note lives in the
provider README.

Cost: every whole-answer caller spells out an empty callback; a refused
streaming attempt can cost one extra HTTP request before the whole fallback;
whole-answer behavior lives inside each wire's `stream` rather than at the
trait surface.
