# 67. Why a row that reads drunk opens the row after it

Date: 2026-12-03

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

A row that reads drunk is asked for words, and the tools are off the table
for that round: the round it answers in is the round it stops in. What it
leaves behind is work it knows how to start, and the words it writes end
with the moves it would make next. ADR 62 says those moves are offered and
not sent, because the human is choosing what the row should be.

Two rules meet badly there. The moves are the row's own remaining work, so
offering them as keys is the run handing the decision back to the human and
stopping at the exact place the row was already stuck: the human presses a
key, the row is sent again, and the run it produces is the run that read
drunk in the first place. On the log this was read from, that is how one
row cost 2.8M input tokens over 135 rounds and thirty-seven minutes to
change no file: every stop handed the human a key, and every key bought
another stretch of the same loop.

## Options considered

- Keep offering the moves on keys. Honest about who decides, and the work
  waits for a press that changes nothing the row did not already know.
- Let the drunk row keep trying with its tools. That is the state that
  produced the drunk reading; another round of it is the same round.
- Give the run a supervisor that restarts the loop when it stalls. A second
  loop watching the first, with its own words about what the first should
  do, and no one to read them.
- Have the row open the work it named as the row after itself, queued, and
  let the run go on with it. A row is the unit of work, a line of rows is
  the unit of a line of work, and the row that stops is the one that knows
  what comes next.

## Decision

A row that settles drunk is asked for words only, and its answer is read as
the answer it is: the block naming the moves is taken out of it, and the
first move it named becomes the row after it, in the same place on the
screen, queued, so the run goes on at once. That row is an ordinary row: it
is priced, it reads the line's handovers, and it can read drunk in its turn
and open the row after itself.

The row that stopped offers no moves, because the block was never part of
its answer and the work it named is now a row the human can read, steer, or
cancel like any other. The three keys remain what they were for every other
answer (ADR 62): a row that answers with work it cannot do does not need the
human's press to say so.

## Consequences

A line of work no longer stalls on a keypress when the row is the thing that
cannot go on. The human keeps the veto, at the level they already had it:
the row is visible, it can be taken, stopped, or steered before or while it
runs, and a chain of rows reads as what happened rather than as an offer.

Shutting the door costs the cache. The tools are part of what the provider
keys its prefix cache on, so the round that sends none is billed whole, on
a row that may have ridden that cache for a dozen rounds. On the log this
was read from, the eighth request of a nine-round row had 92% of its prompt
served from cache and the ninth had 3% -- 27.7k tokens billed at full price,
more than half of that row's full-price total. The price is paid once per
row, because the round that reads drunk is the round the row ends in, and
the cache notice reports the fall like any other. Declaring the tools and
refusing the calls they invite would keep the cache, but it buys back under
a cent with a second way for a row to end, and a door shut after the fact
rather than before it; a request that leaves the tools out cannot ride a
prefix the cache built with them in. The rewrite is accepted here.

Cost: rows multiply without a human saying yes, so a row that reads drunk
and names a move it cannot finish opens a row that may read drunk too, and
the chain continues until something changes the tree or a human stops it.
The first move is a guess made by the row that was just told it was not
thinking clearly, and the human has to read the row to know that is what
happened.