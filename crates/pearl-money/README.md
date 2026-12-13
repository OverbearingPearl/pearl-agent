# pearl-money

What a house says is left, and what a token bill is worth.

A balance is one number a vendor publishes about an account or a key. A rate
card is one snapshot of a vendor's prices with the conditions under which each
rate applied. Neither is part of the queue; both are facts about the house a
selected row is talking to, so they live beside the provider adapter rather
than under `pearl-core`.

No currency is converted and no two houses are summed. An estimate says `est`;
a number the endpoint reported as money says `actual`.
