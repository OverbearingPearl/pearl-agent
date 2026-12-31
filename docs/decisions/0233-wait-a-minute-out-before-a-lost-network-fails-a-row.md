# 233. Wait a minute out before a lost network fails a row

Date: 2026-12-30

## Status

Accepted. Amended by [247](0247-retry-a-mid-stream-break-once-and-bill-the-round-it-lost.md)
on the failure after the first delta.

## Context

ADR 123 made transport failures retryable but only with bounded backoff:
`RETRY_DELAYS_MS` was `[200, 400, 800, 1_600]`, four retries and three seconds
in all. A row that had spent sixty-five rounds building its conversation was
therefore failed by a network hiccup that lasted longer than three seconds —
a DNS stall, a VPN reconnect, a laptop lid closing and opening, a mobile
hotspot moving between cells. The failure was terminal: the row went to
`Failed`, the loop never summoned it again, and the human had to notice the
row and press `R` themselves (ADR 228's fresh-attempt retry is what that key
does, and it costs the whole context).

The three-second budget was also invisible afterwards. The retry wrote only
the transient `activity` line, which is drawn live and never kept, so a report
read the next day could not tell a row that stumbled once and recovered from
one that never saw a lost socket.

`REQUEST_TIMEOUT_SECS` (300s per request) already gave a stalled socket room;
the short backoff was the only part of the patience that did not match it.

## Options considered

- **Make the row fail and retry itself automatically.** Rejected: a failed row
  is a human decision point, and an auto-requeue would spend the row's budget
  again with no one watching, and would retry its own conversation from a
  fresh attempt each time.
- **Keep four retries and lengthen each wait, e.g. 2/4/8/16s.** Rejected: a
  30s total still loses to an outage that crosses a minute, and the first wait
  would be slow enough to make a reset socket noticeable.
- **Geometric 500ms doubling to 32s, seven retries, 63.5s in all.** Chosen:
  the first retry stays under a second, so the common case — a socket reset by
  the peer — costs nothing a person notices, while the tail crosses a minute,
  which is the length of an ordinary outage. The last waits are long enough
  that a row in a real outage is quiet for half a minute before it gives up,
  which is the honest reading of "the network is still gone".
- **Also honour `Retry-After`.** Deferred: `pearl-provider`'s `Refused` carries
  only `status`, `message` and `kind`, so the header never crosses the wire to
  this workspace. Changing `pearl-provider` is a separate repository and a
  separate minor bump.
- **Keep the waits a private constant.** Rejected: a story that proves the
  retry must not sleep for a minute, so the runner takes its waits as a field
  (`with_retry_delays`) that a story overrides with zeros.

## Decision

- `RETRY_DELAYS_MS` is `[500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000]`,
  exported from `pearl_runner::runner` so a story can assert the real defaults.
- `Runner` keeps the waits in `retry_delays_ms`, filled from that constant and
  carried to forked runners, with `with_retry_delays` for a story.
- Every retry is written both to the live `activity` line and to a durable
  `notice`, so the report keeps the retry after the row settles.
- Retry conditions are unchanged: before the first delta, and only when
  `retryable_provider_error` says so (ADR 123, ADR 125). Amended 2026-12-31 by
  [247](0247-retry-a-mid-stream-break-once-and-bill-the-round-it-lost.md): a
  broken wire after the first delta is asked again once, outside this ladder.

`docs/architecture.md` now names the new ladder.

## Consequences

A lost network of up to about a minute is waited out inside one row, and the
report shows each retry that bridged it. A row in a longer outage spends 63.5
seconds waiting before it fails, and the row is quiet on screen for the last
half minute of that. Three new stories in `crates/pearl-runner/tests/`
(`retry-tests.rs`) pin the count, the notice, the bridged answer and the
default patience.

Cost: up to 63.5 seconds of waiting per failed request instead of 3, and seven
notices on the report for a row that sat in a real outage.
