# 185. Why the files list is read from the queue on every frame

Date: 2026-12-26

## Status

Accepted. Amends [137](0137-why-there-is-no-before-image-ledger-and-no-revert-tool.md).

## Context

`f` used to set `files_requested` and hand the row's changed paths to a
callback threaded through `run_with_save`, `run_with_usage`, `run_with_feed`,
`run_with_stop`, `HostAdapter` and `crates/pearl/src/main.rs`, which formatted
the paths into `read_text` once. Everything the surface needed was already in
`app.queue`, so the bridge duplicated the node's reading, and the copy went
stale: a row still writing files kept the paths it had at the moment the key
was pressed until the list was closed and opened again.

## Options considered

- Keep the one-shot copy behind the callback. Rejected: stale for a running
  row, and it puts the queue's formatting in the binary.
- Keep the callback and ask it again on every frame. Rejected: the callback
  only reads the queue the surface already holds.
- Read the queue on every frame and drop the callback. Chosen.

## Decision

`f` sets `files_open`; `draw_files` reads the row from `app.queue.with_task`
each frame and draws a rounded card of the changed paths, the commit count
and the changed-file count. `files_at`, `files_page` and `files_total` carry
the scroll position and clamp it to what is on the glass. The read screen's
keys scroll the list, `y` copies `changed_paths` one per line, and `f` again
or `Esc` closes it. `run_with_files` and the `files` argument of the
`run_with_*` entry points are removed.

## Consequences

- A running row shows paths as they land, with no second reading to keep in
  step.
- The `pearl_ui` entry points take no files bridge; `main.rs` drops the
  formatting closure.

Cost: the queue is read under its lock once per drawn frame while the list is
open, which is the same read the report and the list already do.
