# 109. Take an attached picture back off the draft

Date: 2026-12-14

## Status

Accepted

## Context

ADR 108 lets a human stage a clipboard picture on a draft with `C-M-i`, and
ADR 106 lets them stage a saved path. Both stage in memory and attach only on
`Enter`. Until now the only way to undo a mistaken attach was `Esc`, which
throws away the words with the picture. A person who pasted the wrong
screenshot into a carefully written answer had to retype the answer.

A picture in a draft is not a navigable thing. It shows as a count -- `N
attached` -- with no caret that can sit on one of several pictures. The `c`
key is already the surface's cancel/dissolve of the row under the cursor
(ADR 106), so a "cursor on the picture, press c" gesture would collide with an
existing verb and would need a picture picker that the draft does not draw.

The editor crates are not the place for this either. `pearl-text`,
`pearl-emacs` and `pearl-vim` are external, pure-text engines: they depend on
`pearl-text` and `unicode-width` only, and their paste verb reads a register
of words, never the system clipboard or image bytes. Terminal bracketed paste
carries text, so a picture cannot reach an editor through the paste path at
all. Giving the editors image bytes or platform clipboard access would make
three otherwise OS-free crates depend on the surface they run on.

## Options considered

- Let each editor own system-clipboard paste, so its native paste key would
  attach a picture. Rejected: the editors are external pure-text crates, a
  paste carries only text, and the read needs a platform command. It is a
  layering change across three repositories, not a feature here.
- Read the clipboard on every paste and attach any picture found, dropping
  `C-M-i`. Rejected for the same reason ADR 108 rejected it: a text paste on
  a clipboard still holding a screenshot would silently attach old pixels.
  The human's explicit act is what separates words from evidence.
- Add a "cursor on the picture, press c" removal. Rejected: the draft draws a
  count, not selectable picture rows, and `c` already cancels the row under
  the cursor.
- Add a host key paired with `C-M-i` that pops the last staged picture, and
  show both keys beside the count while a picture is staged. Chosen.

## Decision

`C-M-k` on a draft takes the last staged picture back off. The last is the
one just added, so a mistaken attach is undone with one key and repeated keys
peel a pile in reverse. Only the picture is removed: the words stay, and
because nothing has reached the row, there is no scratch file to clean up.
With no picture on the draft, or no draft open, the notice says so rather
than failing silently.

While a picture is staged, the prompt line reads the count together with
both keys -- `C-M-i add · C-M-k drop` -- so the chord travels with the state
it acts on and need not be memorised. A draft with no picture keeps its clean
prompt, and the three exact prompt-line assertions for empty drafts still
hold.

The key is answered by the surface before the mode split, like `C-M-i`. It
does not collide with the vim `C-M-u`/`C-M-d` report motions; `C-M-k` was
unused. The editors, the core, the provider and the runner know nothing of
this key.

## Consequences

A wrong screenshot can be taken back without retyping the answer. The count
is the whole picture picker: removing the newest one covers the common case,
and a pile can be emptied by repeating the key.

Cost: one more host chord for a human to know, offset by showing it at the
moment it applies. The surface now owns two picture keys where the editors
own the text ones; that is the same boundary ADR 108 drew for reading the
clipboard. The three editor crates stay OS-free and unchanged.
