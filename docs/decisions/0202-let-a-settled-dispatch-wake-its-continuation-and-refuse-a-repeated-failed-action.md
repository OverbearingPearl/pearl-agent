# 202. Let a settled dispatch wake its continuation and refuse a repeated failed action

Date: 2026-12-28

## Status

Accepted. Amends
[189](0189-let-the-coordinator-own-a-dispatch-member-s-next-move.md),
[192](0192-let-the-line-that-dispatched-own-its-continuation.md),
[194](0194-bound-a-ping-pong-chain-by-its-uplink-budget-and-name-the-continuation-s-boundary.md),
[200](0200-make-an-aggressive-chain-budget-aware-and-keep-it-moving.md),
and [201](0201-only-a-workline-is-never-a-dispatch-target.md). Amended by
[204](0204-let-a-next-block-say-whether-its-move-is-needed.md): a continuation
also refuses a move whose block says `need: no`.

## Context

Two failures met at the same boundary: a dispatch batch settling without a
continuation the human could see, and a continuation that did land then
chasing a dead end no matter how many rows it opened.

- When the last member of a dispatch batch settles, the queue has nothing
  running and nothing queued until the origin line's continuation is created.
  The surface reads that as idle and parks in the terminal reader. The runner's
  idle loop later creates the `Continue after ...` row, but the screen does
  not redraw until a key event arrives: the superproject line appeared stuck
  until the human moved the cursor.
- A row can fail a command deterministically -- in the recorded run,
  `/usr/bin/python3 scripts/pty-cursor-probe.py` asked `pty.openpty()` and got
  `OSError: out of pty devices` -- leave no tracked work, and still end with a
  `next` block whose `check` move names the same command under different
  prose. The continuation opened a fresh row from that paraphrase, ran the
  same command, failed the same way, offered the same move again, and repeated.
  `work_in_chain` compares canonical row titles, so a reworded move walked
  straight past it. A round cap would stop the loop only after burning rows
  and would also stop healthy chains; ADRs 200 and 201 already rejected
  numeric chain fuses.

Both failures are about automatic continuation: it must wake itself when the
batch settles, and once awake it must judge the move by the concrete action it
asks for rather than by the sentence wrapped around it.

## Options considered

- **Wake the surface only on explicit queue writes or a dedicated channel.**
  Rejected: the surface already drives its own wake cadence from a small set
  of "is there anything pending" predicates, and the dispatch coordinator's
  ready condition already exists. Exposing it read-only is smaller and keeps
  the screen's liveness tied to the same structure that creates the row.
- **Cap consecutive continuations or repeated moves at a number.** Rejected:
  it is the numeric fuse ADRs 200 and 201 removed. It stops useful work at an
  arbitrary count and still spends rows before it bites.
- **Compare move text semantically or ask a model whether it repeats.** Rejected:
  non-deterministic, unbounded and not inspectable from the queue's persisted
  state. The identity wanted here is a concrete action, which is already
  present in the tool call.
- **Persist failed concrete actions on the row and match structurally.** Chosen:
  a row that leaves no tracked work records what failed; a later continuation
  refuses a move whose concrete action is the same one, with synonyms of the
  surrounding prose ignored. A row that made progress records nothing, so a
  retry after the state changed stays legal.

## Decision

**A settled dispatch batch keeps the surface awake.** `Tree::dispatch_pending`
is the read-only twin of `coordinate_dispatches`: it reports whether any
dispatch group has all members settled and no continuation opened yet.
`Queue::dispatch_pending` exposes it, and `surface_moving` / `surface_tick` in
`pearl-ui` treat it as moving work. The loop keeps ticking at `BUSY_TICK`
until the origin's continuation row lands, so it draws without a keypress.

**A no-progress row persists its failed concrete actions.** `Node` gains
`failed_actions: Vec<String>` (`#[serde(default, skip_serializing_if =
"Vec::is_empty")]`), filled from the runner's `act(tool, args)` naming:
`bash <command>`, `edit <path>`, `read <path>`, and so on. The runner appends
a fingerprint whenever a tool output is an error. After `keep_facts`,
`Queue::failed_actions_to` keeps the list only when the row left no tracked
work: no commits (`commits` absent or zero) and every changed path is empty or
scratch -- a hidden path whose first component starts with a dot, such as
`.probe-root/`. A row that changed a tracked file or committed keeps nothing,
because the state a later move would test is no longer the one that failed.

**A continuation refuses a move that repeats a recorded failed action.**
`Queue::repeats_failed_action(row, kind, title)` walks `Tree::chain_rows(row)`
and compares each recorded fingerprint against the next move. Failures older
than the latest chain row with commits or non-scratch uncommitted paths are
stale and ignored: real progress invalidates an earlier dead end. Matching is
lexical and kind-aware:

- `check` matches only a failed `bash`; `read` matches failed `read`/`search`;
  `fix` matches failed `edit`/`write`; `commit` matches failed `commit`; an
  untyped move may match any. A `fix` naming the script a failed `bash` ran is
  new work, not a repeat.
- For a failed shell command, the move must name the same program (a path
  program may be named by its leaf) and then one concrete part of the command.
  If the command used a path, only that path or its leaf counts, so the same
  interpreter with a different script does not match. Otherwise a significant
  argument must match; a command with no argument matches on the program alone.
- For other tools, the move must name the action or a path from it (full path
  or leaf). Two files sharing a directory prefix do not match. A prose
  fallback compares shared word runs only when neither side names a path.
- A failed `commit` has no telling argument in its fingerprint; it matches
  only a move explicitly typed `commit`.

The runner checks `work_in_chain` first and then `repeats_failed_action`. A
refused move is left as an offer and the row records a notice: `next move
repeats an action this chain already failed with no progress; it is left as an
offer`. No row is opened.

## Consequences

A dispatch batch's continuation row lands without a cursor movement, and a
model that paraphrases a dead-end command no longer turns it into an endless
row chain. Healthy chains keep moving, and a retry after a row made real
progress is allowed because the earlier failure was not recorded or has gone
stale.

Cost: each no-progress node may carry a small `failed_actions` vector in the
persisted queue; deciding a continuation walks the chain and compares its
failed actions lexically, proportional to rows the run actually created. No
numeric cap or extra round is introduced.

Limit: the guard is lexical, not semantic. A move written entirely in prose
that names neither the program, a path, nor a shared command word will not
match, and is allowed -- deliberately, because refusing unseen work is worse
than an occasional missed stop. The scratch rule is structural (dot-prefixed
paths) rather than git-aware, so a row whose only change is a tracked hidden
file can still be treated as leaving no tracked work; the recorded failure is
then judged against a later move by its concrete command or path alone.
