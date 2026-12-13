# pearl-money

What a house says is left, and what a token bill is worth.

A balance is one number a vendor publishes about an account or a key. A rate
card is one snapshot of a vendor's prices with the conditions under which each
rate applied. Neither is part of the queue; both are facts about the house a
selected row is talking to, so they live beside the provider adapter rather
than under `pearl-core`.

No currency is converted and no two houses are summed. An estimate says `est`;
a number the endpoint reported as money says `actual`.

## A card belongs to a house

A `Card` names the house whose money it prices. Matching a card to a row
requires both the house and the model: a DeepSeek row can never borrow
OpenRouter's USD list price for a similarly named model. Each house is read
from its own source on an explicit `pearl price --allow-network`:

- `deepseek` -- its own `pricing.md`, in CNY, with Beijing-time peak hours
  (Mon-Fri 09:00-12:00 and 14:00-18:00, UTC+8) and separate cache-hit,
  cache-miss and output rates. Chinese public holidays cannot be evaluated at
  request time and are stated as a limitation.
- `openrouter` -- the public `/api/v1/models`, in USD, used only for a row that
  speaks to OpenRouter.

The snapshot stores each parsed card with its provenance and checked-at
instant. The surface loads all cards and picks one per draw from the selected
row, so switching the model or house moves the price with it. A house with no
card stays silent rather than guessing. A snapshot without house attribution
is refused, so an old OpenRouter-only file never prices a DeepSeek row (ADR
99, ADR 101).
