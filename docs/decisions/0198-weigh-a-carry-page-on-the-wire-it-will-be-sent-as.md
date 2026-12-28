# 198. Weigh a carry page on the wire it will be sent as

Date: 2026-12-28

## Status

Accepted.

## Context

`take_page` compared the page's own tokens against the raw log tokens of the
entries it covered, then reported `was = self.read_view` against a new
`read_view` computed as the raw token sum of `view_for_request`. The request
that goes out is not that raw view: `fold_request_weighed` replaces older
tool outputs with stubs first, covered user turns are spared and re-inserted
by `read_view_scoped_spared`, and collapsed rows leave handovers. On row #40
the row had already had seven tool outputs stubbed, so the request was 49.1k;
the page guard passed on raw tokens, and the notice reported `49.1k -> 61.6k`
-- a fold that looked like it had grown the request.

Measuring both sides in the same projection is the only way the guard can
promise what its name says.

## Options considered

- **Compare `view_for_request` token totals before and after.** Still counts
  raw entries and counts the spared user turns the page does not remove;
  overstates the after side and can accept a page that does not shrink the
  wire request. Rejected.
- **Block pages whenever stub folding is active.** Loses the legitimate fold
  that replaces many old rounds with one short page, and couples the page
  guard to one particular fold mechanism. Rejected.
- **Project the read after the page, replay it, and apply the same stub fold
  as the next round.** Chosen: the log store answers what the next read would
  return if a page covering the boundary were appended, without writing it;
  the runner replays and weighs that view with the same `fold_request_weighed`
  the round uses, and takes the page only when the wire weight falls.

## Decision

`pearl_log::Store::read_view_scoped_spared_after_fold` adds a hypothetical
fold entry to the indexed and streaming reads (its coverage joins the covered
ranges, the page entry is placed in the view), without writing the log.
`runner.rs` splits `view_for_request` into `scoped_view` and `assemble_view`,
adds `view_after_fold` and `request_weight`, and in `take_page` weighs the
current view and the post-page view through `replay_owned` +
`fold_request_weighed`. A page whose post-fold weight is not smaller is
refused with its own notice; an accepted page reports the wire weights it was
accepted on and sets `read_view` to the projected wire weight. The existing
cheap `paid >= replaced` check stays as the first refusal.

## Consequences

A page can no longer be reported or accepted as a saving while the next
request is heavier than the one before it, whatever the mix of stubbed tool
outputs, spared user turns, handovers or cross-line records. The notice's two
numbers are both measured in the units the wire is billed in.

Cost: one projected log read, one replay and one stub fold per carry page
written -- only when the model actually writes a page, and far below the cost
of the request itself. The regression story drives six large reads, stub folds
and a carry page, and pins that the page never reports a heavier request.
