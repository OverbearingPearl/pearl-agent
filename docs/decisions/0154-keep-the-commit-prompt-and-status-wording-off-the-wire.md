# 154. Keep the commit prompt and status wording off the wire

Date: 2026-12-24

## Status

Accepted.

## Context

A request's static prefix is paid for again on every round, even when the
provider caches it: cache reads still consume budget, and any prefix byte that
is not cached is paid at full price. On this repository the commit tool's
description embedded the whole of `ci/commit-message-prompt.md` (4,061 bytes)
into the tool schema. That prose only matters when the model actually writes a
commit; on the trace of task `ca2aab18` the model called `commit` zero times
while the prompt rode along on 170 requests.

Two smaller leaks sat beside it. `ground` said a row works in its own worktree
but never named the path, so the model spent a round on `pwd` and then
prefixed most shell calls with a `cd` to a path it had to reconstruct. And
the spend notice carried an instruction aimed at the human ("if the row holds
more than one acceptance, split it into rows"), which is not the model's task
and is not even true as advice for a row that is simply long.

## Options considered

1. Keep the commit prose in the schema, rely on prompt caching.
2. Move the prose into the system statement instead. The system statement is
   just as static and just as large.
3. Name the prompt file in the schema and read it only when the commit tool
   actually runs; add the worktree path to the ephemeral status tail; trim the
   ground and tool descriptions.

## Decision

Option 3. `commit_about` now says "The style lives in
ci/commit-message-prompt.md" when that file exists and embeds no prose. The
status line gains `| cwd <worktree>` so the path rides the cacheable tail
instead of being reconstructed by the model. Ground, skill, surface and image
tool descriptions were cut to their operative sentences. The spend notice
reports the two billed numbers and stops.

The commit tool still reads the repository prompt at the moment a commit is
written, so commit style is unaffected.

## Consequences

Every request's tool schema is about 4 KB smaller on repositories with a
house commit prompt, and the model no longer needs a discovery round to learn
its worktree. The status line is rebuilt each round, so the extra path is
small and sits at the very end of the prefix, where it cannot invalidate an
earlier cache hit.

Cost: the model must call `commit` (which it did not call in the observed
trace) before reading the house prompt, and the prompt is then a tool result
instead of a schema constant. If a future trace shows models asking to read
the style file manually, the right fix is to return the prose in the commit
tool's refusal, not to put it back on every wire.
