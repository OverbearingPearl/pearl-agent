# 103. Why the surface owns the edges

Date: 2026-12-13

## Status

Accepted. Amends [102](0102-why-both-status-rows-share-one-punctuation.md):
the margin described there is now a ring on a box, not a space in a string.

## Context

The first margin was a space in a format string. The header, the report's
words, the bottom row, the aside and the notice each prefixed one, and each
was found and fixed separately. A row that forgot its space started flush
against the terminal and read as a page the glass had cut. Two repairs in a
row were two more `format!(" {line}")` calls; a third would have been a third.

The deeper problem was that the same column was being described in three
different ways. Some rows carried a literal space; the report used
`Block::padding`; the right edge was a `width - 1` subtraction in the pane
and a `width - 2` fit in the furniture. They agreed by discipline, not by
construction, so any one of them could move without the others.

Textual names these relationships precisely, and the names are worth more
than the framework: a `margin` sits outside a widget and spends layout
space; a `border` is the ring the widget draws; `padding` is air inside the
border and comes out of the content; `offset` moves a box after layout
without resizing it or touching its neighbours. By default `box-sizing` is
`border-box`: adding padding shrinks the words, not the box. Ratatui gives a
`Rect` and no vocabulary for any of this.

## Options considered

Keep adding spaces where a row is flush: cheapest per edit, but the same
column keeps being rediscovered, and three spellings of one edge cannot be
asserted against as one fact.

Adopt a widget tree with CSS-like styles, as Textual has: it would give
inheritance and selectors, but ratatui is immediate mode and PEARL has a
fixed set of panes. The tree would be machinery carried for no promise the
screen makes.

Put the arithmetic in ratatui's `Block::padding` alone: it already shrinks
content, but it describes only one of the four rings, leaves the right-edge
guard and the row offsets as separate rules, and cannot be shared with the
furniture rows that have no block at all.

Name the four relationships as pure rectangle algebra, and let the draw
paths consume rectangles: enough vocabulary to remove every edge space, no
new runtime concept.

## Decision

`pearl-tui::frame` owns the vocabulary as pure rectangle algebra:

- `Insets` is four edges in Textual's clockwise order, with the one-value,
  two-value and four-value forms. One type serves margin, border and padding;
  which box it is subtracted from is what tells them apart.
- `Region` carries `margin -> border -> padding -> content`. It is
  border-box by construction: the layout allotment is the margin box, and
  the words live in the innermost rectangle. All subtractions saturate.
- `Offset` is the post-layout shift. It moves a row or a caret without
  changing a size, which is what a draft line and a terminal cursor need.
- `Surface` is the glass with one column of margin at each side. The left
  is air before the words; the right stays empty because a character in the
  last column arms the terminal's pending wrap, and the next thing written
  -- often an input method's composition -- scrolls the screen.

Top and bottom are not surface air. The header docks to the top and the
prompt or keys to the bottom; those rows are furniture, not margin. The
`Insets` type can express top and bottom, so a future surface can take them
without a new concept.

Every line of the surface is now rendered into a rectangle the surface
gave it. No line begins with a space that stands for an edge. The pane's
rule is a bottom border on a `Region`; its content is the rectangle inside
that ring. The rule stub lost the space it used to carry, because the
surface now owns that column. The queue's rows moved one column right: the
cursor is content and stays inside the padding, the same as the report's
words and the bottom row's keys.

Only indents that mean something inside a line remain as spaces: the gap
between a name and the next, a two-cell hanging indent, the key column in
help. Those are relative to the content box and travel with it.

## Consequences

A screen's edges have one owner. Adding air to the left means changing
`Surface::EDGE`, not hunting format strings; a narrow box cannot underflow
because every subtraction saturates. A story can assert the box a row was
given rather than counting spaces in a rendered string.

The cost is one module of rectangle arithmetic and a migration of every
draw path, including the picker, the reader and help. Rendered output is
unchanged except for the queue's new column, and the full suite pins that:
a row that loses the margin fails a screen story.

Stories live in `crates/pearl-tui/tests/frame-tests.rs` for the algebra and
`layout-tests.rs` for the whole surface.

Cost: one module of rectangle arithmetic and a migration of every draw path,
including three full-screen overlays. No dependency, state or new terminal
call; the queue's one-column shift is the only change a person sees.
