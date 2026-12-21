# 134. Why the queue keeps a journal of its own

Date: 2026-12-21

## Status

Accepted. Amends [29](0029-why-the-queue-is-a-projection-of-the-log.md) and
[33](0033-why-a-snapshot-carries-the-list-and-not-the-work.md).

## Context

Every change to the queue appended a full snapshot of the list to the
conversation log. A working day left hundreds of megabytes of list snapshots in
`pearl-log.jsonl` -- most of the file was the same list written again -- and
every reader that came back to the list had to walk the whole log, or keep an
in-memory index that a fresh process rebuilt from the start. Startup and
`pearl render` took seconds on a night-long log and held tens of megabytes of
resident memory for an index that died with the process.

The list is the human's state, not something said to the model. Keeping it in
the conversation's file made two lifetimes share one append-only stream, and
neither could be compacted without touching the other.

## Options considered

- **Keep snapshots in the log and compress them.** The conversation log stays
  the one file, but a reader still walks history to find the newest list, and
  every snapshot still costs a full serialize and parse.
- **A single JSON state file rewritten atomically on every change.** Simple to
  reason about, but every keystroke rewrites the whole list and a crash between
  write and rename loses the change.
- **An append-only journal beside the log: one checkpoint and per-change node
  deltas, compacted when deltas outgrow the base.** Chosen. A write is one
  small appended line; a reader replays the newest checkpoint and the tail
  after it; the file stays bounded; and the old log snapshot is still readable
  as a fallback.

## Decision

`pearl-log::state` owns the journal. For `pearl-log.jsonl` the companion is
`pearl-state.jsonl`; any other log keeps `<name>.state` beside it. A base line
carries the whole snapshot; a delta line carries only the nodes whose JSON
changed, the ids removed, and the top-level fields that moved (`focus`,
`scope`, `roots`, `serial`, ...). The writer compares against the last state it
wrote, so an unchanged list appends nothing. When the deltas after a checkpoint
reach both 64 KiB and the size of the base, the file is rewritten atomically as
one checkpoint. A torn tail without its newline is dropped on the next open.

`restore_queue` reads the journal first and falls back to the newest queue
snapshot in the conversation log for workspaces written by an older version.
The watcher samples `Queue::revision()` -- an atomic counter bumped on every
mutable borrow of the tree -- rather than serializing the whole tree every
250 ms.

The conversation log's line index is written to `<log>.idx` once a log is large
enough to need one. A fresh process loads it only when it still names the same
file (device and inode where the OS has them), the file is at least as long as
the index, and a same-length file has the same modification time. Otherwise it
is rebuilt. At most 256 KiB of appended bytes wait between saves; the next open
walks that tail.

## Consequences

The conversation log holds conversation again; the queue's cost is proportional
to what changed. Startup reads a checkpoint and a short tail instead of
scanning the log, and a saved index turns the first read of a large log from a
full scan into a seek to the lines the view needs. Two small runtime files live
beside the log (`pearl-state.jsonl`, `pearl-log.jsonl.idx`) and are ignored by
git.

Cost: two files can drift if a tool edits one and not the other. The journal is
authoritative when present, and the log snapshot remains the fallback rather
than being deleted, so an older workspace opens without a migration step.
