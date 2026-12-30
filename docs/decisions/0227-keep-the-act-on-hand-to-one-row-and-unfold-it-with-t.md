# 227. Keep the act on hand to one row and unfold it with T

Date: 2026-12-30

## Status

Accepted

## Context

The act on hand — `bash <command>`, `asking the model` — was drawn as the
report's answer body while a row ran. The runner keeps the command whole in
`Node::activity`, heredocs and scripts included, and `lay_out` wraps it to the
pane width, so a multi-line command took several rows and a one-line command
took one. A running row has `settled == false`, so the report window rested at
its end (`len - height`, `report_offset`). Alternating a multi-line command
with a one-line one therefore moved the whole page up and down on every tool
call, and re-laid the document each time.

## Options considered

- Move the act out of the document and draw it as a fixed footer of the report
  pane. Rejected: it changes `report_len`, `report_offset` and the snapshot
  meaning of the report, and leaves `T` with nothing to open — the command's
  whole text would be unreachable while it runs.
- Reserve a fixed two rows for the act. Rejected: it wastes a row for every
  short command, and still has to cut a long one.
- Debounce the activity writes. Rejected as a substitute: it lowers the
  frequency but not the height jump that caused the jitter.
- Fold the act to one row and let `T` unfold the whole command: chosen. It
  fixes the height at the source and reuses the one key that already answers
  "what did the run do on its way to the answer".

## Decision

The runner still records the whole act; the report folds it. While a row runs
with no `result` or `error`, `lay_out` draws the act as one row: the first
line, cut at the pane width, with `(+N lines)` when the command has more rows.
`T` gains a third door, `show_command`, flipped with `show_thinking` and
`show_rounds`; open, the whole command is laid out as the answer body. The
report rule names it the way it names the other doors: `+command, N lines`
while folded, `command open` while the command is on the page. The door is
only named when the command takes more than one row, so a row running a
one-line command never advertises a door that opens on nothing. `T` is refused
only when the row has no thinking, no bills and no multi-row act.

## Consequences

The report's height no longer depends on the shape of the command on hand, so
the window resting at its end stays still while tool calls alternate between
one line and many. The whole command is still one key away while it runs, and
after the round settles the full call is in the round detail as before.

The report title can now carry a third part, and the act on hand is clipped
when folded: a command longer than the pane shows its head plus the row count
until `T`.

Cost: one boolean on the app, one branch in the title, and one folded line in
place of the wrapped act while a row runs.
