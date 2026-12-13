# 101. Why a price belongs to the house, not the model name

Date: 2026-12-13

## Status

Accepted. Amends [99](0099-why-a-rate-card-is-a-snapshot-with-conditions.md).
Amended 2026-12-13: a bill also carries the model that answered it, so the
last approximation inside a house is removed.

## Context

ADR 99 chose OpenRouter's `/api/v1/models` as the first rate-card source
because it was the only one found with conditional pricing as structured
data. Cards were matched to a row by model-name suffix alone:
`card.key.ends_with(model)`. Nothing tied a card to the house whose money the
row actually spends.

That is a category error. A price is a statement about who bills whom, and the
house is the party that bills. A person who sends a key to `api.deepseek.com`
is charged by DeepSeek, in CNY, under DeepSeek's Beijing-time peak schedule.
OpenRouter's list price for the same model id is what OpenRouter charges a
customer who routes through it, in USD, under UTC rules. The first version of
this feature would have put `est … USD` on a line whose balance read
`4.57 CNY` -- two different currencies on one status row, one of them not the
vendor's charge at all. A card is only meaningful together with the house it
came from.

Two further facts made the original matching unsafe. `ends_with` lets
`deepseek-flash` borrow any vendor's similarly named card, and the card was
loaded once at launch and pinned in the surface, so pressing `m` to switch
rows left the old model's price on the new row.

DeepSeek already publishes its prices as Markdown at
`api-docs.deepseek.com/zh-cn/quick_start/pricing.md`: a stable table, one
column per model, six prices per model, currency and peak hours stated
explicitly. ADR 99 rejected "scrape vendor pages" for HTML pages with no
stable schema; this is neither, and the reason does not hold for it.

## Options considered

**Keep model-name-only matching against OpenRouter.** Rejected: it prices a
yuan charge in dollars and borrows cards across houses.

**Hardcode each vendor's prices in the crate.** Rejected for ADR 99's reason:
a price cannot stay right inside a binary, and a wrong price is worse than no
price.

**Pin one card at launch from the selected row.** Rejected: `m` and `M` change
the selected row without relaunching, so the pinned card would describe a
model the row no longer uses.

**Tag every card with its house, read each from its own source, and select at
draw time from the row.** Chosen. It keeps the currency and peak rules of the
house that actually bills, and the price follows the row for free.

## Decision

A `Card` carries the `house` it prices. A snapshot is a set of cards, each
with its house, key, currency, source and checked-at instant. Matching a card
to a row requires both the row's house and the row's model: a suffix match
within the model name is allowed, a cross-house match never is. A house with
no card stays silent rather than borrowing one.

Each source is parsed by its own house-aware parser:

- DeepSeek's own pricing page yields CNY cards with two Beijing-time weekday
  peak overrides (09:00-12:00 and 14:00-18:00, UTC+8).
- OpenRouter's catalog yields USD cards tagged `house = openrouter`, used only
  for a row that speaks to OpenRouter.

The surface holds the whole snapshot and selects a card at draw time from the
selected row. Switching the row therefore switches the card with no separate
state to invalidate. A vendor's reported `usage.cost` still wins over any
estimate.

A bill carries the house and the model that answered it, both stamped by the
runner: the house when the request went out, and the model captured before the
request was built (the answer can land after the human changed rows). The
meter prices each bill with that pair's card and that bill's own instant, so
moving the selected row cannot reprice an old bill into another currency or
another model's rate, and an hour-dependent rate is read with the hour the
request was made rather than the hour the window was drawn. A bill written
before attribution omits either name; a missing house is taken as the selected
row's house and a missing model as its model, the only cases where the row
stands in for the request. No current approximation remains for a bill that
named both.

Chinese public holidays are stated as a limitation: DeepSeek bills them as
off-peak, but no request-time rule can know them, so an estimate on such a
weekday reads peak. The status line is arithmetic labelled `≈`, never an
invoice, and this is one case where the arithmetic is known to be approximate
in a named way.

## Consequences

A price can no longer cross a house boundary, so the currency on the spend
line is the currency of the house that billed the tokens, matching the
balance beside it. Adding a source means adding one parser and one entry to
the source table; it cannot require changing how a card is matched or drawn.

The snapshot format changed to carry provenance per card, replacing the raw
OpenRouter response. A snapshot from the previous version has no `house` field
and is refused rather than read, so an upgrade never prices a DeepSeek row
with an old OpenRouter response. One refresh fetches every source; one source
failing skips only itself.

Stories: `pearl-money` unit stories for the DeepSeek table, Beijing peak
hours and house-exact matching; `pearl/tests/window-tests.rs` for the row that
switches houses and keeps its price with it.

Cost: one more parser and a second network read on the explicit refresh
command. A named limitation around Chinese holidays remains rather than a
holiday calendar dependency.
