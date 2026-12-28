# 191. Stream the reopen reads from the last launch

Date: 2026-12-28

## Status

Accepted. Amends [179](0179-read-the-bills-off-the-log-after-the-first-frame.md):
the bill read still runs beside the first frame, but it no longer builds or
loads the whole-log index to answer a run-scoped question.

## Context

Reopening a large log used to build an in-memory index of every record before
the run-scoped walks could answer. On the 468 MB sample log (72,651 records)
that meant allocating a 12.9 MB index, touching the whole file, and keeping
the index in resident memory for the rest of the session. The cold reopen
frame was ~496 ms at ~62 MB RSS, and the three-run median reopen was 258 ms at
52 MB RSS. The work the first frame actually needs is narrower: the bills,
the queue restore and `said` only look at records after the newest launch.

## Options considered

- **Keep building the index on reopen.** Simple, and every later read is
  cheap, but the human reopening a session pays for the whole log before the
  run view can settle, and the index stays resident.
- **Persist a tail index or a launch-pointer sidecar.** Smaller than a full
  index, but adds a second on-disk format to validate, migrate and rebuild
  when the log is appended or truncated.
- **Stream the run-scoped reads from the newest launch.** Find the last launch
  boundary by scanning backwards, then walk the tail once per read. No index
  is built or held, and the on-disk `.idx` format is untouched.

## Decision

`Lines::for_each_content`, `Lines::said` and
`Lines::for_each_restore_where_at` stream the log from the newest launch
instead of building or loading the index. The launch boundary is found by a
backward scan (`last_launch_end`), and the walks start there.

The streaming walk (`for_each_line`) is a loop over `Lines`'s cursor rather
than a hand-written chunk walk, so every reader of the log reports a malformed
line the same way; blank lines are skipped and lines are numbered from one.
The cursor's read buffer is a 64 KiB chunk (`WALK_BYTES`), not a megabyte: a
line longer than the chunk is still read whole into the cursor's line buffer,
whose capacity is kept for the rest of the walk, so a long list snapshot costs
its own length either way and a short walk does not hold a megabyte it never
fills. Before
deserializing a line, `head_role` checks the canonical
`{"seq":N,"role":"..."` prefix and skips non-matching roles from their opening
bytes. Records written in another field order fall back to a `Skim` parse, so
the fast path never changes which records match.

The index remains for random access (`read_view*` and `entry(seq)`) and is
still written when a view is read; its format does not change.

## Consequences

Reopening no longer pays for a whole-log index: on the sample log the cold
reopen frame fell from ~496 ms to ~262 ms and RSS from ~62 MB to ~35 MB, while
the first byte stayed within noise. Run-scoped reads hold no index in memory
and see a log appended after the previous read without rebuilding anything.
The bill walk is now a streaming scan of the tail rather than an index lookup,
so a second run-scoped read in the same process rescans the file.

Cost: a run-scoped walk touches the bytes after the last launch every time;
the bill walk on the 468 MB sample takes roughly 140-180 ms, while `said`
takes a few milliseconds. A line longer than the 64 KiB read chunk grows the
cursor's own line buffer once and reuses that capacity for the walk instead of
being carried across a boundary; the `.idx` sidecar remains for views and
random access, so both the streaming and indexed paths must keep the same
record semantics.
