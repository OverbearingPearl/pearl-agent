# 182. Refuse a commit that repeats the subject on top

Date: 2026-12-26

## Status

Accepted

## Context

A row commits through `commit`, and the tool commits only the paths changed
since its last call. A row that calls `commit` twice in one turn with the same
message therefore leaves two commits whose subjects read identically, each
carrying part of one change: in this repository a row split the ADR and its
index into one commit and the code it described into the next, both saying
"Cap the ping-pong at eight rounds and report a batch that missed a member".
Nothing in git complains, the two commits pass the commit-msg hook, and the log
gives a reader no way to tell the halves apart -- `git bisect` lands on a
commit where the ADR exists and the code does not. The tool took whatever
message the call passed and had no view of what the commit under it says.

## Options considered

- **Leave it to the prompt.** Say once that a row commits once per change. The
  failure is silent and the row never sees the duplicate until somebody reads
  the log; rejected as the only guard.
- **Fold a repeated-subject commit into the one on top.** Rewrites history the
  human may already have read or branched from, and silently changes what an
  earlier commit contains; rejected.
- **Refuse the call and name the repeated subject.** The row sees the refusal
  before anything lands and either writes a message saying what this call adds,
  or makes the whole change in one commit. Local, reversible, no history
  rewritten. Chosen.

## Decision

`ToolRegistry::commit_own` reads the subject of `HEAD` (`commit_subject`, which
returns `None` on an unborn branch) before committing. When a merge or rebase is
not in progress and the new message's first line trims to the same text, the
call is refused with `the commit on top already says "<subject>"; this one
needs its own message saying what it adds, or the work belongs in one commit`,
and no commit lands. A merge or rebase in progress is exempt: its message is the
one the merge itself asks for, and the runner writes it.

The refusal is documented in `docs/keys.md` and `docs/glossary.md` beside the
existing description of the commit tool, and a story in
`crates/pearl-runner/tests/tools-tests.rs` commits twice with one subject and
asserts the second call is refused, names the subject, and leaves the commit
count at one.

## Consequences

Two commits reading the same in the log no longer come out of one row's turn;
the row is told at the call that would have made the second one, while the
change is still in front of it. A genuine repeat -- amending a message by
committing again under the same subject -- is refused too and has to be worded
differently or made with git.

Cost: the check compares the whole first line, so a row that deliberately
commits two identical subjects on two different changes is blocked and must
reword; there is no flag to bypass it, only a merge or rebase. A subject that
differs by a word still passes, so the guard catches the split turn, not the
similar commit.
