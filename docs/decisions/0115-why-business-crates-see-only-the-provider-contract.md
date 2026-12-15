# 115. Why business crates see only the provider contract

Date: 2026-12-15

## Status

Accepted

## Context

The first provider split put the contract and the OpenAI-compatible wire in
two crates, but the runner still imported the wire's refusal classifier and
the executables constructed protocol-specific providers directly. More wires
(OpenAI Responses, Anthropic Messages, Gemini generateContent) multiply those
edges, and a business crate that names a wire cannot be tested or reused
without it.

## Options considered

- **Let every caller depend on every protocol crate.** Simple locally, but the
  runner and every executable accrete wire dependencies and each new protocol
  edits more places.
- **Put a default implementation in `pearl-provider`.** The contract would
  depend on every wire it is meant to abstract, so a new protocol changes the
  contract crate and cyclic pressure follows.
- **Separate contract, wires, and a selection facade.** `pearl-provider` keeps
  the trait and neutral types; one crate per wire implements it;
  `pearl-protocols` chooses a wire and returns a provider. Business crates
  depend only on the contract, executables on the contract and facade.

## Decision

`pearl-protocols` is the selection facade in the `pearl-provider` workspace.
It owns the `Protocol` enum and a `Client<F>` provider that wraps the chosen
wire's `Houses`. Business crates such as `pearl-runner` depend only on
`pearl-provider`. Executables (`pearl-agent`, `pearl-chat`) depend on the
contract and the facade, never on an individual wire. Protocol-specific refusal
wording is classified into the contract's `RefusalKind` by the wire that knows
the wording; callers react to the neutral kind.

## Consequences

A new wire is added by creating its crate, adding it to `pearl-provider`'s
`protocols` layer and the facade, with no change to `pearl-runner` or the
neutral request types. The contract still carries the small `RefusalKind`
vocabulary that callers need for retry policy.

Cost: the facade is one more crate in the workspace and must be versioned and
released in step with the contract and every protocol; adding a protocol that
needs a new refusal reaction also extends the contract's enum.
