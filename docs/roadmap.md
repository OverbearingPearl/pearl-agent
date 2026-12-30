# Roadmap

The current product shape is fixed and testable: flat rows, first-class work
lines, git as the undo history, and a low-overhead JSONL log.

| Area | Current acceptance |
|------|--------------------|
| Queue | Flat rows, held-first placement, cursor stays on a neighbor when a row is removed, Pearl-opened commit/resolve rows land directly after their source row. |
| Work lines | Repository root + branch + optional worktree: a baseline runs in the repo checkout and never merges; a workline owns a linked worktree and merges into its own repo's baseline. Submodules (nested/out-of-tree) are auto-discovered as worktree-free baselines; multi-submodule rows fan out to those baselines, and after a dispatch batch settles the origin line opens one continuation that reviews the results. |
| Git safety | A row commits only paths it changed; unrelated dirty files and submodule gitlinks are never committed; conflicts queue a resolution row after the source row. |
| Log | Append-only JSONL with incremental index, large text packed only when the stored envelope is shorter, `pearl compact` to repack and compact legacy snapshots; state journal is separate from conversation log. |
| Context | Normal-row and oneshot-row loops (currently following FreeHand and mini-swe-agent); model-derived context window, fixed 90% / 20k summary compression with alert, one-minute sticky status readings and no user context, trigger or compression setting. |
| Surface | Direct cell paint on the hot path, dirty-row layout cache, whole-second running clocks, no git/IO on the UI thread, continuous telemetry baseline, IME full-width command punctuation. |
| Tests | Focused contract and integration tests (`cargo test --workspace --offline`), including git-safety and line/worktree stories. |
