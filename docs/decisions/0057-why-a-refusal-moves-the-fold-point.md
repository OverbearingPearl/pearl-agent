# 57. Why a refusal moves the fold point

Date: 2026-12-04

## Status

Accepted. Amended by [147](0147-why-the-fold-point-is-fixed-at-three-eighths-of-the-window.md).

## Context

The fold point is `window × trigger`, and both numbers are the human's. The
window is a claim about a model, and nothing in the loop can check it: the
endpoint will not say how much it takes, and the only way to find out is to ask
and be refused.

A refusal for length is the most expensive way to learn anything. The whole
prompt has been paid for, no completion comes back, and the row that met it pays
for the same prompt a second time after folding. That is tolerable once. It is
not tolerable as a standing cost, and it was one: on this repository's own log
the window was set to 1M for a model that refused around 92k, so the fold point
was 375k -- a number the loop could never reach, because the endpoint refused
long before it. Every fold in that session came from a refusal, which means
every session was discovering the same window again.

The reason the fold point cannot simply be trusted to the human is that the
human is guessing too, and a guess that is too large is invisible until it costs
something.

## Options considered

- **Validate the window at startup.** One cheap request with a long prompt finds
  the edge, and it is a request the human did not ask for, on every process
  start, for every model.
- **Cap the window at a fixed maximum.** Takes the human's number away and makes
  every model the smallest one; a real long-context window becomes unusable.
- **Fold as if the window were much smaller than stated.** Cheap and wrong the
  other way: a conversation that fits in comfort is folded, and its rounds are
  read as a summary for no reason.
- **Keep the refusal.** It costs nothing extra -- it has already been paid
  for -- and it is exactly the information wanted.

## Decision

A refusal naming a length problem is recorded as a ceiling, and the fold point
becomes the smaller of the human's number and half the ceiling. Half, because
the estimate that let the request out was the same estimate that missed: folding
at the refused size would ask again at the same size.

The ceiling is kept for the run and not written to the config. It is knowledge
about an endpoint, not a preference, and a config file is for preferences; the
row that learned it says so, and the human can set the window correctly if they
want it to outlive the process.

`min_fold_tokens` and `tail_tokens` are drawn from whatever the fold point is,
so a smaller ceiling tightens the fold instead of leaving it unable to reclaim
anything.

## Consequences

A window set too large costs one refusal per run instead of one per row, and
after it the conversation is folded at a size the endpoint has shown it will
take.

Once the ceiling is learned, the fold runs more often: a fold costs a request to
the fold model, and the rounds between folds are shorter. On a long row that is
the trade worth making -- the window fold's request is a page of prose at the
cheap model, against the whole prompt at the working one, every round.

The failure mode that remains: if the refused conversation had too few entries
to leave `keep_recent` behind it, no fold can be made and the row fails with the
endpoint's own words. That is the same as before; what is new is that the human
is told the window was the reason.

Cost: folding more often means more requests to the fold model, and a fold is
not free even when it is cheap. A run whose window is set correctly never pays
any of this; a run that learns a ceiling pays one refusal and then folds for the
rest of its life, and a human who would rather have a longer conversation than a
cheaper one cannot have that back until the process ends.
