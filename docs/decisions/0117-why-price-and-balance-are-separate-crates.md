# 117. Why price and balance are separate crates

Date: 2026-12-15

## Status

Accepted

## Context

`pearl-money` had grown two different jobs under one library: rate cards,
discount rules and bill estimates, and account/key balance queries with their
own polling state. `pearl-agent` needs both, but `pearl-chat` only needs to
estimate the cost of one chat; making it depend on balance fetching would pull
account state and endpoints it never uses. The package name `pearl-money` also
already exists on crates.io and cannot be deleted, so abandoning it leaves a
permanent relic.

Balances and prices also answer different questions. A balance is a fact about
a house and an account or key, not about a model or a protocol; one house can
speak several protocols, and a protocol can serve many houses. A rate card is
a fact about a house and a model at a point in time.

## Options considered

- **Keep one `pearl-money` library.** Simple, but `pearl-chat` inherits balance
  fetching and the price crate keeps depending on `pearl-core` for `Cost`.
- **Create `pearl-price` and `pearl-balance` and retire `pearl-money` entirely.**
  Clean crate graph, but leaves the published `pearl-money` package unused.
- **Separate the libraries and keep `pearl-money` as a small CLI over both.**
  `pearl-price` and `pearl-balance` are shared libraries; `pearl-money` keeps
  its package name and becomes a binary named `pearl-money` with `price` and
  `balance` subcommands.

## Decision

The shared `pearl-money` workspace holds `pearl-price`, `pearl-balance` and the
`pearl-money` CLI. `pearl-price` owns rate cards, discounts, price snapshots,
bill estimates and amount formatting, and uses its own `Usage` input rather
than `pearl-core::Cost`. `pearl-balance` owns per-house balance endpoints,
parsing, fetching and optional live state, and stores a raw `Balance` instead
of a formatted string. `pearl-agent` depends on both libraries; `pearl-chat`
depends only on `pearl-price`; the CLI depends on both and resolves a balance
key through `pearl-provider` auth.

## Consequences

Price and balance can evolve independently and only the callers that need a
balance pay for its endpoint and state. The `pearl-money` package name is kept
and its CLI is installable directly. The new crates live outside the agent
workspace so both agent and chat can depend on them without depending on each
other.

Cost: one more shared workspace to version and release; the old `pearl-money`
library API is replaced by the new crates, so existing dependents need a
breaking upgrade; a balance is displayed by the caller because the balance
crate no longer depends on price formatting.
