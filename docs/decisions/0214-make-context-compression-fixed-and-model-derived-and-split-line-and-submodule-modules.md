# 214. Make context compression fixed and model-derived, and split line and submodule modules

Date: 2026-12-29

## Status

Accepted. Amends
[213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md).
Amended by [224](0224-alert-the-cache-share-on-the-minute-s-average-not-its-worst-sample.md):
the cache share alerts on its average, not a kept minimum; by
[225](0225-alert-the-decode-rate-on-a-time-weighted-minute-rate-not-its-worst-sample.md):
the decode rate is a time-weighted minute rate and alerts on that rate; and by
[237](0237-tell-a-fanned-out-child-which-line-it-owns.md): a fanned-out child
reads a note naming its line before its own words, outside the static head so
the shared prefix stays byte-identical.

## Context

After removing the flow modes, the runner still needed a context policy that
worked for both FreeHand normal rows and mini-swe-agent oneshot rows without
turning the context window into another knob. The product requirement is
fixed: discover the model's window when possible, keep 20,000 tokens of safety
headroom, start compressing at 90%, alert when the line is crossed, and show
the fixed window in the status bar. The human must not be able to set or tune
it.

The old implementation also mixed three concerns: the `Line` value lived in the
middle of `node.rs`, submodule/superproject discovery and routing lived inside
`worktree.rs`, and the one-minute status readings all used a single "worst"
aggregate even where a steady average or a capacity maximum was the meaningful
signal.

## Options considered

- **Keep a user-set window and fold point.** Rejected: the window is a fact
  about the model, and asking a human to type it is asking them to guess wrong.
- **Copy FreeHand's 1.3 MB `model-metadata.json` wholesale.** Rejected: Pearl
  would ship a large Python-derived data file and duplicate metadata it cannot
  keep fresh. Chosen instead: a compact exact table copied from FreeHand's
  provider table, model-family fallback, house fallback, a conservative 128k
  default, and runtime learning from real provider context-overflow refusals.
- **Leave each harness with its own compression.** Rejected: the fixed
  90% / 20k policy is a product guarantee, not a harness preference. Both loops
  use the same budget and threshold; each uses its own harness's summary
  wording and replacement shape.
- **Keep a single worst-case sticky aggregate for the status row.** Rejected:
  mixing capacity, health and rate readings under one aggregate hides the
  meaning of each number.
- **Move `Line` into a new crate.** Rejected as unnecessary dependency surface;
  `pearl-core::line` is a separate module and `pearl-git::submodule` sits
  beside `pearl-git::worktree`, which is the useful split.

## Decision

### Context window and compression

- `pearl-context::window` owns the policy. `context_window(house, model)`
  resolves an exact model id first, then a model family, then the house default,
  then 128,000. `window_from_overflow` reads a real ceiling out of a provider
  refusal and can lower the row's budget; the compiled table matches FreeHand's
  provider context-window table where those models are known.
- `ContextBudget::for_window` sets
  `compress_at = min(90% of window, window - 20,000)`, with a non-zero floor for
  tiny windows. Reaching it raises a row notice and a queue alert; crossing it
  is the alert condition. No user setting exposes the window, the threshold,
  the safety reserve or an old TTL/trigger/budget knob; legacy config lines are
  ignored on load and `:` refuses them.
- Both loops summarize at the threshold. Normal rows currently use FreeHand's
  summary system/format/split prompts and keep the newest tail with whole tool
  exchanges intact; the pre-compaction transcript is archived under the row's
  session directory. Oneshot rows currently use mini-swe-agent's compact prompt and
  replace all but the system message and original task with the summary
  message. A failed or non-shrinking summary is discarded with a notice and the
  original history stays. A context-overflow refusal tries one forced summary
  and then fails with a clear context-full message rather than looping on an
  oversized request.
- The status bar always writes the fixed window and current fill
  (`ctx fill/window`), taking the alert style at the compression line.

### One-minute sticky readings

- `pearl-gauge` keeps a sliding minute (`Sticky` + `Aggregate`) and each metric
  chooses its aggregate by what the human is deciding:
  - context fill: **maximum** — the risk is crossing the compression line;
  - cache share: **average** shown, **minimum** kept for the `< 90%` alert;
  - TTFT: **average** shown, **maximum** kept for the `>= 3s` alert;
  - decode rate: **time-weighted minute rate** shown and alerted on for the
    `<= 200/s` band (ADR 225).
- A minute with no sample keeps the last reading instead of falling to zero;
  an unknown cache share stays absent rather than printing zero.

### Module boundaries

- `Line` is extracted into `pearl-core::line`, leaving `node.rs` for node data
  and state. The public `pearl_core::Line` re-export is unchanged.
- Submodule and superproject topology is extracted into
  `pearl-git::submodule` beside `pearl-git::worktree`: repository discovery,
  submodule naming, path candidates and gitlink paths live there, and the
  runner and launch scan call that module. `worktree` keeps checkout, branch,
  commit, merge, sync and local exclude handling.
- The runner's two loops live in `pearl-runner::flows`; summary formatting and
  preparation live in `pearl-runner::compaction`; the oneshot prompt, parser and
  observation helpers (currently following mini-swe-agent) live in
  `pearl-runner::oneshot`. The old fold/read-stub/repeat-memory modules are
  deleted.
- The log's projection entry for a settled row's handover is renamed
  `Role::Handover` (serialized as `handover`, with a serde alias for old
  `fold` records). It is a replay projection, not context compression.

## Consequences

A model's window and the 90% / 20k line are facts the human reads rather than
knobs they maintain; an unknown model starts conservatively at 128k and learns
from its first length refusal. Context compression is visible and archived,
and the append-only log keeps the full record. The status row's numbers now
mean what they say: a risk maximum, steady averages, and worst-sample alerts.

`Line`, submodule topology, git worktree work and the two runner loops each
have one home. The public crate boundaries remain stable, while deleting the
old fold/read-stub machinery removes code and UI concepts that no longer had a
job.

Cost: the exact window table is a compiled subset of FreeHand's metadata rather
than a complete registry; unknown ids fall back conservatively and may compact
earlier than necessary until an overflow teaches the real ceiling. Compression
spends one model call at the threshold and rewrites the request prefix once,
which is the deliberate price of keeping the session inside the model's window.
