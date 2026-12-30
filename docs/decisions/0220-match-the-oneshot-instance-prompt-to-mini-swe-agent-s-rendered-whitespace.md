# 220. Match the oneshot instance prompt to mini-swe-agent's rendered whitespace

Date: 2026-12-30

## Status

Accepted. Amends [213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md).

## Context

"[Port mini-swe-agent verbatim]" required the oneshot instance prompt to be
mini-swe-agent's `mini.yaml` `instance_template` as actually rendered. The Rust
string kept the two continuation lines' leading spaces in the source, but Rust's
backslash line continuation strips whitespace at the start of the next source
line. The rendered prompt therefore lost three spaces before the first
`Do not combine...` and two spaces before the second. The system prompt, tool
schema, instance text and format-error text were otherwise already
byte-identical to mini-swe-agent's output.

## Options considered

- **Leave the whitespace difference.** Rejected: the prompt is pinned as a
  provenance and cache contract, and "verbatim" means the bytes the model sees,
  not the bytes in a Rust source literal.
- **Keep escaping the source and only change the golden file.** Rejected: the
  golden file must record what the renderer outputs, otherwise it stops
  detecting changes.
- **Write the spaces as `\\x20` escapes so source and rendered bytes agree.**
  Rejected: the string becomes harder to compare with mini-swe-agent's template.
- **Write the indented text without a backslash continuation, so the leading
  spaces survive in the format string.** Chosen.

## Decision

The two continuation lines in `prompts::oneshot_instance_prompt` keep their
mini-swe-agent indentation as literal whitespace in the format string, and the
`oneshot-instance-linux.txt` golden file records the resulting rendered prompt
with exactly three leading spaces on the first continuation line and two on the
second.

## Consequences

A oneshot row now sends the exact instance-prompt bytes mini-swe-agent renders
for the same uname fields. A future edit to the prompt must still change the
golden file and amend this record or ADR 213.

Cost: none; the prompt's token count is unchanged.
