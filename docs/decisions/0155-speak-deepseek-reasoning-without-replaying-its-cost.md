# 155. Speak DeepSeek reasoning without replaying its cost

Date: 2026-12-24

## Status

Accepted.

## Context

DeepSeek's thinking mode rejects an assistant tool-call turn that does not
carry `reasoning_content`, with HTTP 400. The compatibility dialect Pearl sent
before had no way to say that: it wrote an OpenAI-shaped body, so a thinking
model either refused the round or fell back to a mode Pearl had not asked for.

The obvious repair is to replay the chain of thought from the previous round.
That is a bad trade. The provider bills every replayed character in the next
prompt, and a round's reasoning is far longer than its answer. A live probe
against `deepseek-flash` measured 104 prompt tokens with an empty field and 354
with a 2,000-character thought, and the gap rides on every subsequent round.

## Options considered

1. **Replay stored chain of thought.** Correct on the wire and expensive on
   every later round. Rejected: the reasoning is wanted by the human, not by
   the next request.
2. **Turn thinking off.** Cheap, but removes the capability the human chose
   and still pays for the model's best answer.
3. **Fill `reasoning_content` with the empty string on the wire.** DeepSeek
   accepts it, bills nothing for it, and the model still thinks. Chosen.
4. **Keep the house dialect out of the settings layer.** The settings table
   used to map any unknown or silent house to `OpenAi`; DeepSeek needs its
   own dialect so the model-specific fields are sent at all.

## Decision

`pearl-provider` owns a `DeepSeek` dialect. It writes
`thinking: {type: enabled|disabled}`, plus `reasoning_effort` on the models
that accept a strength word, and its OpenAI-compatible wire fills an absent
`reasoning_content` with `""` on assistant tool-call turns. The shared
settings layer keeps `DeepSeek` rather than downgrading it to `OpenAi`.

Pearl does not replay stored reasoning. `Completion.reasoning` is still kept
in the log for the human and for the cost report, and `normalize_tool_pairs`
preserves a `reasoning_content` a caller explicitly supplied. The runner
itself leaves it unset, so the provider's empty fill keeps the request valid
at zero extra prompt tokens.

## Consequences

- DeepSeek thinking mode works with tool calls without a 400 or a hidden
  compatibility fallback.
- Prompt tokens do not grow with the length of earlier thoughts.
- The toolchain must update `pearl-provider` and `pearl-protocols` together;
  the root manifest pins one revision, and both packages carry the same
  version.
- A provider that does not replay reasoning is unaffected: the fill is only
  emitted for the DeepSeek dialect or a model id known to require it.

Cost: zero prompt tokens for the empty replay field; avoids adding reasoning
characters to every later prompt. The trade is that the model does not see its
own earlier thoughts, only its earlier answers and tool results.
