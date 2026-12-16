# 82. Why the work in hand is bounded by weight

Date: 2026-12-05

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

[36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md) keeps the
newest twelve tool outputs whole and folds older ones into a line. The twelve are
"the work in hand", and the sentence that says so has been read as if twelve were
a size.

Twelve is a count. `KEEP_RESULTS = 12` measures how many outputs a request
carries, and nothing measured how much. A single `cargo test` prints forty
kilobytes without being unusual, so twelve of them are 480 KB -- about 120k
tokens, which is more than twice the default fold point of 48k. The request is
therefore folded and still too large, and the runner's answer to a request the
endpoint refuses for length is the one path in which words really go missing:

```rust
while messages.len() > 3 && weigh(&messages) > self.fold_at() {
    messages.remove(1);
}
```

Whole rounds are dropped from the front and replaced with a line saying how many.
The log keeps them, but the request does not have them and no tool in it can
reach them (see [79](0079-why-a-folded-line-can-be-asked-for-again.md)).

So the fold point was a number the design trusted and never enforced. The
consequence is not a rare edge: a night of shell work is exactly the shape in
which every output is large, and those are the nights the fold exists for.

## Options considered

- **Leave the tail at twelve whatever it weighs, and let the fallback drop
  rounds.** That is where the code was, and the ADR exists because that is
  not an answer: the fold buys nothing on exactly the nights it was written
  for, and the fallback that answers for it is the one path that takes words
  out of a request.
- **Carry twelve and shorten each output.** A head and a tail of every large
  output bounds the request in four lines of code. It also mangles what the
  round in hand is answering from -- the thing the request exists to answer --
  and a `cargo test` failure in the middle of the output is exactly the part a
  head and a tail cut off.
- **Fold the newest output too when the tail is over budget.** The arithmetic
  is clean and the round is unusable: a model shown a stub of what it has just
  run has nothing to answer from, and pays a tool call to fetch back what it
  had a moment ago.
- **Make `keep` smaller -- four, say -- and be done.** Four still says nothing
  about weight: four outputs of forty kilobytes is the same 160 KB as twelve,
  and the fan-out case the count was for -- forty small reads in one answer --
  is lost to a number chosen for a case it does not fit.
- **Fold only when the seam has moved, and let the budget wait for it.** The
  seam is priced in cache misses, and a request that waits for it goes over the
  point it was folded at, is refused for length, and loses its oldest rounds.
  That trade is the trade this decision refuses.

## Decision

**The tail a request carries is bounded by weight, and its rule lives in one
value.**

```rust
pub struct Fold { keep, step, tail: Budget, meter: Meter }

let fold = Fold::new(KEEP_RESULTS, RESULT_STEP, fold_at).metered(meter);
let did  = pearl_log::fold_results(&mut messages, part, text, &fold);
```

Three numbers decide one thing, and they are now one value rather than three
constants split between the log and its callers:

1. **`keep` -- the most the work in hand may hold**: twelve, unchanged. This is
   where the count still earns its place: it is a ceiling on fan-out, so a
   request that reads forty small files does not carry forty of them.
2. **`step` -- how often the fold line may move**: sixteen, unchanged, and
   priced in cache misses rather than in tokens. The bytes before the line are
   the prefix an endpoint charges a tenth for, so the line moves once every
   sixteen rounds.
3. **`tail` -- the most the work in hand may weigh**: `fold_at / 4`, at least
   1000 tokens. At the default 48k fold point that is 12k, which is a third of
   the request the fold point allows and leaves the folded conversation visibly
   smaller than the point it was folded at.

Two rules about how those numbers combine:

- **The newest output is carried whatever it weighs.** The budget bounds the
  tail; it does not take away the answer to the question just asked. A round
  shown a stub of what it just ran has nothing to answer from, and would spend a
  tool call to fetch back what it had a moment ago.
- **The seam yields to the budget, not the other way round.** If the work in
  hand cannot fit within `keep`, the line folds everything older than it at
  once, with no regard for `step`. A line that waited for the next group of
  sixteen would carry a request past the point it was folded at, and that
  request is the one that loses rounds. The cache is not what this trade is
  against: the bytes the rule changes are the ones just after the line, and the
  smaller the tail it leaves, the smaller the miss it causes.

`fold_results` answers with a `Folded { folded, whole, carried }` rather than a
count, so the row can say what it did: how many lines, how many carried whole,
what they weighed, and against what budget. A rule that can be enforced can also
be read.

## Consequences

- A night of large outputs stops being a night that loses rounds. The request
  stays under the point it was folded at, so the fallback that drops rounds from
  the front is reached only by a window that refuses a request the fold already
  brought under its own threshold -- the case `fold_at()` handles by halving the
  point against a measured ceiling.
- The tail is now smaller than twelve outputs in the case the count was meant
  for: twelve large outputs become three or four. That is the intended trade.
  What is lost is not bytes -- the log has them and the line carries its address
  -- it is the reader's convenience of a long verbatim tail.
- A tail over budget costs one extra cache miss on the round it is trimmed, and
  the trim leaves a smaller tail, so the next round's miss is smaller than the
  last one's. This is the one place where shortening a request and paying for a
  cache are on the same side.
- The budget is in the meter's scale, not in characters. `Fold::metered` is what
  makes the budget a budget: an unmetered weight compares a character count
  against a token figure and is off by whatever the meter has learned.
- The child's fold has no meter, because `run_child` holds settings and not a
  learned weight. Its budget is therefore `fold_at / 4` in characters, which
  still bounds a tail that was unbounded before; giving it the parent's meter is
  a separate change with its own reason.
- `TAIL_SHARE`, `TAIL_FLOOR`, `keep` and `step` are still numbers chosen from
  reasoning rather than from measurement ([36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md)
  says as much of its own). What has changed is that the one number that was
  missing entirely now exists, so a night can be measured against a budget
  instead of against an assertion.

Cost: a verbatim tail that can shrink to three outputs on a night of large
ones, a budget and a floor still chosen by reasoning, and a child's fold bounded
in characters because `run_child` holds settings and not a meter.
