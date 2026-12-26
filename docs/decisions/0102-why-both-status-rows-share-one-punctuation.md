# 102. Why both status rows share one punctuation

Date: 2026-12-13

## Status

Accepted. Amended 2026-12-13: the meter joined the header, `≈` is tight
against the amount with no spaces, and the balance's trailing time is a
countdown rather than an age. Amended again 2026-12-13: the `think` and `ctx`
words were dropped from their readings. Amended a third time 2026-12-13: the
field separator became the spaced `⋮` (U+22EE), reversing a brief single-column
`∙` that read as too dense against the words around it. Amended a fourth time
2026-12-13: a key hint briefly hugged its reading with no space before the `(`;
amended a fifth time the same day, the paired hints ` (m|M)`, ` (e|E)`, ` (w|W)`
took their leading space back while `(\)` stayed tight, and the separator gave
up its leading space to become `⋮ `.

## Context

The two rows of furniture were written at different times and inherited
different marks. The header separated fields with ` | `; the action row
separated them with ` · `. The header named changeable keys as `(m/M)`, while
the help table and the action row named the very same keys as `m|M`, `j|k`,
`PgUp|PgDn`. Meanwhile `·` also lived *inside* readings: `ctx 0k/400k·⅜`
and `bal ¥4.57·now`. A slash stood for alternate keys in one place, for a path
in another, for a model namespace in a third, and for a group of equal spend
windows in a fourth.

None of these marks was wrong alone. Together they asked a reader to decide
from context whether a separator meant a new field, an attached reading, a
choice of keys, or part of a name. The header was also the longest line on the
screen, so the ambiguity landed exactly where a person looks most often.

## Options considered

**Keep two field separators and only normalise the key hints.** Rejected: one
meaning would still have two spellings, and the two rows would still read as
different grammars.

**Use ` | ` on both rows and `/` for alternate keys.** Rejected: `/` already
belongs to paths (`~/proj`), model namespaces (`deepseek/flash`) and merged
window names (`5m/1h/1d`). Borrowing it for keys would make the most crowded
mark in the interface carry a fourth meaning. It also disagrees with the
action row, which already uses `|` to mean "one of these keys".

**Keep `·` inside readings and reserve ` · ` for fields by spacing alone.**
Rejected: the distinction would exist only in whitespace, and the eye does
not reliably read a difference between a spaced and an unspaced dot.

**Give every mark one job: a separator between fields, `|` between alternate
keys, a space inside one reading, and `/` only inside a name.** Chosen.

A later pass asked the separator to spend fewer columns. A spaced ` · ` costs
three columns between every pair of fields, and a full header has a dozen of
them. One field mark was tried unspaced and at a single column:

**`│` (box drawing vertical) or `•` (bullet), unspaced.** Rejected: both are
East Asian Ambiguous. `fit` counts them as one column, but a Chinese terminal
is free to draw them as two, so the row would overflow by the very columns it
meant to save -- a wrong count is worse than a wide mark.

**`∙` (U+2219 BULLET OPERATOR), unspaced.** Tried and reverted: one full column
and East Asian Neutral, so the count was honest, but a single dot pressed
against `deepseek-chat` and `main` read as part of those words. The row looked
dense rather than compact, and the mark lost the job of marking a boundary.

**`⋮` (U+22EE VERTICAL ELLIPSIS), spaced on both sides.** Tried: the spaces
gave the mark air on either side, so it read as a boundary again and resolved
the density complaint; the three vertical dots are more conspicuous than a
middle dot at a glance. U+22EE is East Asian Neutral like U+2219, so the glyph
itself stays one column in every terminal and `fit`'s three-column budget was
true to the glass. But a dozen fields spent about two dozen columns on spacing
alone.

**`⋮` with a trailing space only (`⋮ `).** Chosen after that: the space after
the mark still parts it from the next field, while dropping the one before it
gives back a column per field to the readings. The glyph stays Neutral, so the
two-column budget is as honest as the three was.

## Decision

The header, the meter and the action row use one grammar:

- `⋮ ` separates fields. It means the same thing on every row: an East Asian
  Neutral mark with one trailing space, enough to read as a boundary without
  paying for a space on each side. It lives in `pearl_core::FIELD_SEP` so no
  row can spell it differently.
