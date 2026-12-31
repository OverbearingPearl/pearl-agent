# 239. Drop a mouse escape tail in a focused draft

Date: 2026-12-31

## Status

Accepted. Extends
[118](0118-the-terminal-lease-is-shared-and-the-loop-waits-on-events.md) and
the wheel-tail guard first stated in `keys.rs`.

## Context

A drag with the terminal's bypass modifier held (Shift in most terminals,
Option on macOS) is the terminal's own selection: Pearl takes the mouse only
for the wheel, and the selected cells are the terminal's, not Pearl's. That
selection is cleared the moment the program writes over the rows it holds.

The mouse report for such a drag ends in an `m` -- the SGR release byte,
`ESC [ < Cb ; Cx ; Cy m` -- and a terminal can deliver that escape in more
than one read. The leading part arrives as a mouse event and the trailing `m`
arrives as a bare key. With a draft focused that `m` was typed into the words
the human was selecting, which changed the frame, which rewrote the rows on
the glass, which cleared the selection. The human saw the mark vanish on
release, and only when the input line was open -- an idle screen with no draft
parks and writes nothing, so the bug looked intermittent.

The guard that already existed in `App::mouse_leftover` -- a bare `M`, `m`,
`d`, `?` or `;` within 150ms of a mouse event is that sequence's tail and not
a keypress -- sat inside the `if !typing` branch, so the focused draft was the
one screen where it did not apply.

## Options considered

- Turn the mouse off while a draft is open. Rejected: the wheel still belongs
  to the panes under the pointer with a draft open, and a terminal that
  ignores the mouse request would then look like a dead wheel.
- Stop drawing while a drag is in progress. Rejected: Pearl does not see the
  drag, only the mouse events it is handed, and a surface that stops painting
  on a mouse event would freeze under a stray motion report.
- Hold the frame still for a moment after a mouse event. Rejected: a real
  frame is owed for the word already typed; freezing it hides the character
  the human just pressed.
- Ask the terminal to stop parsing the escape. Not available: the bytes are
  already read by the time the app sees them.
- Apply the existing tail guard in a focused draft too. Chosen: the same
  150ms window that keeps a wheel's `M` out of the model picker keeps a
  release's `m` out of the draft, and no real keystroke is a bare `m` within
  a breath of a mouse event.

## Decision

`App::answer_key` drops a mouse escape tail before it branches on the mode, so
a bare `M`, `m`, `d`, `?` or `;` arriving within `MOUSE_TAIL_MS` (150ms) of a
mouse event is discarded whether a draft is focused or not. Control and Alt
keep their meaning, the dropped byte is not counted in the usage tally, a
letter the sequence never ends in still reaches the draft, and the tail check
still happens after `spelled` and `ime` so the same key reads the same way
everywhere.

## Consequences

Selecting words with the terminal's drag bypass no longer types into an open
draft, so the selection the human just made is not rewritten away by the
frame that the stray `m` used to cause.

Cost: a human who types a bare `m`, `d`, `?`, `;` or `M` within 150ms of a
mouse event in the same breath as a wheel notch or a click loses that
character -- the same cost the guard already charged outside a draft, and the
reason the window is kept short rather than removed.
