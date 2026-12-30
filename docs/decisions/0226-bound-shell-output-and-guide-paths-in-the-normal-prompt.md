# 226. Bound shell output and guide paths in the normal prompt

Date: 2026-12-30

## Status

Accepted. Amends [221](0221-name-the-real-tools-in-the-normal-row-prompt-and-bound-file-inspection.md)
and [213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md).

## Context

The normal row `ba4ac6a3` ("这line为什么merge失败") spent 2,477,301 input
tokens across 44 rounds and 57 bash calls. A replay-weighted breakdown of that
row showed where the prompt volume went:

- The 197,937 characters of raw tool results grew to about 4.66M characters
  when replayed in later rounds -- about 88% of the row's prompt tokens.
- Five results were over 10,000 characters and two reached the old 20,000-char
  cap. A 10,000-char cap would have saved about 285,000 prompt tokens (~11.5%) on
  that row alone, while the full output remains on disk.
- Absolute `/Users/...` paths appeared 59 times in commands and 193 times in
  results; replayed across later rounds they accounted for roughly 6.5% of the
  row's input. Repeated `cd` prefixes (`cd <root>; ...`, 34 exact repeats) were
  about 0.64%.
- The bash tool starts every call in the workspace root, but the prompt did not
  say so. The model repeatedly used absolute paths and `cd`, and scanned the
  same large log/state files with fresh scripts instead of reading a bounded
  range.

## Options considered

- **Rewrite absolute paths in bash output to relative names.** Rejected: it
  changes raw command output the model may need to quote or pass back, and the
  upper-bound saving was a few percent.
- **Persist the shell's cwd between calls.** Rejected: sticky shell state is a
  large behavioural change for a ~0.6% saving, and it departs from FreeHand's
  stateless `bash -lc` tool.
- **Only lower the output cap.** Rejected: it bounds one result but leaves the
  prompt silent about repeated scans, absolute paths and redundant `cd`.
- **Tighten the per-call output bound to 10,000 characters and add compact cwd
  and inspection guidance to the normal prompt.** Chosen.

## Decision

- `TOOL_OUTPUT_MAX_CHARS` is 10,000 characters for normal-row bash output,
  matching the oneshot observation bound and staying close to the read/search
  budgets. The complete output still lives in the row session's
  `log/outputs/tNNN_cK.txt`, and the truncation marker names it.
- The normal prompt's read/search guide adds: "Read only the range you need and
  do not rescan a large file or log with a fresh script."
- The normal prompt's bash guide adds: "Each bash call starts in the workspace
  root: prefer relative paths and avoid cd unless a command must leave the
  root; keep command output small."
- The prompt still names the actual tools and keeps the runtime transcript/image
  paragraph at the tail, so the shared prefix cache remains stable.

## Consequences

- One shell call can no longer inject 20,000 characters into every later
  request; a result over 10,000 characters keeps head and tail with the full
  output path. The model can read the full file or a narrower range when it
  needs more.
- The guidance reduces avoidable `cd` and absolute-path text in commands and
  discourages repeated full-file scans. It does not rewrite raw results.
- The normal prompt deviates slightly more from FreeHand's `prompt.md`; the
  deviation is limited to the tool guidance Pearl already had to add because
  its tool registry is richer than FreeHand's single bash tool.

Cost: a very large shell result is clipped earlier and may require one extra
`read` call to inspect the omitted middle; the cached system prompt grows by a
few dozen tokens.