- `|` joins alternate keys, in a key hint `(m|M)` or in an action `PgUp|PgDn`.
  Parentheses still mark a key hint; no field is parenthesised. Every key hint
  hugs its value without a space before the `(`: `deepseek-chat(m|M)`,
  `low(e)`, `0k/128k ⅜ (w)`, `plain(\)`, `aggr(A)`, `ttl 4(t)`, `lanes 2(N)`.
  A fraction reading carries a space on each side of itself (` ⅜ `), so the
  window keeps its air before the `(w)` without the hint owning that space.
- A space joins parts of a single reading: `0k/400k ⅜`, `bal ¥4.6 297s`.
  `≈` is part of the amount, not a field: `1h/1d≈¥0.0042`.
- `/` stays inside names: a path, a `house/model` label, or the equal windows
  folded into `5m/1h/1d`. It never separates fields or keys.
- `label:value` remains for compact machine facts (`git:main`, `net:on`,
  `write:~/proj`); a human reading takes a plain space (`mem 41M`, `bal …`).
- A reading is named by its value, not a category word. The effort is `low`
  or `auto` and the window is `22k/128k ⅜`: the `(e|E)` and `(w|W)` keys beside
  them say what they are, and the words `think` and `ctx` were only padding.

Marks on a value are not field punctuation: `≈` still says an amount is
arithmetic, `~` still says a balance is stale, and `…` still says a row lost
readings to width. The one-line `settings_line` follows the same grammar, so a
surface with no column budget does not invent a second language.

## Consequences

A key hint and an action key are spelled the same way, so the help table, the
header and the bottom row teach one keyboard. Every field pays two columns for
its separator: one for the Neutral glyph, one for the space after it. The
`think` prefix gave back six columns and `ctx` four, so the row is shorter than
it was before this punctuation pass. The two width stories in `config-tests.rs`
that test squeezing the bill off the row were set at 86 and 96 columns to keep
that scenario true at this width. No reading was removed: the values, keys and
machine labels are all still on the row.

Stories in `pearl-tui/tests/config-tests.rs` and `layout-tests.rs` pin the
spelling of a key hint and the share beside a window; `window-tests.rs` pins
the meter's label and its tight `≈`. `docs/architecture.md` states the
grammar beside the example rows.

Cost: a shared constant in `pearl-core`, a handful of string literals and
their stories changed; there is no new dependency, state or branch in the
draw path.

## Amendment: both ends of a rule, and the report's margin

A rule used to open flush with its name and close with `──` after the keys.
The two ends now agree: a short `──` stub and a space open the name, so
` ── queue 1-2 of 2 ────  ⇧⇩ task ⋮ ... ──` is framed at both ends rather
than cut off at the left. `RULE_STUB` in `pearl-tui::view` is its one spelling.

The report's words and the bottom row's keys each keep one column of air at
the left. The row already had it; the report now sets the same left padding on
its block, and lays its lines out at the narrower inner width so nothing is
clipped at the right. Narrowing that width exposed a bug in `wrap`: a break on
a space carried the space into the next line, which pushed a wrapped sentence
one column deeper than the key it hung under. `wrap` now drops the space that
broke the line; the continuation hangs exactly under its key.

Neither change alters the field punctuation above. The stub is furniture on
the border, not a separator between readings; the margin is air before a page
of text, not a field.

## Amendment: the one-line messages keep the margin too

The aside and the notice sit between the report and the prompt. Both were
drawn with a bare paragraph, flush against the left edge while the header,
the report and the bottom row each kept one column of air. They now carry
the same space: a screen has one left edge, and two short messages that start
at it while everything else is inset read as pages the terminal cropped.
This is air before a line of text, not a field, so it adds no punctuation and
changes none; the address examples already opened with their own space and
were left alone.

## Amendment: the margin moved out of the strings

[103](0103-why-the-surface-owns-the-edges.md) supersedes the spelling of both
margins. They are no longer spaces in format strings: the surface now owns
one column at each edge and hands every row a rectangle inside it. What this
decision said about punctuation is unchanged -- the stub is border furniture
and the margin is air, neither a field separator.
