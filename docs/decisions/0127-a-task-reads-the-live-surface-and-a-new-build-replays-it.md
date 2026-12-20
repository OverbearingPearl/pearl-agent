# 127. A task reads the live surface and a new build replays it

Date: 2026-12-20

## Status

Accepted

## Context

PEARL's own UI is developed with an agent that cannot see the screen it is
changing. The `y` key copies the focused task's document for a human to
paste, but a paste is one frame at one moment and carries only that document:
not the layout, not the list, and not the pages the report holds past the
window. A model debugging a truncation, a wrapped rule or a scrolling pane is
then guessing in words about cells nobody showed it.

Two needs are easy to confuse and pull in opposite directions. A task inside
a running PEARL wants to know what the human's screen currently shows: that
lives in the `App` the event loop owns, not on disk. A task editing the
surface's own code wants to see what the **new** build draws, but the process
running the task is the old build; its frame can never show the change.
Reading a terminal buffer would solve neither cleanly -- the alternate screen
holds only the visible page, and the surface's content is rendered from the
`App` as a pure function, not stored by the terminal.

## Options considered

- A capture tool that takes a screenshot of the screen. Rejected by
  [107](0107-a-model-asks-for-a-picture-it-never-captures-one.md): capture is
  a human decision, and three platform adapters plus permissions would sit on
  the hot path for a picture of PEARL itself.
- Read the terminal through the clipboard or a terminal query. Rejected: it
  sees only the visible page, arrives with escape sequences and colour, and
  depends on what each terminal supports rather than on what the `App` holds.
- Expose only the live running instance. Rejected as the whole answer: the
  instance executing the task is the old binary, so a change to the renderer
  cannot be observed in it.
- A host tool `surface` answering from a feed the event loop publishes after
  every draw, plus a terminal-free `pearl render` that replays a log through
  the same snapshot code. Chosen.

## Decision

`pearl-tui` owns one reading, `snapshot`: the frame drawn at a size into an
in-memory `TestBackend`, the whole report document of the focused row, and
the whole list. The visible frame stops at the window; the report is every
row the pane scrolls through. Nothing is captured from the OS screen and no
platform adapter is added.

The event loop publishes each drawn frame to a `SurfaceFeed` the runner holds.
`surface` is a host tool like `request_image` and `look`: its `part` is `all`,
`screen`, `report`, or `list`, and a launch with no surface (`pearl run`) does
not offer it. Its answer is truncated for the wire like any tool result; the
log keeps the whole reading. The system prompt gains one clause and the tool
its own spec; the rest of the prompt is unchanged.

`pearl render [--log] [--width] [--height] [--part]` restores the list from a
log path without opening a store, taking the log's lease, or touching the
terminal, builds the `App` a surface would, and prints the same snapshot. A
running PEARL keeps its lease while a new build renders the state it holds.

## Consequences

A task can read the frame the human sees and the pages past the pane without
the human pressing `y` and pasting. A new build can be checked against the
real log of a running PEARL instead of a fixture, which closes the loop for
changing the surface itself.

Cost: the live frame is the last drawn one, so it lags state that changed
after the draw and is at most one tick old; `surface` in a round shows the
screen before that round's notes. Full report text can be large, so it is
truncated for the model at the ordinary tool-output bound. The snapshot is
plain text: colours, weight and focus styling are not represented, which is
enough for layout and scrolling and not for styling questions.
