# 148. Why the fold point is the only context threshold

Date: 2026-12-23

## Status

Accepted. Extends [147](0147-why-the-fold-point-is-fixed-at-three-eighths-of-the-window.md).

## Context

ADR 147 left one context-size knob, the window, and one derived threshold,
`fold_at() = window * 3 / 8`. The loop still kept three more figures that also
decided how much history a request carried:

- `auto_page` -- a deterministic harness summary of the oldest entries, taken
  when the request was still over `fold_at() * 3 / 2` after tool-output folding.
- The tail budget in `page_boundary`, `fold_at() / 4` -- a second token figure
  beside the fold point, deciding how much of the newest work stayed readable.
- The `auto_paged` branches in the round loop, which re-folded the request and
  cleared `seen_reads` whenever that summary fired.

Each of them was a second answer to a question the fold point already answered,
and each was a place the surface and the loop could disagree about where the
context stopped. The summary was also in tension with ADR 121: it was a second
writer of history the model did not write, and its text rendered as a fold the
model could not tell from its own page.

## Options considered

- **Keep `auto_page` as a safety net.** It fires only far past the fold point,
  and its deterministic summary is not the model's own statement about its
  work; keeping it means keeping a second threshold and a second author of
  history; rejected.
- **Keep `fold_at() / 4` as the tail budget.** A quarter of the fold point is
  the same number twice, and it silently overrode the fold point for the tail;
  the tail is bounded by the count of entries it holds; rejected.
- **Make the fold point the only weight in the loop.** The tail is measured in
  entries, a page is taken when the model writes one and the door says the
  request is over the line, and everything else that decided context size is
  removed; chosen.

## Decision

`page_boundary` takes its tail from the entries it leaves readable (the newest
eight) and from the exchange it must not tear, never from a token figure.
`auto_page` and the `auto_paged` branches are removed: a page is written by the
model (`take_page`) and no harness summary stands in for it. The only context
threshold is `fold_at()`, plus the learned refusal ceiling of ADR 57, which is a
measured endpoint fact rather than a second policy.

When a request is over `fold_at()` the surface shows it: the window reading in
the header paints its numerator in `alert` and leaves the window and the share
as quiet as they were. `alert` is the theme's own style, so a mono terminal
sees the weight and a colour terminal sees the hue.

A request that folds and is still over the line has no automatic shrink left
short of the endpoint's refusal. That path already exists: a length refusal
records the ceiling, the fold point becomes the smaller of the fixed share and
half that ceiling, and the round is trimmed. It is now the whole story rather
than the fallback behind a harness page.

## Consequences

One number decides whether context is over the line, and the surface and the
runner read the same number. There is no second author of history, so every
fold entry in the log is a page the model wrote, and the fold point stays the
only weight in the tail rules.

A request the model does not page can grow past the fold point until the
endpoint refuses it and the round is trimmed, which loses more than a page
would have. Round counts and single-result truncation are unchanged: they are a
termination budget and a defence against one message larger than the window,
not context thresholds.

Cost: a long row without a model-written page now fails later and more
expensively than the harness summary would have, in exchange for one threshold
and no second writer of history.
