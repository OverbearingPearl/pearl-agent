# 133. Why every badge is a glyph an ambiguous-width terminal cannot widen

Date: 2026-12-21

## Status

Accepted. Amends [24](0024-why-the-surface-owns-weight-not-colours.md), which
named the badge set, and extends [102](0102-why-both-status-rows-share-one-punctuation.md)'s
rule to the badge column. Amended 2026-12-25: the paused badge is `⏸` U+23F8,
a pause mark rather than the broken stem `¦` that read as a smudge between
words. Amended by
[219](0219-write-the-badge-legend-on-the-queue-frame-s-bottom-rule.md): the
badge legend the cost note named now sits on the queue frame's bottom rule.

## Context

A badge was chosen for its meaning and one column was assumed for it. ADR 102
had already refused `│` and `•` because `unicode-width` bills an East Asian
Ambiguous character one cell while a terminal set to draw ambiguous characters
wide draws two. The badge column then kept five characters of exactly that
class -- `○ ● ‖ × ◇` -- so a row could overflow by the width of its own badge,
and the column of the reading at the row's right edge slid left of its header.
`fit::width_of` and `badge_at` count `chars().count()`, so the drawing code
cannot see the difference.

The same glyphs sit in blocks the default monospace faces do not all cover
(JetBrains Mono, DejaVu Sans Mono, Menlo, Consolas), so what the human saw
depended on which fallback font the operating system happened to have, and
a fallback glyph is not guaranteed to stay one cell wide.

## Options considered

- **Keep the glyphs and state the ambiguity as a known cost.** ADR 63 accepted
  it for the cursor, and it costs only a re-drawn row. A badge is drawn on
  every row, so the same cost is paid on every row at once.
- **Add a runtime probe of the terminal's ambiguous-width setting.** No
  portable way to ask; the answer would be a guess about a setting the code
  cannot read.
- **Add an ASCII fallback table.** It answers the font question, not the width
  one, and doubles the glyph set every story has to know.
- **Choose one glyph per state from East Asian Neutral only, and prefer the
  ones the default monospace faces carry.** Chosen. A row's badge is a cell in
  every terminal, in every font the terminal falls back to, and the table is
  still one glyph per state.

## Decision

Every badge, the held row's mark and the live mark in the header are East
Asian Neutral or Narrow:

`◌` queued, `◉` running, `?` awaiting input, `⏸` paused, `✓` done, `✗` failed,
`⊘` cancelled, `⋄` held, `✎` changed, `⏏` committed.

Each one keeps the meaning ADR 24 gave the set: hollow for a row that asks
nothing, solid for one in hand, two uprights for a pause, a diamond that is
angular where the queued row is round. A story that reads a glyph reads the
constant, not a literal; `queue.rs`'s text summary draws `⊘` for a cancelled
row so the mark does not say two things in two places.

## Consequences

`fit::width_of`'s count and the terminal's cells agree, in every terminal, for
the badge column. No badge depends on a fallback font for its width.

Cost: the characters are less familiar than `●` and `×`, so the legend and the
glossary carry more of the reading than they did, and `✎ ⏏ ⋄` are still not in
every default face -- what they lost is the width argument, not a font
guarantee.
