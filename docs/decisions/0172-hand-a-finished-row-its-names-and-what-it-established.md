# 172. Hand a finished row its names and what it established

Date: 2026-12-25

## Status

Accepted. Amends [124](0124-why-a-row-states-a-price-without-a-gate.md) and
[56](0056-why-a-settled-row-leaves-a-line.md).

## Context

A finished row folds to its request, one line and its last word. The line came
from `facts::handover` and stated only the title, the changed-path count, the
promised plan, the rounds and tokens spent, and why a stopped row stopped. It
did not name the paths, the commits, or anything the row established.

The post-v0.16.0 log shows what that costs. One row spent 63 rounds and 1.55m
upstream tokens after a four-lever conclusion in the row before it, produced no
edits, and wrote in its reasoning that it did not know what "change it" meant;
the handover it read said `nothing in the tree changed, promised ~17 rounds ...
spent 63r/1.6m up`. The next row had to re-investigate the tree to recover a
conclusion the finished row already held. The answer was still in the log, but
the compact line the next request is built from carried none of it.

## Options considered

- **Ask a model to summarise the finished row.** It adds a second call, fresh
  bytes and non-determinism to a path that must be cheap and repeatable;
  rejected.
- **Copy the whole final answer into the handover.** The answer already sits
  next to the fold in the conversation. Repeating it grows every later request
  and makes the "one line" a second answer; rejected.
- **Leave the count-only handover.** A follow-up that depends on the previous
  conclusion has to read the tree and the log again; rejected.
- **Rebuild a bounded handover from the settled node, deterministically.**
  Chosen. The node already holds everything needed and nothing has to be
  written by a model.

## Decision

`facts::handover` keeps the existing `handed on: {title} --` prefix and adds,
from `Node` fields only:

- the changed paths, naming the first three and counting the rest, plus the
  commit count when measured;
- the promised plan and spend, as before;
- for a `Done` row whose result is present, the last non-empty line the answer
  established, then the `left:` gap and first `next` move when the answer
  offered a block;
- the stop reason for a `Failed` or `Cancelled` row, and no claimed result.

Every part is clipped on character boundaries, the title is reduced to its
first line, and the whole value stays one line. An older node without
`changed_paths` or a transient `result` simply carries less; a retry still
clears the old handover. No second model call is made and the bytes are
deterministic for the same node.

## Consequences

The next row and the report can read what the row changed, what it committed,
what it established and what move it left, without opening the folded rounds.
A short follow-up no longer has to discover the previous conclusion from the
tree. The node keeps one handover string, so the queue state and the per-row
cache marker are unchanged, and the existing wire fold is the only place the
line is sent.

Cost: each settled row's handover grows from a count-only line to a bounded
line with up to three path names, the last established line and one offered
move. Those bytes ride the folded line and are capped by clipping; the final
answer itself is still not duplicated in full.
