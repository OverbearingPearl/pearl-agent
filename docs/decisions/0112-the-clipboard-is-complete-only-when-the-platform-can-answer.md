# 112. The clipboard is complete only when the platform can answer

Date: 2026-12-14

## Status

Accepted. Amends [108](0108-read-a-picture-from-the-system-clipboard-on-the-human-s-key.md)
and [110](0110-share-one-clipboard-between-the-os-and-every-editor-s-paste-key.md).

## Context

The first shared-clipboard stories used an injected fake whose `write_text`
returned true. The real adapter shared one command helper for reads and
writes and treated empty stdout as failure. `pbcopy`, `xclip`, `wl-copy` and
PowerShell's `Set-Clipboard` all succeed silently, so every mirrored yank was
reported as a no-op to the surface and never reached the OS. The stories were
green and the feature did nothing.

Three smaller gaps sat behind the same blind spot. Trimming trailing breaks
from clipboard text removed vim's linewise meaning; a same-value yank after
an outside copy was skipped because the surface remembered the value but not
who owned the clipboard; and only PNG pixels were read even though
`pearl-image` accepts JPEG, WebP and GIF. The playground had no bracketed
paste at all, so a plain user there could not paste words from another
program.

## Options considered

- Keep the fake as proof and fix only the visible key bindings. Rejected:
  it leaves the real adapter broken and makes the test suite a false witness.
- Let each surface talk to the platform directly. Rejected: the OS command
  knowledge already lives in `pearl-clipboard`, and a second copy would
  drift.
- Give reads and writes different success rules, check the clipboard before
  skipping a mirror, carry the exact text through, try every picture type
  `pearl-image` accepts, and install the same adapter in the playground.
  Chosen.

## Decision

`pearl-clipboard` splits the command helper: `run` judges exit status and is
used for writes; `read` additionally needs bytes and is used for reads and
picture probes. Windows pipes words into `Set-Clipboard` instead of handing
it an empty stdin. Text is kept exactly as the platform gave it, including a
trailing break and whitespace-only selections. Picture reads try PNG, JPEG,
WebP and GIF, with AppleScript's `«data <tag>…»` wrapper decoded for each
tag; Windows still hands back PNG from `GetImage`.

A mirror writes when the yank value changed, or when the clipboard no longer
holds that value. Vim's visual-mode `p`/`P` read the shared clipboard like
normal-mode ones; a pending named register still reads only vim's own store,
and `M-y` and `C-x r y` remain internal by the earlier decision.

`pearl-keys-playground` enables bracketed paste, routes pasted words into the
live draft, feeds outside words into vim's unnamed register and emacs's kill
ring through their `feed_words` doors, and mirrors its own yanks back out. It
has no image row, so it moves words only; PEARL stays the place for pictures.

## Consequences

The claim in ADR 110 is now true on all three platforms and in both hosts:
a kill or copy inside either program reaches the OS clipboard, and a native
paste key brings outside words or pixels back. A story with a silent
successful command pins the write rule; the clipboard tests use a fake, so no
test touches a person's selection.

`pearl-vim` 0.2.1 adds `named_register()` so a host can leave a named put to
the editor. `pearl-clipboard` and the rest of the family move to 0.3.1; the
playground moves to 0.1.2 and pins the published editor crates.

Cost: one extra clipboard read before skipping a repeated mirror, and one new
method on `pearl-vim` that every host may ignore.
