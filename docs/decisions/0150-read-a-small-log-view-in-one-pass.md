# 150. Read a small log view in one pass

Date: 2026-12-24

## Status

Accepted. Extends [143](0143-why-replay-reads-the-log-in-one-plan.md) from
replay to the view read from a log small enough to parse from the start.

## Context

A view is the conversation a request carries: the run since the last launch,
with the ranges that summaries stand in for removed. For a log large enough
that an index costs less than reparsing it, the store reads the index and then
the records the view picks. For a small log it streamed the file instead so an
index would not be kept in memory.

That streaming read walked the file twice: `skim` read every line to find the
last launch and every fold range, then a second pass reopened the file at the
launch and parsed the lines again. On a 93 KB / 1,000-line synthetic log the
two passes cost 5.7 ms per view, and 68.4 ms on a 1.14 MB / 12,000-line log.
The work repeated an entire JSON decode of the file, and a view is read on
every round.

## Options considered

- **Keep the two passes.** Correct and simple, but pays the file read and the
  first decode twice on every request over a small log.
- **Index every log.** Rejected: an index of a log just below the threshold
  costs more memory than parsing it, and that memory stays resident.
- **Remember only byte offsets and seek back to each kept line.** Saves the
  held entries, but needs a second read of the file and a seek per fold or
  record, and complicates the single sequential reader.
- **Walk once, hold the records that pass the filter, and apply the folds when
  the walk ends.** Chosen. A launch clears the records in hand, so only the
  current run is held; folds met along the way are remembered and applied at
  the end.

## Decision

`read_view_streaming` opens the log once. On a `Launch` record it clears the
entries held so far, so the run before the launch cannot reach the view. Each
other record is filtered by `keeps`; a surviving record is parsed and held, and
its fold range, if any, is collected. After the walk, `Covered::of` turns the
ranges into one lookup and the held entries are split exactly as before:
covered records other than a human or system turn are dropped, a covered human
turn is spared unless it came from harness elsewhere, and a covered system turn
stays. Both lists are sorted by `accounts_from`.

The indexed path is unchanged and still serves logs at or above the index
threshold. The fold semantics are stated once in `fold::keeps` and
`Covered`, so the two paths cannot drift apart.

## Consequences

- A small log is read and decoded once per view instead of twice. The temporary
  probe over synthetic logs measured 5.7 -> 4.0 ms at 93 KB, 22.9 -> 15.8 ms at
  378 KB and 68.4 -> 47.3 ms at 1.14 MB per view.
- A view over a small folded log now holds every entry that passes `keeps`
  until the walk ends, including entries a fold later covers. The memory is
  bounded by the 8 MiB threshold that keeps small logs off the index.
- A launch is never part of a view, matching `read_some` and the `conversation`
  projection.

Cost: peak memory during a small-log view is the run since the last launch, not
the folded view, until the final filter runs. The fold ranges are applied one
step later than before, so an entry covered by a fold is decoded even though it
is dropped from the answer.
