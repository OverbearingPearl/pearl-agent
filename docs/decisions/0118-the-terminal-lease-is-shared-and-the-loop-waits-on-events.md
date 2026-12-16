# 118. The terminal lease is shared and the loop waits on events

Date: 2026-12-16

## Status

Accepted. Extends [27](0027-why-the-editors-are-crates-of-their-own.md) in
the same spirit: the machinery two screens share lives in a crate of its own.

## Context

Two screens of the family borrow the same terminal: `pearl-tui` in
`pearl-agent` and `pearl-keys-playground`. Each had written its own startup
probe, its own keyboard-flag push and pop, and its own event loop. The two
probes disagreed: the playground asked XTVERSION, the kitty flags and DA1 and
pushed three keyboard flags, while the surface asked only the keyboard
encoding through crossterm and pushed only the disambiguating flag -- so the
shifted chords the legend names were not reported by alternate keys. The
playground restored the terminal only on its happy path; a setup error after
raw mode left the shell reading keys it never asked for.

Both loops also drew first and polled second: the surface redrew a whole
frame every 100ms whether or not a word had changed, the playground every
50ms, and a runner state changed in another thread was seen only when the
poll happened to return. The ground's git status was read on the loop's own
thread every two seconds, so a subprocess could stand between a key and its
frame.

## Options considered

- Keep one loop per screen and align them by copy. Rejected: the two copies
  already disagreed once, and the next terminal quirk would be fixed twice.
- Take a TUI framework from another language (Bubble Tea, Textual) and port
  its runtime. Rejected: the surface already draws with ratatui, whose cell
  diff is the fast half; what was missing was a lease, a probe and a wait, not
  a component framework or a style engine.
- Put the shared machinery inside `pearl-text` or `pearl-clipboard`. Rejected:
  the editors are pure text engines with no OS dependency, and the clipboard
  owns a different subject.
- Extract a crate `pearl-terminal` in its own repository, consumed by both
  screens by a pinned git revision, and make both loops wait on events.
  Chosen.

## Decision

`pearl-terminal` owns three things and no policy about what a screen shows:

- `probe` asks the terminal for its name, its keyboard encoding and a DA1
  fence, and parses the replies with pure functions. The answer is a
  `Terminal` and an `Encoding`; the screen pushes the full flag set
  (disambiguate, report event types, report alternate keys) when the terminal
  speaks it. The probe runs after raw mode is on and before the event reader
  exists.
- `Screen` is a guard over the terminal lease: raw mode, the alternate
  buffer, bracketed paste, mouse capture and the keyboard flag stack. It is
  restored on `hand_back`, on `Drop`, and from a panic hook. The playground
  adopts it and loses its leak paths.
- `Runtime` turns a terminal event, a wake from any thread holding a `Waker`,
  or a tick the screen asked for into one blocking `next`. Key releases are
  dropped once, in the runtime, so no screen has to remember the filter.

A screen draws one frame per event or settled side effect. It asks for a tick
only while something can change without a key -- a running or awaiting row, a
queued row the human has not held (`Queue::moving`), an open aside, or a reply
still out -- at 33ms; otherwise it parks in the terminal's reader. The
surface's ground read moved to a background thread that wakes the loop; its
footprint read is throttled to once a second.

Colour is a separate decision. The attribute-only palette stays the default
where the terminal has not named colour support, in pipes, in tests and under
`NO_COLOR`; a 256-colour terminal adds a calm mid-tone hue to the same
semantic slots (running, asking, done, failed, notice, border, cursor, the
typed part of an example), each still beside an attribute and a glyph.
`PEARL_THEME=mono|color` overrides the guess.

## Consequences

An idle surface costs no frames and no wake-ups; a key is drawn as soon as
the terminal sends it; a runner change is seen on the next tick or wake; git
no longer stands between a key and a frame. Both screens name the same probe
and the same guard.

Cost: a new repository and a pinned revision to bump in two consumers when
the lease changes, and the runtime depends on `crossterm`'s `event-stream`
feature and `futures` (no tokio). The theme adds a second palette path that
must keep the monochrome contract, so every hue is chosen beside an attribute
and a glyph rather than instead of one.
