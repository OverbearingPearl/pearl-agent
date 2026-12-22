# 146. Why the surface paints cells directly on its hot path

Date: 2026-12-22

## Status

Accepted

## Context

A key press redraws the whole screen, and `surface_key_to_screen` measured
351,083 ns for one key plus a 140x32 frame over 40 settled rows. The row layout
was already cached, but every frame still went through ratatui's `Paragraph`,
`List` and `Block`: each widget swept its whole rectangle with
`Buffer::set_style` even when the style was `Style::default()`, allocated line
vectors, and re-segmented every span into graphemes on every frame. The frame
is mostly ASCII rows, borders and rules, so almost all of that work was spent
producing cells the widgets then overwrote.

## Options considered

- **Cache the finished frame and repaint only what changed.** Rejected: the
  focus moves on a key, the running clock ticks, notices outlive answers, and a
  cache is a second model of what the screen shows.
- **Keep the ratatui widgets and cache more layout.** Rejected: layout was
  already cached; the remaining cost was in painting and text segmentation.
- **Paint the cells directly through a tiny `Widget` adapter, keeping the
  buffer and terminal machinery.** Chosen.

## Decision

1. `crates/pearl-ui/src/paint.rs` adds `Paint(F)`, a `Widget` over an
   `FnOnce(Rect, &mut Buffer)`, and the cell-level helpers the surface needs:
   `line`, `row`, `paragraph_line`, `paragraph_lines`, `paragraph_text`,
   `rounded_box` and `bottom_rule`. The hot paths in `view.rs` and `surface.rs`
   use them; overlays (picker, read, telemetry, help) remain `Paragraph`.
2. An ASCII span writes one cell per byte; non-ASCII text delegates to
   ratatui's own `Span::render` so wide-character clearing and zero-width
   behavior stay ratatui's semantics. Layout arithmetic that the surface relies
   on (truncation, alignment, border order, title fitting) is kept exact.
3. A base style is filled only when it is not the default; a default fill is a
   no-op because the buffer starts reset.
4. `render_to_string` and `screen` reuse one thread-local
   `Terminal<TestBackend>` per size and reset its buffer before each paint, so
   the snapshot path reads exactly the cells a fresh terminal would hold.

## Consequences

- `surface_key_to_screen` falls from 351,083 ns to 46,926 ns, and a frame no
  longer allocates a new terminal or re-segments ASCII text.
- Nineteen golden frame fixtures produce the same cell and text hashes as the
  pre-change tree, so the direct painter has not moved a glyph, style or
  border.
- Overlays keep the widget path, so the direct painter is not a second
  reimplementation of everything ratatui draws.
- A future surface feature that depends on a ratatui widget's internals must
  either get a matching helper in `paint.rs` or use `Paragraph`.

Cost: roughly 435 lines in `paint.rs` recreate layout and border rules that
ratatui previously supplied, and the crate takes `unicode-segmentation` to
match its grapheme behavior. Every visual change to a hot-path widget now has
to be checked against the golden frames and the story that exercises it.
