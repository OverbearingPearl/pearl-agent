# 121. Why the prompt is short and the workspace is single

Date: 2026-12-16

## Status

Accepted. Amended by [132](0132-why-every-topic-owns-a-git-worktree.md). Supersedes [15](0015-why-a-fan-out-copies-the-workspace.md),
[36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md),
[37](0037-why-the-fold-point-is-three-eighths-of-the-window.md),
[49](0049-why-a-landing-is-computed-against-the-copy-the-child-was-given.md),
[61](0061-why-a-paused-child-keeps-its-copy-and-its-before-image.md),
[62](0062-why-a-move-is-offered-and-not-sent.md),
[67](0067-why-a-row-that-reads-drunk-opens-the-row-after-it.md),
[82](0082-why-the-work-in-hand-is-bounded-by-weight.md),
[83](0083-why-a-call-written-in-words-is-not-an-answer.md),
[85](0085-why-a-full-window-folds-before-it-drops-a-round.md),
[91](0091-why-the-next-row-gets-a-price-anchor.md),
[92](0092-why-an-unpriced-answer-is-asked-again.md),
[93](0093-why-the-next-row-also-hears-the-clock.md),
[95](0095-why-a-topic-can-work-in-its-own-tree.md), and
[120](0120-why-a-worktree-landing-remembers-what-crossed.md).

## Context

PEARL had accumulated harness process around the model: a long ground prompt
with planning, pricing, reading, move and reminder rules; per-round facts that
coached a row about how it read; a post-hoc fold that rewrote older tool
outputs every few rounds; a fan-out tool that copied the workspace and landed
each child's changes; and a per-topic worktree that mirrored files and ran a
second landing/resolve pipeline. Each feature was defensible when added, and
together they made the request prefix unstable, duplicated context and cache
work, and gave a frontier model more instructions than task.

## Options considered

- **Keep the features and tune constants.** The prompt, fold, fan-out and
  worktree still rewrite context and multiply independent requests; tuning
  cannot remove the structural cache misses or the code surface.
- **Make fewer features opt-in and keep compatibility.** Leaves dead paths and
  a larger public API, and the user asked for no compatibility residue.
- **Remove fan-out and worktree, shorten the prompt to a runtime statement,
  bound a tool result once, and let the model manage its own context.** Chosen.

## Decision

The harness has one workspace root. Fan-out and the `subagent` tool are gone
with their child logs, copies and landing rows. Per-topic worktrees are gone
with their bindings, mirror, base, landing and resolve rows. The write lane
still serializes writes to the shared trunk, and topics still run as parallel
lines whose rows stay serial.

`ground::words` is a single short runtime statement: the loop, the root, the
sandbox policy, the network reach, the picture tools and the answer ending. It
does not ask for a plan, a move block, a price, a reading strategy or a
workflow, and no correction follows a reply without one. The tool descriptions
are a sentence each. A per-request status line sits at the tail and carries the
turn and context size; near the fold point it asks for a `carry` page.

A large tool result is truncated once, head and tail, by
`pearl_context::truncate_output` when it first reaches the wire. The log keeps
the full result; replay applies the same function, so later requests never
rewrite that result. The post-hoc fold and its seam, tail budget and rounded
stubs are removed. The default fold trigger is 0.875, so the page is asked for
late; a refusal for length leaves whole old rounds out under the learned
ceiling and tells the row how many.

## Consequences

The prompt is a few hundred tokens and byte-stable for the life of a log. Every
ordinary request shares the whole stored prefix with the previous one and
appends only new messages and the tail status line. The codebase loses child
copies, worktrees, landing rows, plan retries, price anchors, sober reminders,
queue digests, re-read nudges and mark-up corrections.

Cost: a long row relies on the model writing a page at the fold point and on
the endpoint's window; a model that ignores the status line can reach the
edge, where old rounds are dropped from the request (the log keeps them).
Rows that genuinely need parallel file writers must wait on the write lane
instead of using a worktree.
