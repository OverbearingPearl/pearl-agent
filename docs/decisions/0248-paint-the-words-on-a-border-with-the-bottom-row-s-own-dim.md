# 248. Paint the words on a border with the bottom row's own dim

Date: 2026-12-31

## Status

Accepted. Amends
[24](0024-why-the-surface-owns-weight-not-colours.md), whose decision named no
colour of ours at all,
[219](0219-write-the-badge-legend-on-the-queue-frame-s-bottom-rule.md), which
styled a legend's words in the pane's own ink, and supersedes the rule-key half
of [239](0239-give-a-rule-s-keys-the-accent-hue-and-its-border-the-terminal-s-own-dim.md).

## Context

The reading the human asked to have changed is the one on the frames. After
ADR 239 a rule's border was the terminal's own `DIM` while everything written
on it -- a pane's name, the key hint at the far end, the badge legend under the
rows, and the heading and footer of every card -- was the pane's own ink, bold
for a heading and a key. On the glass that made the border the quietest line on
the screen and the words it carries the loudest: a title in full ink and weight
sitting between two dim rule stubs outshouted the rows the frame exists to
frame. The bottom row of the screen already had the reading the human wanted:
its keys and sentences are furniture dim, with the key a little heavier
(`style::key()`).

## Options considered

- **Keep the words on a border bright and only drop their weight.** Rejected:
  full-ink words between two dim stubs still draw the eye to the frame rather
  than to the rows inside it, and the split from the bottom row stays.
- **Leave `rule_key()` as the style for a key on a border.** Rejected: a key
  on a border and a key on the bottom row are the same thing to the reader, and
  two styles saying "this is a key" drift apart the first time one is changed.
  `rule_key()` lost its last caller here and is removed.
- **Make every word on a border `style::dim()`, keys included.** Rejected: the
  hand has to find the key in a run of dim words, and the bottom row makes that
  distinction with weight plus the accent hue.
- **Give a border the bottom row's style, word for word: `style::key()` for a
  key, `style::dim()` for everything else.** Chosen: one rule for both, a
  border never raises its voice, and the key is still the part the eye lands
  on.

## Decision

`pearl_tui::style` (revision `d7a1554`) drops `rule_key()`: a key written on a
border is `style::key()` -- furniture `DIM` plus `BOLD`, with the accent hue
where `Theme::Color` -- and every other word on a border is `style::dim()`.
`border()` stays the terminal's own `DIM` from ADR 239.

`view::rule_title` paints a pane's name with `style::dim()`, and
`view::rule_hint` splits each pair the way the bottom row does: key
`style::key()`, sentence `style::dim()`. The queue's title shimmer keeps the
rule's dim for its quiet cells (`style::shimmer_spans(rest, style::dim(), ..)`)
so the moving crest is the only lit part of the title. `view::badge_legend`
gives each badge glyph `style::key()` and its word `style::dim()`.

`surface::card_top` no longer takes a style of its own: a card's name is
`style::dim()`. `surface::card_footer` drops its left-hand `paint` parameter
and paints both ends through one `surface::rule_words` helper, which splits a
run of border text on two cells of air, calls a word a key when it is a chord
(a `|`, `/`, `-`, `+`, `^`, `\` or `?` in it), a run of arrow marks, or one or
two bare letters or digits, and paints a key `style::key()` with everything
else `style::dim()`. The picker, read, files, telemetry and key screens
therefore read the same as the panes' rules.

## Consequences

Every border on the screen -- the queue frame's top and bottom rules, the
report's rule, and the chrome of every card -- is furniture dim, with only the
key the hand reaches for heavier. Nothing a border carries outshouts the rows
it frames, and there is one key style for the whole surface again.

`docs/architecture.md`, `docs/glossary.md` and `docs/keys.md` name the change.
A story locks it: `the_words_on_a_rule_wear_the_bottom_row_s_dim`,
`a_key_on_a_rule_wears_the_bottom_row_s_key_style` and
`a_card_s_border_words_wear_the_bottom_row_s_dim`.

Cost: a border's key and sentence are low contrast by design, so a human who
skims for a key has weight and, in colour, hue to go by -- and `is_key` is a
guess made from the shape of a word, so a new border caption whose first word
looks like a chord will come out weighted until the caption or the test is
corrected.
