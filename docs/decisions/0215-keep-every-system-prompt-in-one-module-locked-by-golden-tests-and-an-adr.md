# 215. Keep every system prompt in one module, locked by golden tests and an ADR

Date: 2026-12-30

## Status

Accepted. Amends
[213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md)
and
[214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md).
Amended by
[240](0240-quote-the-person-s-own-words-so-a-row-answers-in-their-language.md):
`language_note` and `oneshot_language_clause` join the locked prompt set.

## Context

The prompts ported verbatim from FreeHand and mini-swe-agent are a stable
prefix and a provenance record. They were spread over
`ground.rs` (`NORMAL_PROMPT`), `oneshot.rs` (system and instance templates,
format-error text), `compaction.rs` (summary prompts and wrappers) and
`tools.rs` (tool descriptions and commit blurb). Nothing failed when one of
those bytes drifted, and answering "did this change a system prompt?" took a
manual search across modules.

## Options considered

- **Ask the user before every prompt change.** Rejected as the only guard: it
  relies on memory, leaves no trace in the repository, and turns into a
  formality when changes are routine.
- **Require an ADR only.** Rejected as the only guard: with prompt text
  scattered across modules, a change can slip through without anyone noticing
  it was a prompt change, so the ADR rule is never invoked.
- **Centralize every model-facing prompt in one module, pin it with golden
  files, and require an ADR for any byte change.** Chosen: the module gives
  the question a mechanical answer, the golden test fails on accidental drift,
  and the ADR records why an intentional change moved away from its source.
  Confirmation with the user stays the process habit for behaviour-changing
  changes, but is no longer the only line of defence.

## Decision

- `crates/pearl-runner/src/prompts.rs` holds every system prompt, prompt
  template, summary prompt/wrapper and tool description the model sees:
  the normal-row prompt, the oneshot system/instance/format-error templates,
  the normal and oneshot compression prompts and wrappers, the structured
  tool descriptions and the commit blurb. Logic modules keep rendering and
  environment lookups (`uname`, paths) and call into `prompts`, rather than
  carrying prompt text themselves.
- `crates/pearl-runner/tests/golden/` stores one golden file per prompt text
  or rendered template; the unit test `prompt_bytes_are_locked` in
  `prompts.rs` asserts every prompt against its golden file byte for byte.
- `AGENTS.md` has a `System prompts` section stating the three rules: prompt
  text lives only in `prompts.rs`, a byte change updates the golden files and
  is recorded by a new ADR or an amendment of 213/214, and behaviour-changing
  prompt edits are confirmed with the user before acceptance.

## Consequences

Any accidental prompt drift fails `cargo nextest run -p pearl-runner` without
a search across modules, and an intentional change leaves an ADR explaining
the motivation alongside the golden diff. Adding a new model-facing prompt
means adding it to `prompts.rs` and its golden file in the same commit.

Cost: prompt text is split from the rendering function it sits beside, so a
reader follows one extra hop; the golden files duplicate each prompt verbatim
and must be updated together with `prompts.rs` on every intentional change.
