# 157. Keep commit messages and instructions off hidden model calls and off the repeated prompt

Date: 2026-12-24

## Status

Accepted.

## Context

The billing log shows two kinds of prompt that the model did not need to be
given again on every round.

First, the commit tool hid a second model call. When the model omitted a
message, Pearl called the provider itself with a commit-prompt document and a
synthesised instruction, then wrote and committed the answer. That call had
its own input and output, repeated the diff in a fresh context, and could not
reuse the task's cached prefix. It also made the commit tool's contract
ambiguous: a model that never wrote a message still spent a round on the tool
and a second call outside the loop.

Second, the system ground grows with every `AGENTS.md` the tree carries. The
instruction reader capped each file at 32k and read up to eight files, with no
deduplication and no whole-block cap. A monorepo whose packages carried copies
of the same file paid for the same paragraphs once per copy on every request.
The prompt is the most-cached part of the request, but a bigger uncached or
re-cached prefix is still a larger prompt token bill, and repetition competes
with the task for attention (Lost in the Middle, Liu et al. 2023).

## Options considered

1. **Keep the hidden commit-message call and trim its prompt.** Rejected. It
   still creates an extra provider request per commit, on a different context,
   whose output cannot be attributed to a round the human sees. A tool with a
   required `message` costs one field in the same assistant turn.
2. **Let the commit tool write a one-line message from the changed paths.**
   Rejected. It guesses intent from filenames and produces worse history than
   the model that made the change.
3. **Drop the ground's plan and next blocks.** Rejected. The surface parses
   both blocks for the row view and the keyboard actions; they are the
   contract between the loop and the human, not decoration.
4. **Deduplicate instruction bodies and cap the whole block.** Chosen. Repeat
   copies say nothing new; the whole block is bounded so a tree cannot inflate
   every request without limit.
5. **Batch independent tool calls and say so once.** Chosen. Several small
   calls in one assistant turn are one provider round rather than several
   (the wire replays the whole context per round). The shortened ground names
   the behaviour without adding a separate rule list.

## Decision

1. Remove the commit-message model call and its prompt. `commit` requires a
   `message` parameter; a call without one is refused with one sentence and the
   model retries in the loop. A supplied message is cleaned and written
   directly.
2. Shorten the system ground: keep the workspace, policy, worktree, commit,
   image, plan and next-block contracts, add the batching hint, and remove
   prose the tools themselves state. The `cwd` line remains in the harness
   status, not the system prompt.
3. `pearl-instructions` deduplicates identical bodies (first occurrence wins:
   user-level, then root, then nearer files) and caps one file at 8 KiB and
   the whole block at 16 KiB. A tree with more files than the budget says the
   first ones that fit; nothing is silently copied.

## Consequences

- Commits no longer make a hidden provider request with an independent
  context, and the model's commit message is written in the same round as the
  commit call.
- A repeated `AGENTS.md` body is sent once even when several packages carry it.
- The instruction block has a hard upper bound of 16 KiB of body text.
- The commit tests script a retry without a message, so the refusal path is
  covered rather than assumed.
- The system prompt stays byte-stable for the life of the task: deduplication
  and clipping are deterministic functions of the files read at launch.

Cost: saves one provider call per commit and removes duplicate instruction
bytes from every request; the ground itself is shorter by roughly a third of
its prose. The trade is one more required field in the commit tool schema.
