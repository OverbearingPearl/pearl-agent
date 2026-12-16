# 119. Why context policy and runtime coordination are crates of their own

Date: 2026-12-16

## Status

Accepted

## Context

Three concerns were tangled in the crates that carry a row: the fold rule that
shortens older outputs and the cache-fall watch lived partly in `pearl-log`
and partly in `pearl-runner`; the sharing lock, line claims, write lane and
worker loops lived in `pearl-core`, `pearl-runner` and `pearl`. A change to a
cache seam required editing a log projection, and `pearl-core` could not be
read as a state machine because its handle carried the lock that made it
shareable.

## Options considered

- **Leave the policy where it was.** Fewest crates, but the fold rule stays
  split between the log schema and the loop, and the cache threshold is a
  runner detail with no direct story of its own.
- **Extract two crates along the feature names.** A compression crate and a
  cache-hit crate. Rejected: the seam quantisation is part of the same `Fold`
  value as the tail budget, so the second crate would either duplicate the
  first or depend on it for one threshold.
- **Extract one policy crate and one runtime crate, below the core.** Chosen.
  `pearl-context` owns folding, the tail budget and the cache watch with no
  dependencies; `pearl-runtime` owns `Shared<T>`, line claims, the write lane
  and worker lifecycle, and reaches the queue through two small traits the
  core implements.

## Decision

`pearl-context` holds `Fold`, `Budget`, `Folded`, `fold_results`, the token
meter and `CacheWatch`. It knows no log entry, queue node or provider.
`pearl-log` depends on it and re-exports the old fold names, so the log's view
projection stays in the log while the wire policy has one home.

`pearl-runtime` sits below the core and holds `Shared<T>`, `LineClaims`,
`WriteLane`, the `Worker` trait and the loops that serve or spawn a fleet, and
the periodic watcher used by the product. `pearl-core` keeps the state machine
and the node vocabulary: it wraps `Queue`, `Gauge` and `Settings` in
`Shared<T>` and implements `LineQueue` and `LaneQueue` for the runtime.
`pearl-runner` keeps one row's loop and delegates lane orchestration to the
runtime; its `LineClaims` name is a type alias so existing callers stay whole.

## Consequences

The core has no lock recovery, no process spawning and no worker loop of its
own; it stays synchronous and deterministic. The fold policy and cache watch
can be tested without a log or a provider, and runner stories still prove the
integration. The old `pearl_log` fold names keep working through re-exports,
and the dependency layers gain a bottom `runtime` layer for the two new crates.

Cost: two more published crates to version and release in layer order, and two
small traits in the core exist only so the runtime can coordinate a queue
without depending on its vocabulary.
