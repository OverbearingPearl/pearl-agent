# 213. Remove flow modes and port FreeHand and mini-swe-agent verbatim

Date: 2026-12-29

## Status

Accepted. Supersedes the aggressive/cautious split of
[207](0207-why-the-ceiling-continues-a-row-and-an-answer-does-not.md),
[209](0209-why-both-flows-share-one-round-budget.md) and
[211](0211-halve-the-repeated-context-budgets.md). Amended by
[214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md),
[216](0216-keep-request-prefixes-cache-stable-and-bound-carried-context.md),
[220](0220-match-the-oneshot-instance-prompt-to-mini-swe-agent-s-rendered-whitespace.md)
and [221](0221-name-the-real-tools-in-the-normal-row-prompt-and-bound-file-inspection.md),
and by [238](0238-tell-a-fanned-out-child-which-line-it-owns.md): a fanned-out
child carries one extra note before its own words. Amended by
[242](0242-quote-the-person-s-own-words-so-a-row-answers-in-their-language.md):
both prompts gain the language rule ADR 168 asked for, quoted from the
person's own words.

## Context

Pearl's runner grew an aggressive/cautious mode (`Flow`) plus a bespoke
round-budget, fold-page, carry-over and TTL apparatus. Every one of those
mechanisms was invented in Pearl rather than learned from a working harness,
and the result was a runner that was neither as responsive and cheap as a
lightweight coding loop nor as patient and accurate on long tasks as a
purpose-built SWE agent. The prompt and control flow drifted further from the
behaviour a human actually wants.

Two Python harnesses in this repository already encode the two desired
profiles. FreeHand is a minimal one-loop coding agent that replies quickly,
keeps its own editable transcript, and lets the model manage its context.
mini-swe-agent is a single-command, uninterrupted SWE loop that maximises model
capability on long tasks. Both have been proven in practice.

## Options considered

- **Keep the aggressive/cautious modes and tune each.** Still leaves Pearl's
  own prompt and control flow, which is the thing that drifts and surprises the
  model.
- **Port only the prompts and keep Pearl's loop.** The prompts describe tools
  and mechanics (editable transcript, status lines, single bash tool) that the
  loop must actually provide; a mismatched prompt costs turns.
- **Port both harnesses verbatim, one per row kind.** Chosen: normal rows
  (`a`/`i` task rows) copy FreeHand's system prompt and control flow; oneshot
  rows (`o` task rows) copy mini-swe-agent's prompts and control flow. The one
  shared product policy layered on both is context compression, fixed by
  [214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md).

## Decision

The `Flow` concept is deleted from settings, the runner, the UI, the docs and
the tests. `ttl`, fold points and the fold/page/left-out machinery used only by
those flows are deleted too. A normal row has no hidden round nudge and no
automatic ceiling continuation; its only cap is FreeHand's 1,000-turn runaway
safety stop. What remains of a budget is the product ceiling for oneshot rows
(rounds, fresh tokens, spend) and the short commit/resolve hand-off.

Normal rows copy FreeHand verbatim:

- The system prompt is FreeHand's `prompt.md`, with `{transcript_path}` mapped
  to `<store dir>/.pearl-sessions/<row>/transcript.json` and `{image_part}`
  chosen per provider dialect. `AGENTS.md` and the names of skills on offer are
  appended only when the row root carries them, and the walk stops at nested
  git checkouts.
- The loop writes the transcript after every turn, adopts external edits to it
  before each turn and mid-turn, appends FreeHand's status line after each
  turn, retries transport and empty responses with FreeHand's delays, and ends
  the task when a reply has no tool calls.
- Bash runs from the row workdir under `bash -lc`, writes full output to
  `log/outputs/t{turn:03d}_c{k}.txt`, truncates the shown output at 40,000
  characters with FreeHand's `truncate_middle`, and returns the exit/timeout
  tail line.
- Pearl's product tool registry is kept (`read`, `search`, `edit`, `write`,
  `bash`, `commit`, `look`, `ask`, `request_image`, `surface`, `skill`) because
  those are the product's own operations, while the prompt and loop mechanics
  remain FreeHand's.

Oneshot rows copy mini-swe-agent verbatim:

- The system prompt is mini-swe-agent's `system_template`; the instance prompt
  is its `mini.yaml` `instance_template` rendered without a Jinja dependency
  (including `uname` and the Darwin `sed -i ''` note).
- Only the `bash` tool is exposed. Responses without a valid bash tool call
  render mini-swe-agent's format-error message and retry; three consecutive
  format errors end the row as `RepeatedFormatError`.
- The environment runs the platform shell with mini-swe-agent's five
  environment overrides, default 30s timeout, process-group kill, and JSON
  observation template (head/tail elision above 10,000 characters).
- A first non-leading-whitespace line of `COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT`
  with return code 0 completes the row with the remaining output.
- No human interaction, no row dispatch, no offloading; a oneshot settles
  inside itself and opens no row except its merge back to the baseline. The
  Pearl node-typed ceilings (rounds, fresh tokens, spend) still apply.

Line mutual dispatch and concurrency are untouched: routing, split groups,
claims, worktree create/repair, sync, merge rows, resolve rows, commit rows,
coordinator dispatch batches, sweepers and the internal `continue_after` path
for resolve/commit rows remain. Dispatch continuations still review settled
batches, but no row opens a continuation merely because it reached a round
ceiling.

## Consequences

A normal row behaves like FreeHand: one loop, model-managed editable context, a
shell that costs one tool call, and no hidden round nudges or automatic
continuation. An oneshot row behaves like mini-swe-agent: one bash tool, an
uninterrupted loop until the model submits, and a format-error retry that
terminates after three consecutive invalid responses.

Context compression is the one shared policy added to both loops, specified in
[214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md).
The UI loses the `A` flow toggle, the `t` TTL key, the fold-point readout and
the aggressive/cautious labels.

Cost: normal rows give up Pearl's hidden safety nets (soft/hard round nudges
and fold pages) and depend on the model honouring the transcript and finishing
rule; a model that loops without a no-tool reply runs until the provider or the
human stops it, up to the 1,000-turn runaway safety stop. Oneshot rows expose
one tool only, so Pearl's structured read/search/edit/commit tools are
unavailable there.
