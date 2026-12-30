# 216. Keep request prefixes cache-stable and bound carried context

Date: 2026-12-30

## Status

Accepted. Amends
[213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md),
[214](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md)
and [215](0215-keep-every-system-prompt-in-one-module-locked-by-golden-tests-and-an-adr.md).

## Context

The controlled runner has two cost surfaces it can still improve without
changing the fixed context policy: the prefix a provider can serve from its
cache, and the context carried between rows, lines and dispatch members.

Prefix caching is strict: a provider matches bytes from the start of the
request. Several choices in the previous shape broke that prefix:

- the normal system prompt put the row-specific transcript path in its second
  paragraph, so every row and line diverged before the rest of the prompt;
- the commit tool description included a repository-specific sentence when
  `ci/commit-message-prompt.md` existed, so tool schemas differed by checkout;
- the normal summary request replaced the system prompt with a summary system
  prompt, dropped tools and serialized history as new text, so the most
  expensive request in a row could not reuse the conversation prefix;
- the oneshot summary request kept the messages prefix but dropped its one
  tool, which also breaks the cached prefix on providers that include tools in
  it.

The carried context was also unbounded in two places. A settled row kept its
full answer forever when a later row replayed the line, and a dispatch
continuation carried every member's full answer. Images and very large tool
outputs were resent on every turn, and a line's transcript path changed on
every row.

## Options considered

- **Leave prompt order and summary requests as copied.** Rejected: it keeps
  FreeHand's byte shape but gives up prefix caching on the largest requests and
  on every row after the first.
- **Keep one summary system prompt and accept a cache miss at compaction.**
  Rejected: compaction happens at the window threshold, where the request is
  largest; a cold summary and a cold first request after it are the two most
  expensive calls in a long row.
- **Move dynamic values to the end of the request.** Chosen: keep tools and the
  static base prompt first, then repository instructions and skills, then the
  per-line runtime block, then history and the task. The same static bytes can
  be cached across rows and lines.
- **Use a row-specific transcript path only for the current row.** Rejected:
  rows on one line run serially, so a per-line path is safe and keeps the
  system prompt byte-identical across rows on that line. Shell output files and
  compaction archives remain row-specific.
- **Rewrite old tool results or drop old messages every turn.** Rejected:
  changing any earlier message invalidates the cached suffix. Context bounds
  belong at entry (image aging, output caps) or at a compaction/roll-over
  boundary, not in the middle of an active prefix.
- **Keep every settled row's request and answer in a line's context.**
  Rejected: long-lived lines and wide dispatch batches grow without bound. The
  newest rows keep their answers (bounded); older rows carry their one-line
  handover.

## Decision

- Normal summary requests keep the normal system prompt and tool list and add
  the summary instruction as the last user message after the exact summarized
  prefix. Oneshot summary requests keep the one bash tool. Both therefore share
  the main conversation prefix up to the summary instruction.
- The normal prompt is split into a static base and a runtime tail. The static
  base is shared by every line and provider; repository instructions, skills,
  then the runtime transcript/image block follow it. `ground::words_for`
  assembles them in that order.
- Each line has one transcript path, `.../.pearl-sessions/line-<line-id>/transcript.json`,
  because rows on a line are serial. It is overwritten with the seeded
  conversation at row start. Shell output sessions and compaction archives stay
  row-specific.
- The normal row freezes its system prompt and tool specs at row start instead
  of rebuilding them every turn.
- The commit tool description is static across repositories; the conditional
  style-file sentence is folded into one wording that names the file.
- Images are kept for one model request only. After the model answers with
  tool calls, older image parts are cleared; the label and name remain in the
  text, and `look` can attach the pixels again from disk.
- When a line or continuation replays settled rows, the newest rows keep their
  answer (clipped to a bounded size) and older rows carry only their request
  and handover line. Task entries are grouped by task id before collapsing, so
  interleaved lines and dispatch members collapse too.

## Consequences

A normal row's tool schemas and static prompt stay identical across rows on the
same line and across lines with the same repository instructions; a summary
call reuses the conversation prefix instead of paying for the whole window
again. Cross-line context remains isolated, as before; only the static prefix
can be shared.

Carried context grows linearly only with the newest bounded rows, not with
every row ever run, and a dispatch continuation sees bounded member answers
rather than their entire final replies. Images no longer occupy context on
every turn.

Cost: a summary request now includes the real conversation and tool schemas
rather than a compact serialized digest, so on a provider without a warm prefix
cache it can be larger than the old summary call. Image aging loses the pixels
on later turns unless the model calls `look` again. The per-line transcript file
is overwritten by each row on that line, so it is a working file rather than a
per-row archive; compaction archives and the append-only log keep the history.
