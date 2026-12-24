# 160. Shorten historical call ids and keep reasoning to the next call

Date: 2026-12-24

## Status

Accepted.

Relates to [155](0155-speak-deepseek-reasoning-without-replaying-its-cost.md)
and [157](0157-keep-commit-messages-and-instructions-off-hidden-model-calls-and-off-the-repeated-prompt.md).

## Context

The `a6ed8e76` task sent 5.06M input tokens and 121k output tokens, of which
99k were reasoning. A comparable freehand trace on the same model family
(`deepseek-v4.1-flash`, effort high) sent 6.16M input tokens with 98.3%
cached and only 50k output tokens (31k reasoning) across 81 requests. The
gap was not the number of rounds alone: Pearl paid roughly 2.4x more for
output and 3.2x more for reasoning per round.

Two wire-weight causes were visible in the same log. First, DeepSeek tool
call ids average 32 characters (`call_00_rlRl35Eq3f1UD38cey9k0591`). Each
id rides in an assistant tool-call object and again in its tool result, and
both are re-sent as cached prefix on every later round. Across 9,184 tool
records the ids are a real share of the cached bytes. The log and the seq
index need the provider's ids, but the wire does not.

Second, the runtime statement said "be efficient and accurate" without
saying anything about reasoning length, while the freehand prompt was
about 1.15 KiB and offered only a shell tool. Pearl's reasoning averaged
2,619 characters per round against 1,503 in the freehand trace. Reasoning
is billed as output at roughly 200x the cached-input rate
($0.60/M vs $0.003/M in the house price table), so cutting reasoning length
is the single largest per-token saving available without changing the
human's effort setting. The provider sends an empty `reasoning_content`
placeholder; the thought itself is not replayed upstream
([155](0155-speak-deepseek-reasoning-without-replaying-its-cost.md)).

## Options considered

**Replay stored reasoning to improve the next turn.** Rejected here.
Replaying real chain-of-thought would add its full length to every later
prompt and can improve cache hits only when the prefix already matches;
the provider already accepts an empty placeholder at no prompt cost. The
freehand trace shows replay is not required for a high cache share.

**Change the human's effort setting automatically.** Rejected. Effort is
a human knob and the status row states it; silently lowering it would
change the quality of the answer.

**Strip ids from tool results.** Rejected. OpenAI-compatible chat
completions require each tool result to name the call it answers.

**Leave the statement unchanged and only edit the prompt elsewhere.**
Rejected. The runtime statement is the one stable instruction every round
sees; one short sentence there is cheaper than a longer reminder in the
changing tail.

## Decision

1. Before sending a request, `shorten_call_ids` maps every call id longer
   than 8 characters to `c1`, `c2`, ... in message order. The mapping is
   deterministic from the same history, skips any name already used by an
   original id, and is applied to both the assistant tool call and its
   tool result so the pair stays valid. Re-sending the same history yields
   the same short ids and keeps the cached prefix stable. The log, the
   `seqs` index and `read {"seq": N}` keep the original ids.
2. The runtime statement gains one sentence: keep reasoning brief, do not
   restate code or plans already held, and reason only as far as the next
   batched call needs. It is part of the stable system prefix, so it costs
   once and is cached with the rest.
3. No model-written compressor and no replay of stored thoughts are added.
   The cost of the down direction is reduced by asking for less prose and
   by not repeating the same work, not by hiding bytes the human cannot
   audit.

## Consequences

- Long provider call ids shrink to a few bytes on every re-sent round;
  the log remains readable with the provider's own ids.
- The prefix is byte-identical across rounds because the mapping depends
  only on message order.
- Reasoning is guided toward the next action, while effort stays exactly
  where the human set it.
- A provider that assigns short ids sees no change.

The same prefix-cache theory applies: cached tokens are cheap but not
free, and output tokens are the expensive direction. Bounding the
historical payload and asking for concise thought is the deterministic
counterpart to cache-friendly folding.

Cost: a small in-memory id map per request and one sentence in the system
prefix.
