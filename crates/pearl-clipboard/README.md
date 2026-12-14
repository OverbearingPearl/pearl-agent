# pearl-clipboard

The system clipboard, in both directions, on each of the three platforms PEARL runs on.

A terminal hands a program text through bracketed paste, never pixels, and an
OSC 52 write has no readback. So the clipboard the human actually uses lives
outside the terminal, and reaching it means asking the operating system. This
crate owns that one question, in both directions: read the words or the picture
that are on the clipboard, and put words back onto it.

The surface injects a clipboard implementation, so a story hands fixed bytes
and no test touches a real clipboard. Reads need bytes; writes judge exit
status, because `pbcopy`, `xclip` and `wl-copy` succeed without printing
anything. Text is carried exactly, trailing break included. Pictures are
offered as PNG, JPEG, WebP or GIF; the image types and the human's size guard
come from `pearl-image`; nothing here knows a row, a provider or a queue.

## In the family

`pearl-clipboard` sits in the adapters layer and depends only on `pearl-image`
in core. `pearl-tui` is its only caller. The editor crates stay OS-free: the
surface feeds clipboard words into their registers through the `feed_words`
entry points, and the editors keep owning how a paste lands.
