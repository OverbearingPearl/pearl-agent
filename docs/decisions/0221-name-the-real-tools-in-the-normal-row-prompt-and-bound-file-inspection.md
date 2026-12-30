# 221. Name the real tools in the normal row prompt and bound file inspection

Date: 2026-12-30

## Status

Accepted. Amends [213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md)
and [216](0216-keep-request-prefixes-cache-stable-and-bound-carried-context.md).

## Context

ADR 213 copied FreeHand's `prompt.md` into the normal task row, including its
sentence `Tool: bash.`, while Pearl kept its own product tool registry beside
`bash`. A 12-30 log analysis showed the mismatch was not cosmetic:

- 1372 of 1510 tool calls (90.9%) were `bash`; `read`, `search`, `edit` and
  `write` were rare.
- The Windows-audit row `4dfe6480` made 156/156 calls through `bash`, used
  `cat`, `sed -n` and `grep -rn` to inspect files, accumulated 1,025,446
  characters of tool output (about 74% of its 381k final context), and ran 79
  rounds.
- The prompt told the model only about `bash`, so the presence of tool schemas
  was not enough to make it use bounded file tools.

FreeHand itself does not keep `Tool: bash.` fixed when it adds another tool:
`load_prompt` rewrites it to `Tools: bash, request_user_input.` when that tool
is enabled. Pearl's product tool registry is larger and varies between
read-only and writable lines and whether a live surface is attached.

## Options considered

- **Leave the prompt verbatim and rely on the tool schemas.** Rejected: the log
  shows the model followed the prompt's single-tool statement and used raw
  shell output for almost everything.
- **Remove Pearl's extra tools from normal rows.** Rejected: commit, look, ask,
  request_image, surface and skill are product operations without which the
  row cannot do its job.
- **Hardcode the full tool list in the prompt.** Rejected: a read-only launch
  has no `edit`, `write` or `commit`, and a launch without a surface has no
  `surface` tool; a hardcoded line would reintroduce a prompt/schema mismatch.
- **Build the line from the row's frozen request specs.** Chosen. The prompt
  and the tool block are produced from the same list at row start, so they
  cannot disagree and stay byte-stable for the row's turns.

## Decision

`prompts::normal_prompt` keeps FreeHand's opening and closing paragraphs and
replaces the fixed `Tool: bash.` line with:

- `Tools: <the actual tool names in request order>.`
- conditional guidance derived from the same names: use `read` and `search`
  rather than `cat`, `grep`, `sed` or `find` through bash for bounded file
  inspection; use `bash` for commands; use `edit`/`write` and `commit` when
  they are offered; use the other named tools for their purposes.

`ground::words_for_tools` passes the row's `ToolSpec` names into the prompt,
and `run_normal_row` freezes the specs before building the system message. The
older `ground::words_for` and `ground::words` entry points keep working for
callers without a registry by supplying the standard writable or read-only
tool lists. Golden files lock the rendered bytes.

## Consequences

The normal system prompt and the offered tools now agree on every launch. The
prompt grows by roughly 100 tokens, but it should reduce the much larger
`cat`/`sed`/`grep` results that accumulate over many rounds. Because the tool
list is frozen at row start, the cache prefix stays stable within a row; rows
with different policies or surface attachments have different tool lines.

Cost: about 100 prompt tokens per request for the tool list and guidance;
expected savings from fewer and smaller raw shell outputs. The trade depends
on the model following the guidance, so the next log pass should compare bash
share and tool-output characters before and after.
