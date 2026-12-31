# 219. Write the badge legend on the queue frame's bottom rule

Date: 2026-12-30

## Status

Accepted. Amends
[133](0133-why-every-badge-is-a-glyph-an-ambiguous-width-terminal-cannot-widen.md),
whose cost note left the badge legend to the glossary and the `?` screen.
Amended by
[239](0239-give-a-rule-s-keys-the-accent-hue-and-its-border-the-terminal-s-own-dim.md),
which gave the legend's styling to a rule's keys as well, and by
[248](0248-paint-the-words-on-a-border-with-the-bottom-row-s-own-dim.md), which
put the legend's words back on the border's own dim.

## Context

A task row's state is one glyph, and ADR 133 chose glyphs that are less
familiar than `●` and `×`: `◌ ◉ ? ⏸ ✓ ✗ ⊘ ⋄ ✎ ⏏ ⤓`. Its cost note said so:
"the legend and the glossary carry more of the reading than they did", and the
legend in that sentence was the key row at the bottom of the screen -- which
names keys, not badges. The only place that ever spelled the badge set out was
the `?` key screen and the glossary, so a human looking at a row of badges had to
open a screen that closed the queue, or a file, to learn what one meant. The
queue frame's bottom rule was a bare rule with nothing on it.

## Options considered

- **Leave the reading to `?` and the glossary.** Rejected: `?` is a screen
  away and closes what the eye was reading, and a glossary is a file. A badge
  whose meaning is not on the glass it sits on is a glyph nobody learns.
- **Print a legend line inside the queue pane above the rows.** Rejected: the
  pane's rows are the scarce space (ADR 205 keeps one spare row below the
  cursor), and a line inside the frame pushes work off the glass.
- **Put the legend at the right end of the queue frame's bottom rule, whole or
  nothing.** Chosen: the border is furniture that already spends its top rule
  on a hint, the bottom rule was empty, and the same rule the top hint obeys
  -- drop it whole when the width cannot hold it -- keeps a narrow terminal's
  rule a rule.
- **Keep the full ` · ` separator.** Rejected: with every word spelled out
  the legend is 127 cells with it and 116 with `· ` after each entry, and the
  120-column window the rest of the surface is fitted to (see the queue hint's
  cell budget) gets the legend only with the tighter form.

## Decision

`paint::rounded_box` takes an optional legend line for the bottom border,
right-aligned in the inner span the way `titles` right-aligns the top rule's
hint. `view::badge_legend` builds it from the same badge constants the rows
draw (`badge`, `HELD`, `CHANGED`, `COMMITTED`, `LANDED`), in the order a row
wears them: `◌ queued· ◉ running· ? asks· ⋄ held· ⏸ paused· ✓ done· ✗ failed· ⊘
cancelled· ✎ changed· ⏏ committed· ⤓ landed`. A glyph is styled as a key and
its word dim, the same weight split the top hint uses; the line is padded with
one cell of air at the left and closed by `──` before the corner. The question
badge says `asks` rather than `asking` so the whole legend fits a 120-column
window; when the inner span cannot hold it, the legend is dropped whole.

## Consequences

The meaning of every badge row glyph is on the glass beside the rows, at the
right end of the queue frame's bottom rule, and a 120-column window shows it.
A narrower window shows the bare bottom rule, as before. The legend and the
rows draw from the same constants, so a glyph that moves moves in both places
at once. `docs/keys.md`, `docs/glossary.md` and `docs/architecture.md` name the
legend beside the badge sets they already list.

Cost: the queue frame's bottom rule spends up to its full inner width on the
legend at narrow widths, and the words are a second copy of the badge set that
must be kept in step with the glossary and the ADRs.
