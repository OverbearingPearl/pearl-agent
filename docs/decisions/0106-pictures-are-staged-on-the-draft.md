# 106. Pictures are staged on the draft

Date: 2026-12-14

## Status

Accepted

## Context

The terminal owns the clipboard and the screen. What a terminal can hand a
program cheaply is a path: a drag or a paste of a file the human already
saved. Reading image bytes out of the system clipboard would need a
platform adapter on all three operating systems and has nothing to do with
the queue.

A row does not exist until `a`, `i` or `n` places it. A picture pasted into
one of those drafts would have nowhere to live if the words were refused,
and attaching on paste would write a file even when the human pressed
`Esc`.

## Options considered

- Add an attach command to `pearl-text` and bind it in the editor styles.
  Rejected: images are not characters and the editor crates are published
  families of their own.
- Write the picture to scratch as soon as it is pasted. Rejected: a wrong
  paste would leave a file for a row that never received the picture.
- Stage the picture on the draft and bind it to the row only on submit.
  Chosen.

## Decision

Pasting a path that names a readable picture into an aimed draft stages the
picture in memory. The draft's label says how many are attached; `Esc`
drops them with the words. `Enter` writes them to row scratch, attaches
their references to the aimed row, and shows a `📎` line in the report.

Pictures need an aimed draft: `Steer`, `Answer`, `Nest` and `Redirect`. A
new-task draft refuses them until the row exists. The selected house and
model must be marked image-capable in the price snapshot; a text-only model
refuses the paste rather than dropping the bytes on the wire.

## Consequences

The human's ordinary screenshot flow -- system shortcut, then a paste of
the path -- works without a new key or a new permission. A mistake before
`Enter` costs nothing on disk.

Cost: staged bytes live in memory while a draft is open, and an attachment
is refused for drafts that have no row yet.
