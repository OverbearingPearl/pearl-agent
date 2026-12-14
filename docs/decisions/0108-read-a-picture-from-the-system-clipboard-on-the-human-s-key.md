# 108. Read a picture from the system clipboard on the human's key

Date: 2026-12-14

## Status

Accepted; amended by ADR 110. The dedicated picture key stays, but a picture
also arrives through each style's native paste key. The reading-on-paste
option refused below was refused for silently attaching pixels to a text
paste; ADR 110 stages a picture instead and sends words through the editor's
register, so the reason no longer applies.

## Context

A person who wants PEARL to see a screenshot already has two paths. They can
paste the path of a saved picture into an aimed draft (ADR 106), and a model
that needs pixels they do not have can ask for them (ADR 107). Both assume the
picture is a file on disk. The common case is not: a screenshot tool puts its
result on the system clipboard, and the file is never saved.

The terminal cannot help here. Bracketed paste carries text, not image bytes,
so an `Event::Paste` for a copied picture is empty or absent on different
terminals. Reading the pixels means asking the operating system, and that is a
different command on each of the three platforms PEARL runs on: a pasteboard
query on macOS, an X11 selection or Wayland portal on Linux, a CF_DIB read on
Windows.

The existing `clipboard` module writes text out through OSC 52 because a
terminal owns the selection. It is the wrong direction to extend: nothing comes
back from an OSC 52 write, and a picture is not text. The two directions should
not share a name.

## Options considered

- Read the clipboard on every `Event::Paste` and treat any picture found as an
  attachment. Rejected: a text paste on a clipboard still holding a screenshot
  would silently attach pixels, and the terminal may send no paste event for a
  picture at all. Whether to read a picture must be the human's act.
- Add a `capture` tool or read the clipboard from the runner. Rejected: ADR 107
  keeps the model from taking pixels on its own, and the clipboard belongs to
  the surface that has the human's key, not to the loop.
- Add a dedicated host key on a focused draft that reads the system clipboard
  through an injected probe and stages the picture. Chosen.

## Decision

A host key on a focused, aimed draft asks an injected clipboard probe for a
picture. The probe is a closure returning optional bytes and a MIME; the real
surface installs an adapter that calls the platform command, and a story
installs a closure that returns fixed bytes. The reader is therefore never
called in a test, and the core, log, provider and runner know nothing of a
clipboard.

A picture read this way is staged exactly as a pasted path is staged: the same
vision check, the same four-picture and ten-megabyte limits, the same draft
count, the same `Esc` drop, and the same attach to the aimed row on `Enter`.
The clipboard has no real path, so `ImageRef::new` is given a stable synthetic
name ending in the MIME extension; only the name is kept for display, and the
bytes land in the row's scratch under the usual label. A read that yields no
picture, an unreadable clipboard or an unsupported image type says so in the
notice -- it never leaves a silent gap in the draft.

The probe returns bytes, never a path. PEARL copies them into its own scratch
before the row keeps them, so a later clipboard change cannot rewrite a row
already sent to a model.

## Consequences

A screenshot can go from the screen to a row with one system screenshot and
one PEARL key, with no intermediate file the human has to name. The model still
cannot capture or read a clipboard on its own; only a human key starts the
read, so ADR 107 is untouched.

Cost: three platform adapters, each with its own command and failure mode, sit
behind the probe. A machine without the adapter installed gets a clear notice
and the path-paste fallback still works. Clipboard access on a headless or
remote session may be unavailable; that is reported, not guessed around.
