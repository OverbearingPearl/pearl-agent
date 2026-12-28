# 193. Stamp each log entry with the time it was written

Date: 2026-12-28

## Status

Accepted

## Context

An entry carried a `seq`, a role and its words, and nothing said when it was
written. The log already held a time in two places: a `Bill` entry's `at`
(epoch milliseconds) and a notice's `clock()` (local `HH:MM`). Neither was on
the record itself, so a shell run's duration, the gap before a resume or the
hour a row ran in could not be read from the entries, and a tool result had no
time at all. `seq` gives order, never interval.

## Options considered

- **Leave the log without a stamp.** The report keeps its clock, the bill its
  instant; everything else stays untimed. Rejected: the questions above are
  about the entries themselves.
- **Let every caller pass the time.** Each `append` would take a clock, and
  every call site would have to remember. Rejected: one writer already knows
  the instant, and a forgotten argument is a silent hole.
- **Stamp a local `HH:MM` string.** Cheap, but drifts with the time zone and
  daylight-saving shifts, and cannot be subtracted. Rejected: a spend window
  needs an absolute instant (ADR 98).
- **Stamp `at` in the writer, in epoch milliseconds.** Chosen. `None` on
  records written before the stamp existed, so old logs still read.

## Decision

`Entry` gains `at: Option<i64>`, epoch milliseconds, skipped when absent in
JSON. `Store::write` fills it (when a caller left it empty) from the system
clock before serializing, so every record the writer appends carries the
instant it landed and no append call changes shape. Entries constructed in
memory (`Entry::new`, `Entry::fold`, `Entry::asked`, `Entry::answered`) start
with `at: None`; a log written before this change reads back with `None`.

## Consequences

Every new line is about fifteen bytes larger, under 0.3% of a long log. Old
logs stay readable and comparable: `at` is part of the derived `PartialEq`, so
an entry read back and one rebuilt in memory differ in it — the tests compare
fields, not whole entries. The clock is the wall clock, so a system clock jump
shows as a jump in the stamps.

Cost: `Entry` is not a fixed-size record any more, and the file's size is
written by the wall clock rather than the caller.
