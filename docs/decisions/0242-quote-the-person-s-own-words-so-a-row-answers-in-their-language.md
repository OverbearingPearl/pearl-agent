# 242. Quote the person's own words so a row answers in their language

Date: 2026-12-31

## Status

Accepted. Amends
[213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md)
and [215](0215-keep-every-system-prompt-in-one-module-locked-by-golden-tests-and-an-adr.md),
Amended by [251](0251-keep-progress-updates-interactive-and-language-rules-on-visible-prose.md): the clause now governs user-visible prose only and path-only anchors add no note. Restores the answer-language clause
[168](0168-say-in-the-ground-which-language-the-answer-speaks.md) put in the
ground before the port removed it: the prompt bytes and the golden lock move
with this record.

## Context

ADR 168 had the runtime statement say the reply speaks the language the human
wrote in. The port to FreeHand's and mini-swe-agent's prompts (ADR 213) rewrote
the ground and the clause was lost; all that survived was one sentence in
`NORMAL_PROGRESS`, `Use the person's language.`, which covers progress updates
and says nothing about the final answer.

Two gaps follow from that sentence's premise that there *is* human language in
the conversation:

- A **oneshot row** speaks mini-swe-agent's English `system_template` and
  `instance_template` and carries no language rule at all, so a Chinese task is
  answered in English.
- A **row PEARL opened for itself** -- the resolve, commit, push-retry and
  dispatch-continuation rows -- carries the whole reason for its existence in
  an English title (`Resolve merge conflicts: ...`, `Commit the 2 path(s) row
  #1 left uncommitted: ...`, `Continue after the 2 dispatched rows settled:
  ...`) and opens a conversation of its own (ADR 228), so the model reads
  nothing but English for the entire row. Those rows are the ones most visible
  in the report: their whole answer and every progress sentence is English.

The language a person writes in cannot be read off the row's own title,
because that title is PEARL's template. It is however recoverable: every
PEARL-opened row was opened *for* some work, through `opened_after`,
`commit_of`, `split_from`, `carried_from` or a dispatch batch, and a merge's
resolve and commit rows land on a line that already holds the work. Walking
those pointers reaches the row the person typed.

## Options considered

- **Translate PEARL's templates into each language.** Rejected: the titles are
  structural keys (`canonical_work` dedupes on them, `next::split` matches them
  against a closed list -- ADR 168), the static prompt head is a cached prefix
  (ADR 216), and a table per language is what ADR 168 already refused.
- **Name the language (`"Write in Chinese"`) from a detector.** Rejected: it
  needs a table of names, and it is wrong for the mixed case -- a French user
  who writes one English identifier, or a Chinese draft with a full English
  paragraph, is not one name.
- **Quote the person's own words and let the model read the language off
  them.** Chosen: no table, no detector, the same bytes for every language,
  and it works for a mixed one because the sample is a sample.

## Decision

`Queue::language_anchor` walks the row's structural links breadth first for the
nearest row the person typed (`Node::typed_by_human`: no pointer that opened it,
`by_human` is deliberately not consulted -- a taken-over row keeps PEARL's
template title), and falls back to the newest human row before it on the same
line, which is where a merge's resolve and commit rows come from. The anchor is
one line, quoted with room from whoever asks: forty characters by the runner.

Two places read it:

- A normal row that does not already contain the anchor in its own title gets
  one `[harness]` note quoting it (`language_note`), logged before the row's
  task the first time the task is written.
- A oneshot row renders `oneshot_language_clause` into the instance prompt,
  right after `Please solve this issue: ...`. A oneshot row is told whenever
  the anchor is known, even when it is the row's own task text: the upstream
  template names no language at all.

`NORMAL_PROGRESS` now says the rule once for all prose -- "your prose, your
progress updates and your final answer alike" -- and points at the harness note
as the authority on which language it is.

Both prompt moves are Pearl's, not upstream's: FreeHand's `prompt.md` and
mini-swe-agent's `instance_template` say nothing about language, and Pearl's
product rule from ADR 168 is that a person is answered in the language they
wrote in. The note rides the dynamic tail, never the static head, so every
row's cached prefix stays byte-identical.

## Consequences

A Chinese, French or mixed task is answered in the language it was asked in,
including a merge resolve, a commit hand-off, a dispatch continuation and a
oneshot row. The golden lock gains `language-note.txt` and
`oneshot-instance-linux-language.txt`, and the four normal-prompt goldens move
with `NORMAL_PROGRESS`. `anchor-tests` pins the walk, and `language-tests`
pins both prompts.

Cost: the anchor is a heuristic about lineage, not a fact about intent -- a
human who wrote one row in Chinese and continues on the same line in English
is quoted in Chinese until a newer row they typed appears. The sample is cut at
forty characters, so a task whose first forty characters are a file path
(`修复 crates/pearl-runner/src/flows.rs 的 ...`) quotes mostly the path; the
model reads the rest of the conversation, but the quote itself says little. A
row whose lineage holds no human row at all still gets no note, and stays
English. The note is one more `[harness]` message per PEARL-opened row, which
costs a few tokens on the first request only.
