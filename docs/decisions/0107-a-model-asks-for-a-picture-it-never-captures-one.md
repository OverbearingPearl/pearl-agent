# 107. A model asks for a picture, it never captures one

Date: 2026-12-14

## Status

Accepted

## Context

A row can carry a picture a human attached (ADR 106), and `look` can bring
those pixels back (ADR 104). Neither helps when the pixels do not exist yet:
the model sees a problem that needs a screenshot and has only words with
which to guess. Guessing costs a round and often a second one.

The agent also runs from a terminal on macOS, Linux and Windows. Capturing
the screen means a different permission dialog, a different API and a
different failure on each: ScreenCaptureKit or `screencapture`, a Wayland
portal or X11, Windows Graphics Capture. Handing a model a capture key it
can press on its own makes consent a prompt-level detail rather than a
decision the human made at launch. That is not acceptable here.

## Options considered

- Add a `capture` tool that takes a screenshot on demand and returns bytes.
  Rejected: the model would be granted a camera by a prompt, and three
  platform adapters plus per-row caps and audit would sit on the hot path.
- Add a clipboard adapter that uses whatever picture is on the clipboard.
  Rejected for this decision: reading a system clipboard is not the same as
  asking for a particular picture, and it remains three platform adapters.
- Add `request_image(reason)`: the row stops, says why pixels are needed, and
  the human either attaches a picture through the existing path flow or
  answers with words. Chosen.

## Decision

`request_image` is a host tool like `ask`: the loop performs it because it
needs the queue and the human, not the workspace. Its `reason` is written on
the row as the question, beside the instruction to press `s`, paste a
picture path and press `Enter`. The row waits; answering it carries whatever
pictures were attached into the next request, with the reason beside them.

The runner never captures a screen. No capture tool is offered, no capture
flag is read, and no platform adapter is called from this path. A human who
later chooses to open capture will do so as a launch decision with its own
ADR; this decision does not grant it.

The human's answer is logged once with the picture references. A per-row
set of already-sent pictures prevents the same pixels from being billed
again on the next steering turn; a `look` answer marks its pictures as sent
for the same reason. Reading the whole log at a steering boundary to find
duplicates is forbidden: it copies a night of work into memory to answer
one line.

## Consequences

A model that lacks pixels asks for them instead of inventing them. The
human keeps the choice and the capture step, and the existing paste flow
needs no second implementation.

Cost: the row waits until a human answers, so an unattended task stops at
the question. A picture attached before an answer is logged with that
answer, not with the moment it was staged.
