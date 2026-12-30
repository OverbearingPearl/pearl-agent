# 123. Why the working budget, safe folds and retries are runtime guarantees

Date: 2026-12-20

## Status

Accepted. Amends [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). Amended by [124](0124-why-a-row-states-a-price-without-a-gate.md), [147](0147-why-the-fold-point-is-fixed-at-three-eighths-of-the-window.md) and [233](0233-wait-a-minute-out-before-a-lost-network-fails-a-row.md).

## Context

ADR 121 shortened the prompt and removed the old fold, budget, plan retry and
nudge machinery so the request prefix would stay byte-stable and the model
would manage its own context. The prefix does stay stable (96.9% cache hit on
the failing run), but the run itself showed the missing half: 65 rounds,
3.67M prompt tokens and 103k output tokens with no answer, a context grown to
106k, and a final transport error that killed the row. `--root` stayed relative
in the ground while the tools canonicalised it, `read`/`search` refused paths
outside that root, and `OUTPUT_LIMIT` never fired because every individual
result was small even though the sum was not.

The measurement also showed what was expensive: the model wait rose from 1.2s
at <10k context to 27.9s at 60k+, and almost all 103k output tokens were
unrecorded reasoning. Folding old bytes does invalidate a cached prefix for one
round (observed cache dropping to 29-41% on a fold round and returning to
92-95% on the next), so folding must be rare and break-even aware rather than
continuous.

## Options considered

- **Restore the long prompt and every old nudge.** Brings back the prefix churn
  and turns the model into a workflow executor again; rejected.
- **Leave everything to the model.** Already measured: no fold ever fires under
  a 1M window, reasoning grows, transport failures kill the row, and a relative
  root costs rounds before work starts; rejected.
- **Keep the short prompt and make bounds, recovery and visibility runtime
  guarantees.** Chosen. The model keeps its own strategy; the loop guarantees
  a working context budget, a safe fallback summary, a hard round limit, a
  short retry window, truthful tool scopes and an honest bill.

## Decision

The workspace root is canonicalised once at launch and shown as an absolute
path. `read/search` paths that escape it name the root in the error; a task
whose project lies outside the root is named instead of worked around.

`budget` is a working-context target independent of the model's advertised
`window`: context work starts at `min(window * trigger, budget)` (default
32k). Older tool outputs are folded to deterministic stubs in the wire view
when the request exceeds that point; the log keeps every original result.
The fold seam moves only in whole groups of eight outputs (holding eight
results whole), so one new result does not rewrite the cached middle of the
conversation every round. If
even that leaves the view well over budget, the harness appends its own Fold
page of the oldest entries. `carry` remains accepted, never required. The
overflow fallback never removes an arbitrary message: it drops whole oldest
exchanges while preserving the system statement, the first request and tool
call/result pairs.

Transport errors, timeouts (300s per request), 408/409/425/429 and 5xx answers
are retried with bounded backoff before a row is failed. `bash` takes an
optional `timeout_s` (default 120s, hard ceiling 600s). Tool-round reasoning
is logged under `Role::Reasoning` without replay, and the bill keeps its
estimated token count. Status lines and notices stay at the tail or in the
queue report: the model sees turn/limit, context/budget, spent/cached/output
and convergence warnings; the human sees folded ranges, cache effects and
per-round estimated-vs-actual bills.

## Consequences

The prompt stays short and static; cache-friendly tails stay at the tail. A
fold costs one full-price round by design, but lowers the working context for
every later round and is amortised over the remaining work. The hard round
limit is a safety net that should not fire on healthy tasks. A blocked model
still reaches a visible answer or blocker instead of a silent 65-round loop.

Cost: a long row now pays a small deterministic fold computation each round
and one cache miss per new fold; the budget and limits are tunable knobs.
