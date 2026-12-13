# 99. Why a rate card is a snapshot with conditions

Date: 2026-12-13

## Status

Accepted. Amended 2026-12-13: a card now belongs to a house and is read from
that house's own source, so a DeepSeek key is never priced with OpenRouter's
USD list price. Amended again: amounts use currency glyphs, an estimate is
marked `≈`, and a window without a price is silent.

## Context

Token counts are supplied by the endpoint and belong in `Cost`. Money is not.
A price depends on the house, the model, the currency, the hour of the
request, the length of the prompt, whether the cache served it, and whether
the request went through a batch or a service tier. Vendors publish these
facts in pages, PDFs and a few APIs; most change a number without a
changelog.

A single `cached = 0.1x` constant would be a lie. Cache reads range from
four cents to twenty cents per million tokens across the houses in our
catalog; DeepSeek halves its price outside weekday peak hours; OpenAI and
Azure charge a higher rate above 272k prompt tokens; Anthropic prices a
five-minute cache write differently from a one-hour one.

## Options considered

**Hardcode a table in the crate.** Rejected. A wrong price is worse than no
price, and a price cannot stay right inside a binary.

**Scrape vendor pricing pages at launch.** Rejected by ADR 87 and by the
absence of a stable schema. A changed page becomes silent bad arithmetic.

**Take the first third-party price found and show it as a fact.** Rejected.
Third-party datasets often derive from one another; apparent agreement is
not verification. More seriously, a third party's price is what *they* charge
at their counter, not what the vendor charges a key sent to the vendor's own
host. OpenRouter's USD list price for `deepseek-flash` (~$0.15/M prompt) is
not the CNY price DeepSeek bills a key at `api.deepseek.com` (¥1/M off peak,
¥2/M peak). Showing the former against the latter put a dollar figure on a
yuan charge, with no conversion, and used UTC peak rules where DeepSeek uses
Beijing time. That is a wrong number, not an estimate.

**Keep a dated snapshot from each house's own source, price the conditions,
and always label the result an estimate.** Chosen. A card carries the house it
prices; matching requires the house *and* the model, never a model-name suffix
that could borrow another vendor's card.

## Decision

`pearl-money::price` owns a `Card`: the **house** it prices, a model key, a
currency, a base rate in billionths of the currency per token, ordered
conditional overrides, a source and a checked-at date. Integer rates avoid
float drift; the display keeps the vendor's currency and never converts or
sums across houses.

A condition is one of a small closed set: a strict minimum prompt length, a
weekday bitmask, and a half-open clock window that may cross midnight. Each
condition names the minutes-east-of-UTC of the zone its clock is stated in --
zero for OpenRouter's catalog, +480 for DeepSeek's Beijing peak hours. The
machine's local time is never read into a money decision. All matching
overrides apply in order, last writer per price field, with the base filling
what they leave out. An override carrying an unknown condition is skipped
rather than guessed at. The estimate is
`fresh × prompt + cached × cached + output × completion`, marked `≈`;
account-level discounts, promotions and post-hoc adjustments are not
included because a request cannot know them.

Each house is read from its own published source and the parsed cards are
kept with their provenance. Two sources are installed:

- **DeepSeek**, from its own `api-docs.deepseek.com/.../pricing.md`. This is a
  stable Markdown table, not an HTML page: one column per model, six prices
  (cache hit / cache miss / output, each off-peak and peak). The page names
  its currency as CNY and its peak windows as Beijing time Monday to Friday
  09:00-12:00 and 14:00-18:00. This is the number a key sent to
  `api.deepseek.com` is actually billed at, so it is the card that house gets.
- **OpenRouter**, from the public `/api/v1/models`. Prices are USD with
  structured overrides for long context and UTC peak hours. Its cards are
  tagged `house = openrouter` and are used only for a row that speaks to
  OpenRouter; they never price another house. Its sample catalog had 466
  models and 86 long-context overrides; one malformed price (`9m0.3`)
  confirmed that a bad value must be dropped rather than read as zero.

Chinese public holidays are the one condition DeepSeek states that a
request-time estimate cannot evaluate: on a holiday that falls on a weekday
the line will read peak where the vendor bills off-peak. That limitation is
named rather than hidden; a general holiday calendar is a larger dependency
than a status-line estimate warrants.

Refresh is the explicit `pearl price` command with `--allow-network`. It
reads every source into one snapshot beside the config, replacing the old
file only after at least one card parses; a single source failing is skipped
rather than throwing away the other houses' prices. A launch reads the
snapshot and never reaches the network to draw a number (ADR 87). The surface
holds all cards and picks one at draw time from the selected row's house and
model, so pressing `m` or `M` cannot leave a previous model's price on the
line. Without a card for that house and model, the meter is silent: the token
total is already on the first row and a second copy earns no space. A
vendor's `usage.cost`, where available, is an actual-value path and stays
distinct from `≈`.

There is no timer on `prices.json` and none is wanted. A refresh supplies a
new *set* of rates and rules after a vendor changes its published page; it
does not make an already-held rule more current. Peak and night discounts are
conditions stored in the card -- DeepSeek's Beijing windows and weekday mask,
OpenRouter's UTC windows -- and `rate_at` evaluates them against the clock of
each bill, not the clock of the draw. A card captured at noon still prices an
evening request at the evening rate, and a peak-hour bill keeps its peak rate
when the window is drawn after the peak. A timer would spend a network round
trip to rediscover a rule the card already holds, and would make drawing
depend on the network. The human refreshes when a vendor announces a change;
the checked-at stamp on each card is there to say how old that decision is.

Amounts are written with one glyph where the currency has one: `¥` for yuan,
`$` for dollars, `€` and `£` for the other two we know. Credits have no
currency and are written bare, so the absence of a sign is the mark of
points; a unit we do not know keeps its name rather than borrowing a sign.
An estimate carries `≈`, tight against the number; a bare amount is what the
endpoint reported. Amounts take two significant figures: `4.57` reads `4.6`,
`0.006962` reads `0.0070`, and a small bill never rounds away to zero. No
symbol converts between houses.

## Consequences

Estimates are arithmetic, not invoices. They answer "roughly what did this
cost under the card I have", and the card's date is part of the reading a
human should check before trusting it. A stale card is a source problem,
not a bug in the arithmetic.

Discount rules are intentionally not a general expression language. New
rule kinds arrive with a story and a source; what cannot be evaluated at
request time stays out of the estimate.

Stories: `crates/pearl-core/src/price.rs` unit stories for conditions,
currency and malformed data; `crates/pearl/tests/window-tests.rs` for what
the person reads.

Cost: one explicit refresh command, one snapshot file, and an arithmetic
module whose answer is always marked as an estimate.
