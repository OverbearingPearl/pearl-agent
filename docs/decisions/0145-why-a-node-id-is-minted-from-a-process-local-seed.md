# 145. Why a node id is minted from a process-local seed

Date: 2026-12-22

## Status

Accepted

## Context

`NodeId::new` called `Uuid::new_v4()` for every placed task, which draws fresh
randomness from the OS each time. Placing one request in an empty queue measured
1,161 ns, and the random draw was a large part of it; the same call also cloned
the request title once more than it needed to. Node ids are handles: they name a
row inside one local queue and log, survive serialization and resume, and are
never credentials.

## Options considered

- **Keep `Uuid::new_v4` and only remove the title clone.** Rejected: the OS
  random draw is the larger cost, and the clone was a separate, tiny fix.
- **Use time-ordered UUID v7.** Rejected: it changes the shape of new ids and
  the order they sort in, for no gain the queue does not already get from its
  own `serial` stamp.
- **Draw once per process, mint each id from a seed and an atomic serial, then
  set the UUID v4 version and RFC 4122 variant bits.** Chosen.

## Decision

`crates/pearl-core/src/id.rs` keeps a `OnceLock<u128>` seed drawn from one
`Uuid::new_v4()` and an `AtomicU64` serial. `fresh_uuid` adds the serial times
an odd constant to the seed (a bijection on `u128`), applies the splitmix64
finalizer so the text does not look like a counter, sets the version-4 and
variant nibbles, and returns `Uuid::from_bytes`. `NodeId` stays a newtype over
`Uuid` with the same serde form, so logs and queues written before or after the
change parse alike.

## Consequences

- Every id is a valid random-looking UUID v4 string; uniqueness across
  processes rests on the 128-bit seed and uniqueness within one process rests
  on the serial.
- `queue_place_request` falls from 1,161 ns to 430 ns along with the removed
  title clone.
- The ids are not unpredictable after the first one in a process: anyone who
  sees an id and knows the serial can compute the next. That is acceptable
  because the id is a handle, never a capability or an authentication token.

Cost: a process that exposes its node ids to an adversary gives up the
unpredictability of later ids in that process. Nothing in PEARL treats a node
id as a secret, and the queue's safety rests on the log's file claim, the
sandbox and the working tree, not on the id.
