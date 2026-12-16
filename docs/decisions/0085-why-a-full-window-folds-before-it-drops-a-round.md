# 85. Why a full window folds before it drops a round

Date: 2026-12-09

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

A refusal that names the context window is the endpoint saying, in its own
words, that the request was too long. The runner believed it once per row: it
recorded the ceiling it had just been shown, halved the point it aimed at, and
built the request again. What it built it out of was a fresh projection of the
log with the front removed round by round until the request weighed less than
the new point, and one user message saying how many rounds were missing.

A night driven against a real endpoint shows what that costs. The request that
was refused carried twelve messages and three tool outputs; the retry carried
six and one. The two rounds that went are not recoverable by the model: the
tool result is gone from the wire, and so is the assistant message that asked
for it, so the only way back is to run the command again -- another call, the
same output, and a row that has paid twice for the same reading. The fold, by
contrast, was already running every round, and it had never been tried at the
learned point before the front was cut.

## Options considered

**Drop rounds until it fits.** What the code did. Simple, and it certainly
makes the request smaller. It throws away the oldest work, which is the work
the row was started for, and it re-buys any output that is still needed.

**Fold at the learned point, then drop only what is left.** One extra pass of
the fold the runner already runs, at a point it has just been told is the
truth. Older outputs become a line each: the command, how many bytes, the
first line, and a sequence number `read` can return.

**Refuse to retry, and fail the row.** Honest about the endpoint's limit and
useless to the human, who now has to start the row again at a size the runner
already knows.

**Ask the model which rounds it needs.** Another request to decide which part
of the request to keep, at a size the window would not take.

## Decision

The retry folds first. The fold that runs before every request is a method
rather than a block, and the retry calls it on the projection at the learned
point before anything is removed. What survives that fold is weighed against
the point again, and only then is the front dropped, one message at a time,
with the count kept on the row and printed in the ledger as `N rounds left out`.
A refusal that does not name the context window is still a fault and still ends
the row.

## Consequences

The retry is cheap to build and uses code the round already trusts. A row that
overflowed on a night of large outputs keeps every round and every command, and
the model can re-read any of them by sequence number. What it loses instead is
verbatim text: the newest outputs are whole, the older ones are lines, and the
line is a worse answer than the text for a question nobody asked yet.

The ledger has to say which of the two happened, or a row that folded and a row
that dropped read the same: `folded twice` and `5 rounds left out` are now two
readings of one refusal, and the human is expected to know which one cost them
what.

Cost: one extra pass of the fold per refusal, a request that still fails when
the newest output alone is over the point, and a ledger line whose two halves a
reader has to learn to tell apart.
