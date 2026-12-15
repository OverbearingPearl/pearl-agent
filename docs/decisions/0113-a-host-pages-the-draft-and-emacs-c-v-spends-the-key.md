# 113. A host pages the draft, and Emacs's `C-v` spends the key

Date: 2026-12-15

## Status

Accepted. Extends [27](0027-why-the-editors-are-crates-of-their-own.md);
reverses the playground's earlier choice to carry no page keys.

## Context

`pearl-text`, `pearl-vim` and `pearl-emacs` own characters, keys and editing
state. None owns a screen, a window height or a scroll offset, so none can
say what one page is. `pearl-tui` already measures its panes and pages them
with each style's keys. `pearl-keys-playground` did not: a draft longer than
its box simply ran off the bottom, and `Enter` on the last visible row wrote
a break the eye could not see. Its F1 key list was fitted to a fixed page and
had no room to grow.

The playground is where a person first tries the three styles. Without a
view that follows the caret, the last thing they learn is that the editors
stop taking a newline. The earlier decision against page keys solved only
the help list's crowding.

## Options considered

- Add scroll commands to `pearl-text`. Rejected: a page is measured in drawn
  rows after wrapping, which the crate deliberately cannot know.
- Give the playground one set of host keys for every style. Rejected: a
  hand that chose vim or emacs should not have to learn plain's keyboard to
  read its own draft.
- Let each style's own page key stay with the host, and keep F1 as the
  editor's list while the status line names the host's keys. Chosen.

## Decision

The playground host keeps a top drawn row and a page height measured from
the box. `Paragraph::scroll` draws from that row, and a written key brings
the caret back into view; paging itself does not move the caret.

Plain pages with `PgUp`/`PgDn`. Vim pages with `C-b`/`C-f`, half pages with
`C-u`/`C-d`, scrolls one drawn row with `C-y`/`C-e`, places the caret's row
with `zz`/`zt`/`zb`, and also accepts `PgUp`/`PgDn`. Emacs pages with
`M-v`/`C-v` and accepts `PgUp`/`PgDn`. Vim's bare `f` stays find-character
and emacs's `C-y` stays yank. This is a deliberate departure from
`pearl-emacs`, where `C-v` means paste: the playground's F1 text is rewritten
to say so, and its `docs/styles.md` names both meanings.

Page keys live on the status line rather than in F1. F1 stays the selected
editor's own document, so it keeps fitting the same terminal.

## Consequences

A person can write past the bottom of the box: the window follows the caret
and a fresh line is visible. Each style pages with the keys that style's
hand already expects, without taking an editor verb except emacs's `C-v`,
which the host now spends.

Cost: one more meaning to explain in the playground docs, and a host
pagination that every host must write for itself because the editors still
own no screen.
