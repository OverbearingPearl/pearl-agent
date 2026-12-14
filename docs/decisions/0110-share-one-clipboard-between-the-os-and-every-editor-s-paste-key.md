# 110. Share one clipboard between the OS and every editor's paste key

Date: 2026-12-14

## Status

Accepted. Amended 2026-12-14 by
[111](0111-a-copy-fills-the-same-clipboard-as-a-kill.md): emacs's `M-w` now
fills the kill ring too, so a copy reaches the same shared clipboard. Amended
again 2026-12-14: vim's `P` also reads the shared clipboard. Amended by
[112](0112-the-clipboard-is-complete-only-when-the-platform-can-answer.md):
writes succeed on exit status, visual-mode `p`/`P` join the pool, and the
playground shares the same words. Only the native paste keys `p`/`P`/`C-y`
read outside words; `M-y`, a named register and `C-x r y` keep reading the
editor's own store, because they ask for a place in that store rather than
for a paste.

## Context

ADR 108 put reading a system-clipboard picture behind a dedicated host key,
`C-M-i`. It was right that a human key must start the read, and wrong about
where that key should live. A person using plain, vim or emacs has a paste
key they already use for everything: `C-v`, `p`, `C-y`. Asking them to learn a
fourth key for pixels is a tax on the most common way a screenshot reaches a
draft. The complaint is not about capability; it is about a second clipboard
in the human's head.

The three editor crates are external, OS-free text engines. Their paste verbs
read a private store -- vim's registers, emacs's kill ring, plain's killed
string -- and the terminal's own paste carries only text. So the OS clipboard
and the editor's register were two pools with no bridge. The host could read
both, but could not write a register: vim exposes `registers()` read-only and
has no `:let`, emacs exposes `ring()` read-only. Without a write door, the
only way to make `p` or `C-y` paste outside words was to feed them into the
register before the editor saw the key.

## Options considered

- Let each editor read the OS itself. Rejected: that drags three OS adapters
  into crates whose value is being pure text engines, and repeats the same
  platform code three times.
- Intercept `p`/`C-y` and insert words straight into the buffer, bypassing
  the editor. Rejected: a linewise yank pasted as raw characters loses its
  line break, and a named register stops meaning what the human typed.
- Add a write door to the editors and bridge the two pools in the surface.
  Chosen.

## Decision

`pearl-clipboard`, in the adapters layer, owns the system clipboard in both
directions: read a picture, read words, write words. It depends only on
`pearl-image` for the image shape and the human's size guard. The surface
injects a `Clipboard` implementation, so a story installs fixed values and no
test forks a platform command; the real launch installs `SystemClipboard`.

The editor crates gain one small method each: `Vim::feed_words(words,
linewise)` writes the unnamed register, and `Emacs::feed_words(words)` writes
the newest kill. They stay OS-free; the host fills their store, and each
editor still owns how a paste lands. `3p`, named registers and `M-y` keep
their meaning because the key still goes through the editor's own table.

Two rules make the pools behave as one:

- **Outside in.** Before the editor sees `p` or `P` (vim, in normal mode) or
  `C-y` (emacs), the surface asks the shared clipboard. A picture is staged
  on the draft and the key consumed; words are fed into the style's register
  and the key is allowed through. A clipboard with neither leaves the key untouched.
  Plain needs no hook: the terminal's bracketed paste already puts outside
  words into the draft, and a picture arrives as the empty paste ADR 108
  describes.
- **Inside out.** After a key, the surface reads the style's yank value --
  plain's killed string, vim's unnamed register, emacs's newest kill -- and
  writes a changed value to the clipboard. Only a change is written, so a
  motion that leaves the register alone cannot overwrite words the human
  copied elsewhere. An internal `yy` and an external copy therefore land in
  the same place, and the next `p`/`C-y` pastes the most recent of either.

`C-M-i` and `C-M-k` stay as the explicit add and undo for a picture. They are
now a convenience, not the only door: a picture on the clipboard also arrives
through the familiar paste key. ADR 108's cheaper refusals still apply -- no
draft, no aimed row or a text-only model says so before any platform command
is forked.

## Consequences

Each style pastes what it copied, from inside PEARL or out, with the key it
already uses. The editors remain pure and independently versioned; only a
one-line `feed_words` was added to each, released as 0.2.0. The surface pays
one platform command per paste key and per changed yank; on macOS that is an
AppleScript query with a visible latency, accepted here as the price of one
clipboard. A headless session without the tools says so and the register path
still works.

ADR 108 is amended: reading on every paste key is no longer refused, because
words now go through the editor's register and a picture is staged, never
silently appended to a sentence. What stays refused is reading on an ordinary
keystroke and any model-initiated clipboard access (ADR 107).

Cost: three platform adapters for each direction sit behind one injected
trait; a machine with no clipboard tool keeps its editor register and its
path-paste fallback.
