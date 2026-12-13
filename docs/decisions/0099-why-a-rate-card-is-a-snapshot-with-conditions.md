# 99. Why a rate card is a snapshot with conditions

Date: 2026-12-13

## Status

Accepted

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
not verification.

**Keep a dated snapshot from a structured source, price the conditions, and
always label the result an estimate.** Chosen.

## Decision

`pearl-core::price` owns a `Card`: a model key, a currency, a base rate in
billionths of the currency per token, ordered conditional overrides, a source
and a checked-at date. Integer rates avoid float drift; the display keeps the
vendor's currency and never converts or sums across houses.

A condition is one of a small closed set: a strict minimum prompt length, a
UTC weekday bitmask, and a half-open UTC clock window that may cross
midnight. All matching overrides apply in order, last writer per price field,
with the base filling what they leave out. An override carrying an unknown
condition is skipped rather than guessed at. The estimate is
`fresh × prompt + cached × cached + output × completion`, marked `est`;
account-level discounts, promotions and post-hoc adjustments are not
included because a request cannot know them.

The first source is OpenRouter's public `/api/v1/models`, the only source
found that carries conditional pricing as structured data. Its sample
catalog had 466 models, 86 long-context overrides and two time-window
schedules; one malformed price (`9m0.3`) confirmed that a bad value must be
dropped rather than read as zero. A vendor's own page remains authoritative
where it says more: DeepSeek's schedule excludes Chinese public holidays,
which the catalog's weekday rules cannot express.

Refresh is the explicit `pearl price` command with `--allow-network`. It
writes the raw response to a snapshot beside the config, replacing the old
file only after the new one parses. A launch reads the snapshot and never
reaches the network to draw a number. Without a card, the surface shows
tokens and says nothing about money. A vendor's `usage.cost`, where
available, is a future actual-value path and stays distinct from `est`.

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
