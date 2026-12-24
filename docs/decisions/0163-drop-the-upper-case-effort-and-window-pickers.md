# 163. Drop the upper-case effort and window pickers

Date: 2026-12-25

## Status

Accepted

## Context

The status row prints `(m|M)`, `(e|E)` and `(w|W)`: each setting could be
stepped with the lower-case key or chosen from a list with the upper-case one.
For models the list carries work the step does not -- `a` adds a candidate, `e`
edits it, `d` drops it -- so `M` has a reason to exist. The effort and window
lists only moved a cursor over the same ladder the lower-case key already
walks, and picked with the same Enter or digit. `:effort <word>` and
`:window <n>` already set the exact value by name, and `:window` takes any
size rather than the ladder's five.

The one thing `E` showed that `e` did not was the reason a rung was skipped:
`(this endpoint refused it)` and `(this endpoint has no setting for this
strength)`. That reason already reaches the person through the notice `e`
prints when it has nowhere to step, and through the refusal text `:effort`
answers with.

## Options considered

- **Keep both pickers.** A letter spent on an entitlement the stepping key
already covers, and two more branches in the key handler, the picker and the
status flash test.
- **Keep `E` for the refusal reasons, drop `W`.** Half a convention is worse
than none: the row would print `(e|E)` and `(w)` side by side, and the reason
is already said in the notice.
- **Drop both upper-case keys.** The setting is reachable by step (`e`/`w`),
by name (`:effort`/`:window`) and from the key screen; no capability is lost.

## Decision

`E` and `W` are unbound. Effort is stepped by `e` and set by `:effort <word>`;
the window is stepped by `w` and set by `:window <n>`. `Pick::Effort` and
`Pick::Window` go with them, the status row prints `(e)` and `(w)`, and the
key screen lists them as single keys.

## Consequences

- Pressing `E` or `W` does nothing; no list opens and the setting stays put.
- `e` and `:effort`, `w` and `:window` still reach the same rung.
- One fewer list, one fewer letter in the status row, and one branch fewer in
  the key handler, the picker and the flash match.

Cost: the refusal reason for a skipped rung is read in the notice instead of
beside the rung in a list.
