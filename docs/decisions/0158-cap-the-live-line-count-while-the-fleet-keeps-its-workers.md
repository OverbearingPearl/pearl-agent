# 158. Cap the live line count while the fleet keeps its workers

Date: 2026-12-24

## Status

Accepted.

## Context

A June-shaped log of Pearl runs (`pearl-log.jsonl`, 5,975 billing records)
was grouped by how many other lines were active during each request. The
median time to first token rose from 2,642 ms with no other active line to
3,989 ms with one, 5,700 ms with two and 7,072 ms with three. Median total
round time rose from 6,875 ms to 9,346, 12,172 and 14,260 ms. Holding the
task fixed, concurrency added 692 input tokens per round, 483 ms of TTFT
and lowered the cache-hit share.

The cause is shared capacity, not a Pearl bug. Every concurrently active
line sends its own long prefix to the same endpoint. The serving stack
keeps a radix/page cache of token prefixes (vLLM Automatic Prefix Caching;
SGLang RadixAttention, Zheng et al. 2023; PagedAttention, Kwon et al.
2023). More concurrent sessions evict each other's cached blocks and queue
behind each other on the same GPU batch, so each round is both slower and
less cached. By Little's law, the number of in-flight requests is the
arrival rate times the wait; when the server is already saturated, adding
lines mostly adds queue, not throughput.

The old default was `available_parallelism().div_ceil(2).clamp(2, 4)`,
which gave four workers on an eight-core machine, with no live control.
`PEARL_LANES` could override it only before launch. A human opening three
lines therefore could not tell how many the loop had put in flight, nor
lower it without restarting.

## Options considered

**Keep the machine-derived default.** Rejected. The bottleneck is the
shared model endpoint and its prefix cache, not the local CPU. CPU count is
not a measurement of remote queueing.

**One line only.** Rejected. Multiple lines remain useful when the human
wants independent worktrees; the problem is the default and the lack of a
live limit.

**Restart the fleet when the setting changes.** Rejected. The worker fleet
already shares a `LineClaims` gate. Making the gate read a live limit is
smaller and lets a status-bar change apply on the next poll.

**Wall-clock concurrency throttle.** Rejected. A backoff would make round
timing unpredictable; a plain ceiling is easier to reason about and to
observe.

## Decision

1. `DEFAULT_LANES` is 2 and `MAX_LANES` is 8. A launch starts a fleet of
   `MAX_LANES` workers; `LineClaims` holds an atomic limit and refuses a
   claim while the held-line count is at that limit. Idle workers poll the
   same gate, so lowering or raising the limit takes effect without a
   restart.
2. `Settings` owns the live `lanes` knob: `: lanes <n>` accepts 1 to 8,
   `N` cycles the ladder, the status row shows `lanes N (N)`, and save/load
   round-trips `lanes N`. `PEARL_LANES` still sets the launch value and is
   clamped to the same range.
3. The runner's `ready()` reads the live setting into the claims gate on
   every poll. Rows on one line stay serial exactly as before.

The trade-off is intentional: on a quiet endpoint two lines can run in
parallel, while on a busy endpoint more lines would only multiply the
latency each one sees. Prefix caching theory says shared prefixes should
be reused, not multiplied under contention.

## Consequences

- Opening many lines no longer silently starts four concurrent model
  requests by default; two run and the rest wait for a free line.
- A human can see the live lane count in the status row and change it
  while work runs.
- The first round after a limit increase starts immediately; workers
  already exist and only the gate moved.
- `PEARL_LANES` remains an automation escape hatch.

Cost: up to eight idle worker tasks poll every 50 ms, a negligible local
cost against the remote queueing and cache-eviction cost it removes.
