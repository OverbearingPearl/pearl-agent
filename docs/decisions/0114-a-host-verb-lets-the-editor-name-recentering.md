# 114. A host verb lets the editor name recentering

Date: 2026-12-15

## Status

Accepted. Extends [27](0027-why-the-editors-are-crates-of-their-own.md) and
[113](0113-a-host-pages-the-draft-and-emacs-c-v-spends-the-key.md).

## Context

Emacs's `C-l` puts the caret's row in the middle of the screen; pressing it
again moves that row to the top, then the bottom. Unlike paging, which ADR 113
left to each host's own keys, this is a key people expect the editor to own:
it is printed in Emacs's key table and is learned as an editing chord.

The editing crates still have no window height, no wrapped rows and no scroll
offset. `pearl-emacs` can recognise `C-l` but cannot say where the middle of a
screen is. Both hosts already know: `pearl-tui` folds the draft into placed
rows, and `pearl-keys-playground` scrolls a `Paragraph` by drawn rows.

Numeric arguments were already settled inside `pearl-emacs`: `C-u` alone means
four, repeated `C-u` multiplies by four, and a digit starts or extends a
count. That needed no new decision, only a check that both hosts hand the
keys through.

## Options considered

- Add a scroll command to `pearl-text` and have `pearl-emacs` carry it out.
  Rejected for the same reason as ADR 113: the crate cannot measure a page or
  a screen, so it would be naming a verb it cannot perform.
- Keep `C-l` entirely in each host, as the page keys are. Rejected: the key
  belongs to Emacs's own table, and a host that only relays keys would drop it
  without a word. Hiding it from F1 also hides a key a hand already knows.
- Add `Command::Recenter` to the shared vocabulary, bind `C-l` in
  `pearl-emacs`, and let each host carry the verb out. Chosen.

## Decision

`Command::Recenter` sits beside `Submit`, `Leave` and `Cancel` as a verb only
a host can perform. `pearl-emacs` binds `C-l` to it and answers
`Outcome::Host(Recenter)` without touching the buffer or the caret. The
editors' F1 text names the key and says the host owns the view.

Both hosts keep a little state for the cycle. The first `C-l` puts the caret's
drawn row in the middle; the next puts it at the top; the next at the bottom;
another starts over. Any other key returns the view to following the caret.
The window clamps at both ends of the draft, so a caret near the end may not
reach the middle -- there are no rows after it to show.

In `pearl-tui` the folded rows are all laid out before the window is clipped,
so a placement can show rows after the caret too. `C-l` in a report still
means "back to the newest": the key is read by whichever surface holds it.

## Consequences

`pearl-emacs` now supports the key a person expects, and a host that ignores
host verbs still compiles: `Command` is non-exhaustive. The editor's numeric
argument cannot repeat a view motion: one `Outcome::Host` ends the repeat.

Cost: two hosts now carry a three-step cycle and the extra folded rows needed
to place the caret after itself, and every host must still write this for
itself because the editors own no screen.
