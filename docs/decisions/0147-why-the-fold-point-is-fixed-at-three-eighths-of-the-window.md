# 147. Why the fold point is fixed at three eighths of the window

Date: 2026-12-22

## Status

Accepted. Amends [57](0057-why-a-refusal-moves-the-fold-point.md) and [123](0123-why-the-working-budget-safe-folds-and-retries-are-runtime-guarantees.md).

## Context

ADR 123 split context sizing into two human knobs: `trigger`, a fraction of the
model window, and `budget`, an independent working-context target. The fold
point became `min(window * trigger, budget)` and a learned refusal ceiling sat
beside both. Three numbers could disagree about the same threshold, and the
runner and surface had to keep each other honest about which one was in force.
The old default of a 32k budget also made a `window` change mostly inert until
the budget stopped binding.

ADR 37 first chose three eighths of the window as the fold point for cache and
cost reasons. That ratio is a product invariant rather than a preference: the
model window is what the human knows about their endpoint, and the share of it
that history should occupy before folding is the loop's policy.

## Options considered

- **Keep `trigger` and `budget` as separate knobs.** Two numbers answer one
  question and drift apart in display, persistence and runtime checks; the
  confusion and bugs are the reason for this record; rejected.
- **Keep `trigger` fixed but retain `budget`.** A fixed fraction plus an
  independent target is still two numbers for one threshold, and the smaller
  one silently wins; rejected.
- **Expose only the window and derive the fold point from a fixed three
  eighths.** One human knob, one arithmetic source of truth, and a refusal
  ceiling kept where it belongs as a runtime safety bound; chosen.

## Decision

The context window is the only context-size setting. `Settings::window()` is
changed with `w`/`W` or the `window` command, and `Settings::fold_at()` is
exactly `window * 3 / 8` using integer arithmetic. There is no user-facing
`trigger` or `budget`, and the ratio cannot be edited in config or at the `:`
prompt.

The status and telemetry readings show the fill against the window and the
fixed `⅜` share; the runner, page seam and fold tail budget all take their
point from the same `fold_at()`. A refusal for length still records a hidden
per-run ceiling, and the runtime fold point becomes the smaller of the fixed
share and half that ceiling (ADR 57). That is a safety bound learned from the
endpoint, not a second knob.

`trigger` and `budget` are removed from saved settings and rejected by `apply`
with an explanation that the fold point is fixed at 3/8 of the window. Older
configs that still contain those lines load without error by skipping them.

## Consequences

One window setting and one formula determine every context threshold. Changing
`w`/`W` moves the fold point immediately, `128k` folds at `48k`, and no stale
budget can make the display and the loop disagree.

A human who preferred a different fold fraction or a separate working budget
loses that control. A model whose real window is smaller than advertised still
gets the learned-ceiling safety path, and old config files remain readable.

Cost: less tunability for a rare preference, in exchange for one coherent
threshold and no duplicated state on the hot path.
