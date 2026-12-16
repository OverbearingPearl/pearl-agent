# 62. Why the answer ends by naming three moves, and why taking one is not sending it

Date: 2026-12-01

## Status

Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md).

## Context

Every answer in this program ends the same way for the human: read it, then
decide what to ask for next. The deciding was entirely the human's, and it was
the expensive half — the model has just read the file, the failing test or the
diff, and knows what the next useful act is far better than the person who has
been watching a screen fill up. What the human got was a paragraph and a blank
line. What they wanted was the paragraph and three sentences they could take
without typing.

The obvious shape — the model offers, the human presses a key, the request is
sent — is wrong in one place. Sending is the decision the human came for. A key
that sends is a key that acts on the model's opinion without the person reading
it first, and the one thing this surface has never done is put words in the
model's mouth on the human's behalf. So the move has to arrive somewhere the
human still owns it.

The moves also have to be *findable*, not just sendable. Pressing `1`, `2`, `3`
is what a hand does — but in a surface where the plain digit already means the
layout (`1|2|3 queue/report/both`), a bare digit cannot also mean a move. The
modifier the surface already uses for "about the answer rather than about the
screen" is `Alt`: the plain key acts on the queue, `Alt` on the report.

## Options considered

- **The key sends the move as the next request.** One keystroke from thought to
  work, and one keystroke the human does not get to make: the request goes out
  on the model's opinion before the person has read it, and a misnamed move
  costs a round of the model's time and the human's money instead of a
  keystroke.
- **The move goes to the terminal clipboard for the human to paste.** The
  sentence leaves the program for a place this surface cannot read back, and
  the paste is a second keystroke into a line the surface no longer knows is
  open -- `⏎` would send whatever else was in the clipboard with it.
- **The move is appended into the draft the human sends from.** The sentence
  arrives somewhere the human can read it in place, edit it with the keys they
  are already holding, send it or drop it -- and the surface still knows the
  line is open, so nothing about sending changes.

## Decision

A model's answer may end with a fenced block of up to three numbered moves:

```
```next
1. apply the fix to the loop
2. run the failing test
3. show the diff
```
```

`crates/pearl-core/src/next.rs` splits that block off the answer — the answer a
human reads is the words without it, the moves are the block's lines with their
markers taken off, and the first three are the offer. The split lives in
`pearl-core` and not in the surface because the block is a property of the text
the model wrote, not of any glass: the report draws what was parsed, the key
takes what was parsed, and the copy that leaves the program is the answer
without it. An answer with no block, a block with prose after it, a block that
was itself shown inside another fence: all of these are answers, and none of
them costs the human anything. A block the model forgot to close still names its
moves, because an unclosed fence at the end of an answer is the one case where
guessing is free.

The ground asks for the block in `words()` — the words a *human's* task is born
with. `child_words()` deliberately does not: a child's answer is read by the
tree that placed it, never by a person with a keyboard, and three sentences of
moves in a parent's context would be chrome paid for again on every later round.

`M-1`/`M-2`/`M-3` (`Alt` with a digit; `Alt` is what the terminal calls meta, so
the hint reads `M-1` in vim and emacs and `Alt-1` on the plain keyboard, the
same key in all three) takes the move onto the line the human sends from:

- with no line open, it opens one for a request, seeded with that sentence;
- with a request line already open, the sentence is appended on a line of its
  own — two sentences joined by a space are one request, and the human would be
  sending both;
- with a line open that is answering the surface rather than the model — a
  knob's value, an endpoint's address — nothing is appended and the notice says
  why, because a sentence about what to do next is an answer to nothing;
- past the last move offered, or with no moves at all, nothing opens and the
  notice says how many there were.

What happens next is the human's: `⏎` sends it as it stands, the editor's keys
edit it, `Esc` puts the line down and a second `Esc` drops it. The key never
sends.

The moves are drawn at the end of the report under the answer, each on its key,
in the dimmer weight the bills use — chrome rather than words of the answer. A
wrapped move hangs under itself, not under the key: a second line starting at
the margin reads as a second move. Only a settled task with an answer offers
them; a running task has nothing to offer yet and says so the way it always did.

Everything that is not the report reads the answer through the same split. `y`
— the copy that leaves the program — carries the answer without the block,
because what leaves this program lands somewhere with no keys to press, where
three lines in a fence would be read as the model's words. And a side question
(`/`), which is asked with the same ground as a task, shows its words without
the block: an aside has no queue entry, no report and no keys, so the moves it
offered would be a fence to read and nothing to press.

The keys are in the verb table, so the help screen and `pearl --usage` know them
without a second list: the answer's own row, not the queue's, and the report
prints each key beside the sentence it takes. The row is written `Alt+1|2|3` for
the hand and read through `counted` for the log, so the screen says `Alt-1` and
the count says `M-1` -- one table, both spellings, and a key can never be
offered in one place and missing from the other.

"Copy into the line to be sent" is the draft, and only the draft. Nothing here
writes the terminal's clipboard on `M-1`: the sentence is already somewhere the
human can edit it, and reaching through the terminal to a clipboard it cannot
read back would be a change to something outside this program that nobody asked
for -- the copy the human does want (`y`) is a separate key that says so.

## Consequences

A model that names a move badly costs the human one keystroke to edit and
nothing else, which is why the block is allowed to be wrong: it is an offer, and
the line is still the human's. A model that stops writing the block costs the
report three dim lines and nothing more — the parse is the surface's, and an
answer with no block is an answer.

The report's rows are laid out once and kept until something they were made of
moves, so the spelling of the key is part of what that cache is keyed on: a human
who switches to an emacs keyboard mid-run sees `M-1` on the next frame rather
than `Alt-1` under an emacs hand.

The line a move opens is a request line, so the whole draft machinery — the
editors, `Tab`, `Esc`, the height cap — applies with no new code, and the moves
are one more way to fill a buffer that was already the right place for them.

A digit under `Alt` is taken before the draft's editor sees it, which is a cost
worth stating plainly: neither editor binds a digit today -- `pearl-emacs` binds
`M-b`, `M-f`, `M-d` and the ends, `pearl-vim` binds letters -- so nothing is
lost now, and the key means the same thing whether the human is reading the
queue or half-way through a sentence. An editor that later grows emacs's
counting prefix (`M-1` as `digit-argument`) would be reaching for this key, and
the choice would have to be made again rather than silently made once.

Cost: every answer a human will read carries the asking for the block, the
block's own tokens when the model writes one, and a parse on every drawing,
copy and keypress of the answer -- the price of an offer the human may take
with one keystroke or ignore entirely.
