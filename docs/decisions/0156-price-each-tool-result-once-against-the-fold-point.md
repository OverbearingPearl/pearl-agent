# 156. Price each tool result once against the fold point

Date: 2026-12-24

## Status

Accepted.

Amends [36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md) and
[148](0148-why-the-fold-point-is-the-only-context-threshold.md).

## Context

A night of Pearl logs (`pearl-log.jsonl`, 33,017 entries, 5,975 billing
records, all `house: deepseek`, `deepseek-flash`) showed where the money
went. Over 24 hours: 98 tasks, 3,602 bills, 111.45M input tokens of which
95.9% were cached and 4.59M were new, and 3.34M output tokens of which
2.57M (76.9%) were reasoning. A task averaged 32 rounds, p90 was 64, and the
worst was 170.

The round count is the multiplier. Every round re-sends the conversation,
so a result kept on the wire is paid once as new tokens and then again as a
cached prefix on every later round. The old bound of 1,500 characters sat
far below the real distribution of tool output: p50 was 675, p75 1,659,
p90 3,071, p99 6,991. In the sample, 27.8% of tool outputs were cut at
1,500, 81% of file reads were truncated, and 65% were repeated reads. A cut
result made the model ask again, adding a round and re-sending everything
above it.

Raise the context window to 128k or 256k does not lower this cost. The
window only moves the point at which old outputs fold; the same number of
rounds still carries the same working tail, and a larger window can even
defer the fold that would have dropped bytes. The lever is the size of one
result, the number of rounds, and the stability of the prefix.

## Options considered

**Compression by a model.** Summarise old tool outputs with another model
call. Rejected: it pays a model call, rewrites bytes in the middle of the
conversation, and breaks the exact prefix prompt caches charge a tenth for.
Trimming and compression are not the same thing. Trimming is deterministic
and keeps the same bytes on every replay; compression is a new generation
that changes the prefix.

**A second token budget on the tail.** Rejected by
[148](0148-why-the-fold-point-is-the-only-context-threshold.md). A cap on
one result is not a tail budget: it is the size of the unit the fold point
counts, and keeping the unit below the fold point is what stops a request
from arriving already over budget.

**A seconds-based TTL.** Rejected as a new knob. Pearl already has a live
status control: `ttl` (key `t`, `: ttl <n>`, default 4) is the count of
newest tool results kept whole. Its meaning is cache-stable and visible in
the status row; a wall-clock expiry would rewrite the tail between rounds
and defeat the cache.

**Replay stored chain of thought.** Rejected in
[155](0155-speak-deepseek-reasoning-without-replaying-its-cost.md). The
provider fills an empty `reasoning_content` for DeepSeek tool-call turns at
zero prompt cost; replaying the stored thought is billed on every round.

**Shrink the result at the source.** Chosen. The read tool pages itself
below the wire limit, and the wire limit is set to the largest cap that
keeps four kept results under the 48k fold point of a 128k window.

## Decision

1. `OUTPUT_LIMIT` rises from 1,500 to 8,000 characters. Measured outputs
   were 99.4% under 8k, so almost no result is cut; four kept results at 8k
   are 32k, still below the 48k fold point. A result is bounded once, from
   its first appearance, with head and tail kept. The log still stores the
   whole output.
2. `READ_CHARS` falls from 12,000 to 7,500 so the read tool's own numbered
   paging notice lands before the runner's middle truncation. Removing the
   middle of a numbered listing would hide the offset the model needs to
   continue.
3. When the wire is over the fold point and fewer than one `step` of older
   outputs is foldable, all of them fold. Above one step the seam still
   moves in whole groups of 8, preserving the prefix cache
   ([36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md)).
4. A folded line carries `[seq N]`, and `read {"seq": N}` returns the whole
   entry from this directory's log, bypassing scope
   ([79](0079-why-a-folded-line-can-be-asked-for-again.md)). The round view
   maps each tool call id to its log sequence before replay, so the stub is
   deterministic from the same bytes. A retrieved output that ages out
   again folds with its number intact.
5. Old outputs stay deterministic folds and trims. Model-written
   compression is not used for them.

The theory is the same in every serving stack: prefix caching is a
radix/page match over identical token prefixes (vLLM Automatic Prefix
Caching; SGLang RadixAttention, Zheng et al. 2023; PagedAttention, Kwon et
al. 2023), and the provider discount is a cache hit on that prefix (Anthropic
and OpenAI prompt caching; DeepSeek context caching). A stable prefix pays
a tenth on reuse; changing one byte in the middle pays full price for
everything after it. Long contexts also lose middle material (Lost in the
Middle, Liu et al. 2023), so carrying every old output in full is neither
cheap nor necessarily read. The loop is a ReAct-style exchange (Yao et al.
2022) whose round count dominates; bounding the per-round payload and
letting the model page or recall by number is the context-engineering
answer (MemGPT, Packer et al. 2023; StreamingLLM, Xiao et al. 2023).

## Consequences

- Typical tool results are not cut, so the model stops re-reading the same
  file to recover the middle. The working tail stays under the fold point.
- File pages end on a line boundary with a correct `offset N`, and log
  entries page the same way.
- The prefix bytes on consecutive requests stay identical: the read limit
  is applied when the result first enters the wire, and the fold stub is a
  pure function of the output and its sequence number.
- `read` has two shapes. A malformed mix of `seq` and `path` is refused
  with one sentence; a missing number answers `not-found` like a missing
  file.

Cost: one more integer per folded line on the wire and up to 8k characters
per kept tool result, which is cheaper than the extra rounds the old 1.5k
cut caused by hiding content the model had to ask for again.
