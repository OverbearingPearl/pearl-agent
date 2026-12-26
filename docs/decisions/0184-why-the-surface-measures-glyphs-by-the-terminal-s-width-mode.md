# 184. Why the surface measures glyphs by the terminal's width mode

Date: 2026-12-26

## Status

Accepted. Amends [133](0133-why-every-badge-is-a-glyph-an-ambiguous-width-terminal-cannot-widen.md)
and [102](0102-why-both-status-rows-share-one-punctuation.md).

## Context

A Windows report showed Chinese text left behind on the help card. The cause
was never the border characters: the card arithmetic measured text with
`unicode-width`, which bills an East Asian Ambiguous glyph such as `╭`, `─`,
`│`, `·` or `…` one column, while a Chinese Windows console drawing them
double-wide spends two. Every span after such a glyph advanced one column too
few, the line slid out of its rect, and because the surface redraws without
clearing, the cells the line no longer wrote kept the previous frame forever.

The quick fix swapped the card edges for ASCII (`+ - |`). That cured the help
card and the picker only: the telemetry card kept its own copy of the same
arithmetic, and body glyphs such as `·`, `…`, `—` and the bar marks pushed
`Paragraph` the same way. It also gave up the rounded box for a fault that was
not the box's.

ADR 133 refused a runtime probe because no portable way to ask existed. That
is no longer true on the one platform the setting belongs to: `pearl-terminal`
now measures an Ambiguous glyph on Windows with `crossterm::cursor::position`,
takes `PEARL_AMBIGUOUS_WIDTH=narrow|wide` as an override, and reports the
answer as `Terminal::width()`.

## Options considered

- **Keep the ASCII edges.** Already tried; leaves the telemetry card and every
  body glyph broken.
- **Make every glyph East Asian Neutral, as ADR 133 did for badges.** Works,
  but the box-drawing set, `·`, `…` and the bar marks have no neutral
  equivalents of the same look, and the card loses its shape.
- **Measure by the terminal's mode.** `pearl-tui`'s `fit` gains a process-wide
  `Width` (`narrow` by default, `wide` when the environment says so or the
  probe measured it), and every width measurement in this repository goes
  through it. Chosen.

## Decision

`pearl-tui` 0.14.3 exports `fit::Width`, `fit::width`, `fit::set_width` and
`fit::char_width`; `width_of` and every `fit` helper dispatch to
`unicode-width`'s `_cjk` variants in wide mode. `pearl-terminal` 0.1.4
measures the mode and exposes `Terminal::width()`.

`App::set_terminal` hands the probed width to `fit::set_width` before the first
frame. `pearl-ui` no longer calls `unicode-width` directly: `paint.rs`,
`surface.rs`, `tables.rs`, `view.rs`, `snapshot.rs` and `lib.rs` all measure
through `crate::fit`. Every `Paragraph::new` in `surface.rs` is replaced by
`paint::paragraph_line` / `paragraph_lines` / `paragraph_text`, because ratatui
advances by the narrow width inside `Span::render`; `paint` draws a grapheme
itself and advances by `fit::char_width`, so the drawn cells and the arithmetic
agree in both modes.

The cards and the picker go back to the rounded edges, `b24f43f7`'s ASCII
edges are reverted.

## Consequences

On a Chinese Windows console set to ambiguous-wide, cards, pickers, the read
view and the telemetry dashboard keep their rounded edges and their right edge
lands where the arithmetic put it; no cell is left holding a previous frame.
On a narrow terminal nothing changes.

Cost: the width is settled once per process in a `OnceLock`, so a story that
needs the wide mode must run in its own test binary (`PEARL_AMBIGUOUS_WIDTH=wide`)
or before the first `width()` call -- it cannot be flipped mid-run. Text drawn
by a widget we do not own (ratatui's own `Block` borders) still advances by the
narrow width; the surface draws its own boxes, so the exposure is limited to
`Block::border_type` in the key playground.
