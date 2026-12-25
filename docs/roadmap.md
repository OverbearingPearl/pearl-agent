# Roadmap

The current product shape is fixed and testable: flat rows, first-class work
lines, git as the undo history, and a low-overhead JSONL log.

| Area | Current acceptance |
|------|--------------------|
| Queue | Flat rows, held-first placement, cursor stays on a neighbor when a row is removed, automatic continuation rows land directly after their source row, including conflict rows. |
| Work lines | Repository root + branch + optional worktree: a baseline runs in the repo checkout and never merges; a workline owns a linked worktree and merges into its own repo's baseline. Submodules (nested/out-of-tree) are auto-discovered as worktree-free baselines; multi-submodule rows on the default line fan out to those baselines, and after a dispatch batch settles the default baseline automatically continues, ping-ponging over further rounds when the continuation offers a `next` move. |
| Git safety | A row commits only paths it changed; unrelated dirty files and submodule gitlinks are never committed; conflicts queue a resolution row after the source row. |
| Log | Append-only JSONL with incremental index, large text packed only when the stored envelope is shorter, `pearl compact` to repack and compact legacy snapshots; state journal is separate from conversation log. |
| Context | Compact system prompt, bounded tool output (6k chars), fold keeps the newest four results on an 8-result cache-stable seam, stable prefix across rounds. |
| Surface | Direct cell paint on the hot path, dirty-row layout cache, whole-second running clocks, no git/IO on the UI thread, continuous telemetry baseline, IME full-width command punctuation. |
| Tests | Focused contract and integration tests (`cargo test --workspace --offline`), including git-safety and line/worktree stories. |
