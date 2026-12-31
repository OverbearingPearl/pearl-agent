# 239. Give a rule's keys the accent hue and its border the terminal's own dim

Date: 2026-12-31

## Status

Accepted. Amends
[24](0024-why-the-surface-owns-weight-not-colours.md), whose decision named no
colour of ours at all, and
[219](0219-write-the-badge-legend-on-the-queue-frame-s-bottom-rule.md), which
styled a legend glyph as a key. Amended by
[248](0248-paint-the-words-on-a-border-with-the-bottom-row-s-own-dim.md), which
dropped `rule_key()` and put every word on a border back on the bottom row's
style.

## Context

A rule carries words: its pane's name, the keys that move the window, and the
badge legend under the rows. Two things about how those words were painted did
not read on the glass.

`pearl_tui::style::border()` drew every rule in `Color::Indexed(240)` plus
`DIM`. The slot was a fixed grey chosen for a palette PEARL cannot see, and on
the human's terminal it landed darker than the words the rule surrounds: a
border whose own ink is the darkest thing on the screen competes with the
reading it frames. The fix is the terminal's own dim -- `DIM` over whatever
foreground the human chose -- and no grey of ours. This is the same argument
[ADR 24](0024-why-the-surface-owns-weight-not-colours.md) made against named
colours; a 256-colour index is the same guess with more care, and it failed the
same way.

The rule's hint split a key from its sentence with weight alone: the key was
`strong()` (`BOLD`) and the sentence beside it was the pane's ink. The badge
legend under the rows splits the same pair a different way -- the glyph takes
`key()` and the word is plain ink -- so the two halves of one frame taught two
different ways of saying "this part is the key". The legend's own style is
`key()`, which adds the furniture `DIM`; on a rule the key cannot wear that,
because a dim key on a dim rule is a key nobody reads.

## Options considered

- **Leave the key plain and only the sentence in the pane's ink.** Rejected:
  the two parts of the hint then read as one run, and the hand has nothing to
  look for.
- **Reuse `style::strong()` for the key.** Rejected: weight alone is the same
  signal the rule's own title and the badge legend's glyph already carry, so a
  rule of bold words gives no clue which word is a key. `pearl_tui::style::key()`
  says it with the accent hue but adds `DIM`, which a rule's key cannot wear.
- **Keep the grey slot and lighten it to about 245.** Rejected: still a fixed
  index the human's terminal maps through its own palette.
- **Give a rule's key its own style, `rule_key()`: `BOLD` plus the accent hue
  when the terminal named colour support, `BOLD` alone otherwise, never `DIM`;
  and strip `border()` down to plain `DIM`.** Chosen: the hue says where the
  fingers go without adding a glyph or a second weight, the sentence beside it
  keeps the pane's ink, and the split is the one the badge legend already makes.

## Decision

`pearl_tui::style` (revision `1e3824b`) drops the `RULE` grey slot, so
`border()` is `Style::default().add_modifier(Modifier::DIM)`. It adds
`rule_key()`, `hued(Style::default().add_modifier(Modifier::BOLD), ACCENT)`
-- weight and the accent hue when `Theme::Color`, weight alone when `Theme::Mono`,
never dim.

`view::rule_hint` paints a key with `style::rule_key()` and the sentence beside
it as raw ink, keeping the separator and the closing `──` at `style::dim()`. The
queue's top rule, the report's bottom rule and the badge legend under the rows
therefore split a key from its word the same way: the key is weighted and, where
the terminal has colour, blue; the words are the pane's own ink; the rule and
its separators are the terminal's ordinary dim. The `L` new-line flash badge is
unaffected: `paint::titles` clears the rule's style under its span before the
text is written, so the badge still draws reversed on `Reset` with no weight
and no dimness, which its story still asserts.

## Consequences

A rule no longer competes with the reading it frames, on any palette: it is the
terminal's own dim rather than a grey index that landed darker than the words.
The hint's key is told apart by hue as well as weight, matching the badge
legend, and a monochrome terminal loses only the hue.

`docs/keys.md` and `docs/glossary.md` name the split.

Cost: a rule's key now carries the accent hue, which
[ADR 24](0024-why-the-surface-owns-weight-not-colours.md) refused for the whole
surface -- `Theme::Color` already paints state and notice in hue, and `rule_key`
extends that to a key -- and two styles (`key()`, `rule_key()`) now say "this is
a key", one for a legend's dim run and one for a rule's own line, that must be
kept in step.
