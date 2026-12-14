# 111. A copy fills the same clipboard as a kill

Date: 2026-12-14

## Status

Accepted. Amends [110](0110-share-one-clipboard-between-the-os-and-every-editor-s-paste-key.md).

## Context

ADR 110 made a yank inside PEARL flow out to the system clipboard. Its emacs
half reads the newest kill, because that is what `C-w` and `C-k` leave behind.
`M-w` was the exception: the editor copied the marked words to the buffer's
temporary holding string, cleared the mark and left the kill ring alone. A
person who selected words, copied them with `M-w` and pasted in another
program still got whatever had been killed before, or nothing at all.

Real Emacs calls this command `kill-ring-save`: it leaves the draft intact but
does put the words in the ring. The surface cannot fix the gap on its own
without taking over region selection and mark clearing from the editor.

## Options considered

- Intercept `M-w` in the surface and write the selection out itself.
  Rejected: the editor already owns the mark and the caret, and a second
  copy of that logic would drift.
- Make `M-w` an ordinary kill. Rejected: two `M-w` in a row would be joined
  into one ring entry, and a `C-k` after a copy would append to it.
- Let the editor put a copy into the ring as its own entry. Chosen.

## Decision

`pearl-emacs` treats `Command::CopySelection` as a ring-filling command. The
words it copies become a new newest entry; the flag that joins consecutive
kills stays false, so two copies are two entries and a following kill starts
its own. `C-y` still puts back what was copied, and `M-y` still walks to the
older kills. The surface's mirror is unchanged: it now sees the copy because
the editor owns the ring entry.

## Consequences

Emacs users get the same one pool from ADR 110 whichever hand they use: a
`C-k`, a `C-w` or an `M-w` reaches the system clipboard, and outside words
fed in through `C-y` can be copied back out. The editor stays an OS-free text
engine; no new host key, platform command or state is added to the surface.

The change rides on `pearl-emacs` 0.2.1, whose rev is pinned here, and is
covered by the editor's two copy stories and one shared-clipboard story in
`pearl-tui`.

Cost: one small external release and a dependency bump. The ring grows by
one entry per copy, bounded by its existing sixty-entry limit.
