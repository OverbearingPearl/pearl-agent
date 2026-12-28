# 211. Halve the repeated context budgets

Date: 2026-12-29

## Status

Accepted

## Context

Every round re-sends a fixed prefix: the instruction bodies, the kept tool
results and the runtime statement. The 2026-12-29 log (23,564 bills, 1,236
rows) showed 574,312,465 prompt tokens up (93.1% cached), 17,348,291 down with
12,628,609 of it thinking, a `ttft` mean of 3,554 ms and 19.1 rounds per row.
The per-turn constants were sized for a machine that no longer exists: an
8,000-character tool output, four kept whole results (32k characters of live
tail), 8 KiB per AGENTS.md body inside a 16 KiB total, and a default ttl of
four. Freehand's comparable tasks run in under seven rounds with a 7–55 KB
first request.

## Options considered

- **Leave the constants and only fold earlier.** Folding is reactive; the
  budget is paid on every round before the fold triggers.
- **Cut one constant.** Saving a third of one term leaves the others repeating
  the cost every round.
- **Halve each constant at once (chosen).** One class of budget, one change;
  each is a ceiling an operator can still raise with `t` and the settings.

## Decision

- `pearl-context`: `OUTPUT_LIMIT` 8,000 → 4,000 and `KEEP_RESULTS` 4 → 2, so
  the live tail of oversized results is 8k characters instead of 32k.
- `pearl-instructions`: `MAX_BYTES` 8 KiB → 4 KiB per body and `MAX_TOTAL`
  16 KiB → 8 KiB, so three 4 KiB files keep two bodies and drop the third.
- `pearl-settings`: `DEFAULT_TTL` 4 → 2 kept tool-result slots.

A `ttl` the operator sets still walks the same ladder; `MAX_TTL` is unchanged.

## Consequences

The prefix shrinks on every round; the affected stories were re-pinned to the
new constants (`settings-tests`, `contract-tests`, `queue-interaction-tests`,
`pearl-instructions`'s third-body story). Measured on the tree after the
change: `cargo nextest run -p pearl-context -p pearl-instructions
-p pearl-settings -p pearl-ui` 368 passed, 0 failed; `make lint` 0 warnings.
The token-cost halve itself is **not yet measured** against a recorded log
after the constants moved (`docs/perf.md` section 14 records the pre-change
sample; no model row has run on the new budgets).

Cost: an oversized tool result now clips at 4k instead of 8k characters and
only two results stay whole, so a row reading three large files early in a
turn pays a fold it did not pay before.
