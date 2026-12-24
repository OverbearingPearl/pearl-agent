# 79. Why a folded line can be asked for again

Date: 2026-12-05

## Status

Accepted, amends [36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md)
and [75](0075-why-a-page-leaves-the-last-few-rounds-readable.md). Implemented:
`stub()` carries `[seq n]`, `fold_results` takes the entry-number closure,
`Store::entry` resolves a number without consulting scope, and `read` accepts
`{"seq": n}`.

## Context

[36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md) reduces an
older tool output to
`[folded: 4820 bytes, 61 lines] [op 12] crates/pearl-log/src/fold.rs:147`. The
bytes are not gone -- the log keeps every output whole and the fold only shortens
the copy that goes out ([7](0007-why-folding-is-a-projection.md)) -- but nothing
in the request says where the whole one is, and nothing in the tool set can reach
it.

The consequence is sharper than it looks. `read` and `search` work through
`Scope`, and `Scope` filters git-ignored files because a run's output is not the
human's work ([59](0059-default-scope-honors-gitignore.md)). `pearl-log.jsonl`
is git-ignored, so the model's two retrieval tools are blind to its own history,
by design and not by accident. `bash` can reach the file, but a `bash` result is
itself folded a few rounds later, so the only door to the record is a door that
closes behind the reader.

So the row has one handle on a folded output, `[op 12]`, and that handle is for
undo. The model can name an operation it wants to take back; it cannot name an
output it wants to read again. A row that has folded the failing assertion it is
still reasoning about can recover the number only by re-running the command,
which for a test suite is forty seconds, and for a command with a side effect is
not possible at all.

There is a stronger index already in the log and it is equally unusable. A page
carries `covers: 1..watermark`, an exact range of entry numbers, and nothing
consumes it. [75](0075-why-a-page-leaves-the-last-few-rounds-readable.md) reads
that as a byte problem and keeps the tail readable; it is also an addressing
problem, and the address is already written down.

## Options considered

**Open the log to `search`, so a row can grep its own history.** The most
general fix and the one the previous row's reader proposed. Rejected for now: a
grep over a night's log returns an unbounded amount, needs ranking to be useful,
and makes the record behave like a second source tree that the model can mistake
for the workspace. Ranking is the expensive half of every retrieval design; this
decision buys the cheap half.

**A tool of its own, `history`, with its own vocabulary.** Rejected as a second
door onto the same file with its own argument names, its own refusals and its own
place in the spec list. `read` already means "give me these bytes from a named
thing", and the thing can be a number.

**Carry the count back into the stub, `[seq 412]`.** Ten bytes on a line that is
already there, derived from the entry that was folded, so the same output always
folds to the same bytes. This is the decision, together with the `read` argument
that makes the number mean something.

**Retrieve every folded output automatically when the fold happens.** Rejected:
it is a fold that puts bytes back, which is a fold that does not fold.

## Decision

**A folded line carries its entry number.** `stub()` appends `[seq 412]` after
the undo handle:

```
[folded: 4820 bytes, 61 lines] [op 12] [seq 412] crates/pearl-log/src/fold.rs:147
```

The number is the `seq` of the entry the output came from, in this directory's
log. It is stable: entries are appended and never renumbered
([39](0039-why-the-record-is-a-log-and-not-a-session.md)), so a line written
tonight still names the right entry tomorrow.

**`read` takes `seq`.** `read {"seq": 412}` returns that entry's text as a tool
result, on the same terms as a file: numbered lines, `offset` and `limit` honoured
so a fifty-thousand-line output is paged rather than dumped, and the same cut
notice at the end. `seq` and `path` are alternatives; asking for both is refused
with a sentence saying to say one or the other.

**The number is looked up, not searched.** `read {"seq": N}` reads one entry by
number from this directory's `pearl-log.jsonl`. It does not consult `Scope`, and
it does not change [59](0059-default-scope-honors-gitignore.md): nothing walks a
tree, nothing matches a glob, and the file it opens is named by the code and not
by the argument. The model cannot name a path into the log; it can only name a
number a fold line gave it.

**Any entry in the log may be read, not only tool outputs.** A human's message, a
row's own words, a page. The record is one thing and a number addresses it. The
allowance costs nothing and has a use the fold line cannot express: when a second
page covers a first, the first page's text is still there under its own number,
so folding a fold no longer loses the earlier summary's words.

**A number that is not there is answered, not retried.** `not-found: no entry
412 in this directory's log`, the same shape as a missing file. A row that
guesses a number is told it guessed.

**The answer is a tool result.** Retrieval rides back in the one channel the
content came from -- the lowest trust tier -- and not as a system or user message
synthesised by the loop. A row that retrieves a page reads it as data, with the
same standing as a file it opened, which is what it is.

The spec text for `read` gains one sentence, and `fold_results` gains one
argument: the number, taken from the entry, alongside the closure that already
says which messages are outputs.

## Consequences

**A folded output costs a round to recover, and that is the trade.** The row has
to notice it needs the bytes and ask for them. Against that: it no longer spends
a round re-running a forty-second suite to recover a number it printed, and for a
command with a side effect -- a migration, a delete -- re-running was never an
option. Before this, a fold on such an output was a loss. Now it is a delay.

**The loop is stable.** A retrieved output goes back on the wire whole, and the
next time it is old it is folded again -- carrying its number again, because the
number comes from the entry and not from the stub. Nothing becomes unretrievable
by being folded twice. This matters: a retrieval whose result could not itself be
retrieved would make the fold point depend on how often a row expanded something.

**The stub grows by about ten bytes a line.** Twelve folded lines, a hundred and
twenty bytes, once per `step` rounds and not once per round, so the seam
([36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md)) still moves
at the same moments. The bytes are the same on two consecutive requests.

**What this does not fix.** The page is still prose with no retrievable index of
its own: a row reading a page knows a range, not what to ask for. That is
[75](0075-why-a-page-leaves-the-last-few-rounds-readable.md)'s problem and
retrieval does not solve it -- a range says where to start asking, and asking
costs a round per entry. Nor does this make the log searchable: a row that does
not know what it is looking for still cannot find it, and the fix for that is
ranking, which this decision deliberately does not buy.

**A number is a small thing to hide behind.** A row that cannot remember which
output held the assertion can re-read the fold line -- the heads are still there
in order -- but that is one round of looking before one round of reading. If that
proves to be the common case, the answer is a ranged form (`read {"from": 402,
"to": 412}`), not a search.

The change in the code is two places and one signature: `stub` takes the entry
number, `fold_results` takes the closure that supplies it, and `read` grows a
branch that opens the log by number. A story proves the four rules -- a folded
line names an entry that `read` returns whole, a retrieved output folds again
with its number intact, a number that is not there is a not-found, and asking for
`seq` and `path` together is refused.

Cost: every fold line now carries a number the row did not ask for -- one
integer per entry on the wire -- and `read` has a second shape, `{"seq": n}`, for
a row to learn and the queue to keep working when the path alone would have been
enough.
