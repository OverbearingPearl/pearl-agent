# 102. Why both status rows share one punctuation

Date: 2026-12-13

## Status

Accepted. Amended 2026-12-13: the meter joined the header, `≈` is tight
against the amount with no spaces, and the balance's trailing time is a
countdown rather than an age. Amended again 2026-12-13: the field separator
became the single column `∙` (U+2219, East Asian Neutral), and the `think`
and `ctx` words were dropped from their readings.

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
them. Options for one column:

**A spaced `·` kept but its spaces removed.** Rejected: an unspaced middle dot
against `deepseek-chat` and `main` is hard to see, which was the original
complaint about the dot inside readings.

**`│` (box drawing vertical) or `•` (bullet).** Rejected: both are East Asian
Ambiguous. `fit` counts them as one column, but a Chinese terminal is free to
draw them as two, so the row would overflow by the very columns it meant to
save -- a wrong count is worse than a wide mark.

**`∙` (U+2219 BULLET OPERATOR).** Chosen: one full column, East Asian Neutral,
so every terminal draws it in the column `fit` budgeted. It reads as a dot --
the same meaning as before -- only bolder and alone.

## Decision

The header, the meter and the action row use one grammar:

- `∙` separates fields. It means the same thing on every row, and costs one
  column. It lives in `pearl_core::FIELD_SEP` so no row can spell it differently.
- `|` joins alternate keys, in a key hint `(m|M)` or in an action `PgUp|PgDn`.
  Parentheses still mark a key hint; no field is parenthesised.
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
header and the bottom row teach one keyboard. Every field now pays one column
for its separator instead of three, so a header with a dozen fields gives back
about two dozen columns to the readings -- the directory can stay longer and
the money stays on the row at widths that used to drop it. Two width stories in
`config-tests.rs` were narrowed to keep testing the squeeze they were written
for. Dropping `think` and `ctx` gave back six and four more. No reading was
removed: the values, keys and machine labels are all still on the row.

Stories in `pearl-tui/tests/config-tests.rs` and `layout-tests.rs` pin the
spelling of a key hint and the share beside a window; `window-tests.rs` pins
the meter's label and its tight `≈`. `docs/architecture.md` states the
grammar beside the example rows.

Cost: a shared constant in `pearl-core`, a handful of string literals and
their stories changed; there is no new dependency, state or branch in the
draw path.
