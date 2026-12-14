# Glossary

The words this design uses, each pinned to what it means here. One word for one
thing: where the ecosystem's word would import a claim PEARL does not make, this
page says which word replaced it and why. `agent` is the model; `runner` is the
loop. A record is a `log`, one line of it is an `entry`, and what goes on the
wire is a `message`.

### Log

The append-only record of a directory's work: one JSONL file, one writer, a
claim beside it (`pearl-log.jsonl`, `pearl-log.lock`). It holds every run
in a directory rather than one conversation (ADR 23), so the word `session` is
not used for it: a session is one conversation elsewhere, and this file outlives
several. Every reader -- a request, a report, a resume, a derived log -- reads
the log, and nothing rewrites it; a tail an interrupted append left half
written is put right when the log opens (ADR 46). Projected by folding, never edited (ADR 29).

### Entry

One line of the log: a seq, a role, its words, and the `covers` range it stands
in for if it is a fold. An entry names the task it was spoken for, so a topic
reads the entries whose task sits under it. A tool call and its result are two
entries.

### Message

One thing said on the wire: what `replay` builds from the entries a request may
carry. Not every entry is a message -- thinking, a queue snapshot, a bill and a
fold's page are the log's, not the model's (ADR 36).

### Queue

The node tree the human edits while the runner works. A tree in data, a
single-focus flat list in view. Persisted outside the model context so fold
cannot drop it. The core mechanism (ADR 2).

### Runner

The loop, as a background task over the queue: it runs whatever is placed
and waits when nothing is, so the surface never has to start work itself. It
holds the same queue the surface holds, because a queue is a handle over one
tree (ADR 17).

### Node

One entry in the queue tree, with an id (`NodeId`), a form, a state, a steering
log, an optional frame, an optional question, and children. A node is not
necessarily a task: a topic is a node that runs none of its own work. A parent
finishes only when its children settle.

### Task

A node whose form is `Task`: it runs, is priced, and settles. `a` and
`Request::task` make one. A topic is not a task, because it runs nothing
itself; a row is not always a task, because a topic wears a row too.

### Row

The line the surface draws for one node, task or topic: what the human moves,
focuses, and reads a badge on. A row is the view of a node, not a second kind
of work. The screen's words say row because the screen is what the human sees;
`task` is kept for the thing that runs, and `node` for the tree. "Add a task at
the cursor's row" is two true words: the new entry is a task, and the place it
lands is a row.

### Handover

The one line a node carries for whoever takes the row after it: what it
established, and what the next row must not do over again. Written by a row
that settles and read before a queued row is priced (`leave(id, handover)`,
`handover_of`, `handovers`); it lives on the node rather than in an entry, so
what a row hands on is one line and not a second conversation. It is why a
row that reads `drunk` can open its named move as an ordinary row instead of
restarting from nothing (ADR 67).

### Steering

An annotation on a queued or running node, drained at the round boundary. The
human's "also consider X", guaranteed not to be forgotten (ADR 10).

### Follow-up

A new node at the end of the queue, so the list reads in the order the human
typed it. Distinct from steering, which annotates an existing node, and from
placing a taken request after the focus, which is a deliberate reorder.

### Take and place

The editing model: `take(id)` lifts an unexecuted node into the hand as a
`Request`, the human edits it, and `place(request, position)` puts it back at a
new position or as steering. Append, insert and reorder are one move; a
rewrite changes a live task's objective without taking it out of the list.

Placing is not starting. Words a human writes are placed **held** -- the row
stands where they aimed it and the runner passes over it -- because composing a
list is the one moment they are not ready to pay for it. `␠` lets one row go,
`!` lets that row and every row after it go. Work the runner writes is placed
free: a part of a task being divided is work already under way, and a part that
waited would park the line with nothing on the screen to say why.

### Hand

The lifted node: `t` takes a row off the list and keeps it whole, parts and all.
`a` puts it back where the cursor is, `i` at the front, `r` renames it, and
`␛` gives it back the place it came from -- a lift is a move half made, not a
discard. A lift changes a place and nothing else: a row at work goes on working
while it is carried, a stopped row lands stopped, and `t`, `a`, `␛` and `Z` never
start or stop anything, so the hand needs no refusal and offers the row's own
badge as the whole answer (ADR 80).

### Topic

A root node that holds work and runs none of it: `A` starts one, its parts run in
their own time, holding it holds them all, and it is done when they are. `c` is
three readings of one key on a place: `c dissolve` takes it apart while none of
its parts has run, `c cancel` stops the whole line once one has, and `c drop`
takes a finished one off the list -- with the parts it held, which were the
place's. Dropping one topic on another merges them: the parts move in and the
empty topic goes.

### Draft

What the human is writing into the surface: a buffer with a caret, of any
number of lines, keyed by the chosen style (vim's modes or emacs's chords).
It takes its rows before the panes do, because it is the one thing on the
screen nobody can rebuild. `⏎` places the task; `Tab` gives the keys to the
queue and brings them back; `Esc` puts the draft down and a second `Esc` drops
it. A buffer with nothing in it is not a draft: opened and left, or written
and taken back out, it closes on the first of those keys and the surface says
nothing, because there are no words to keep and no row to come back to. A
question waiting for an answer is the one line that stays: the line is the
whole of the question, so a draft holding it is a draft with something in it.

### Move

One of up to three next steps a model offers at the end of its answer, in the
fenced `next` block the ground asks for: its answer is the words without that
block, its moves are the block's lines with their markers taken off. `M-1`,
`M-2`, `M-3` -- a digit under `Alt`; the bare digit is the layout -- puts that
sentence in the line the human sends from, which is the whole of the offer:
taking a move is not sending it, and `⏎`, the editor's keys and `Esc` are still
the human's. An answer with no block is an answer, and a move nobody offers
costs a notice, not a broken key.

### Request

A node not yet placed: a title, a `Form` (`Task`, `Steering` or `Topic`), and an
optional target. The disassembled form of a node; there is no separate draft type.

### Hold and run

Hold pauses a running node and saves its frame without an urgent successor;
running restores the frame. One key toggles between them, because which of the
two a press means is the node's state, not the human's to remember. Preempt is
hold plus an urgent node pushed ahead. A row that has just been written is
already held, so on it the same key is the run: nothing a human writes begins
until they say so.

The other half is the human's answer to a held list, `!`: on the focused row
it lets that row and the ones after it go, opens the place it sits in, and
leaves earlier rows held. It starts no round itself; it only says which rows
the runner may pick up. A paused row returns to line with its frame, and
a row left waiting on a question from a process that ended returns with
the answer still on it.

### Preempt

Pushing an urgent node ahead of the running one, saving the running node's frame
and pausing it. Resume restores the frame when the urgent node settles.

### Frame

The saved progress of a paused node, so running it on continues rather than restarts.

### Boundary

The safe point between rounds where steering is drained into the log. Never
mid-token.

### Projection

The view one request is built from: the pages the rows have written, covering
the rounds they stand in for, plus the recent entries those pages do not cover,
whole. Computed, never stored in place of the log it projects (ADR 7).

### Round mark

The line the loop adds to a tool answer about the round rather than the tool:
`[round 12]`, so the model can count what it has spent; one nudge after three
rounds in a row that each asked for a single call; and
`[unchanged since round 9]` for a file read again unaltered while the first copy
is still whole in the window. It travels on the wire only -- the log keeps the
answer as the tool gave it, so a replay does not inherit the loop's voice
(ADR 58).

### Sober

How a row reads from outside, in one word and the fact that earned it
(`facts::sober`). `tipsy` after four rounds in a row that changed nothing in
the tree, or -- from the fifth round on -- when under a quarter of the row's
own bill is new, the rest being the same conversation sent again. `drunk`
after eight such rounds: the tools are withheld for that round, so the round
it answers in is the round it stops in, and the first move it named opens as
the row after it, queued -- one move, not the list (ADR 67). The word is the
loop's own -- kept in `facts.rs` and spoken to the model, never printed on the
surface: the human sees the same fact as rounds that changed nothing, in the
tree.

An observation and never a control of its own: the word stops nothing and the
effort sent to the endpoint does not change, because a row that reads `drunk`
is still the one that knows what it was asked. What withholds the tools is the
round the loop builds from the reading, not the reading itself: the row is
asked for words and answers, so a `drunk` row is not a wall and not an ending.

Withholding the tools is not free. A request without tools does not match the
prefix cache a request with tools warmed, so the round it is withheld for is
paid at the full rate: in the run ADR 67 was written from, the ninth round
carried 3% of what the eighth carried and still cost 27.7k tokens whole. A row
pays that once, not once a round, and it is the price of the last word rather
than a reason not to say it.

The thresholds are magic numbers kept in this one place so the next person can
argue with them instead of hunting them across the loop.

### Carry

What a request hands the model, and the page it writes back.

The first is the `carried` figure on the room line: the meter's estimate of
what this round's request weighs -- every entry the projection keeps, the page
included -- and not the last round's bill. So `[the room: 16% of the point,
24.3k of 150.0k]` and the threshold that tells the row to fold are one number
read twice, and the bill read afterwards is a second number: what the endpoint
charged for the request, not what the loop predicted it would.

The second is the carry block: the words a row owes when the window is nearly
full -- what this row has established, what it tried, what it learned and what
is left, closed by a line that starts `still owed:` naming what any row on this
line promised and has not done, or `still owed: none`. The mechanism asks for
that line and refuses a page without it -- the page comes back with words saying
what is missing -- so what a page owes the rows it replaces is a rule and not
a hope that the row was thorough. The block is the content, and the fold is
what the row does with it: the act of writing it, the `Role::Fold` entry that
records it and the only word the tree has for it (ADR 68).

An entry reaches the model only when it can be put on the wire as a message,
which is why a page is carried and the snapshot saved beside it is not: the
view is a projection of the log into messages, and a checkpoint of where the
row had got to projects into nothing.

### Fold

The act, the entry and the only word for a shorter context: the rest of the
ecosystem splits this into `compaction`, `compression` and `summarising`, and
PEARL spends one word on it. A fold is the **page** a row writes -- one
`Role::Fold` entry recording what it has established, what it tried and what is
left, with the `covers` range it replaced (ADR 41, ADR 68). The row writes it
when the room line says the window is nearly full, and no model call is spent
on it: the round that answers is the round that folds. The report says
`results: folded 12 older tool outputs to a line each` for the older results a
request stops carrying whole, and the status line counts `folded 1x` beside
`48k/128k ⅜` -- that line's own fold, printed only while its row has the
cursor.

### Coverage

The `first..=last` seq range a fold's page stands in for. It is what makes a
second page reach back to the start of the conversation instead of only to the
last one (ADR 16).

### Meter

The estimate of how full the context is, and the factor it learns. It counts CJK
characters one for one — a character count divided by four underestimates them
by up to four times — and divides the rest by four, then scales by the ratio it
observed between its estimate and the billed `prompt_tokens`.

### Room line

The first line of every round after the first: `[the room: 16% of the point,
24.3k of 150.0k]`, the share against the point and the numbers behind it.
The point is the human's trigger and the tip is four fifths of it
(`TIP = 0.8`); the rest of the room is what a round of tool output needs.
Above the tip the line grows into the instruction to fold now, so the model
sees the wall before it is against it rather than after.

### Single-focus

The view discipline: one cursor for attention, many badges for awareness. The
human tends one focus while execution runs in parallel (ADR 11).

### Badge

Awareness without attention: the state of a row the cursor is not on, drawn as a
mark rather than a line. It is the other half of single-focus -- the focus is
where the keys go, a badge is everything the human must be able to see without
moving the cursor there. A settled task's badge says it settled; the report says
what came of it.

`◇` is the badge of the third thing a row can be: neither the runner's `·` nor
a pause the human asked for, but a row waiting for the hand that wrote it.
A place wears none: a topic has no state of its own, only the `✚` that says
what it is and the `done/total` its parts make true.

### Subagent

A derived log spawned under a queue node (`parent-{child}.jsonl`), running
its own loop inside its own copy of the workspace (`.pearl-children/<child>/`)
and settling as a queue event. The parent finishes only when every child settles;
the human keeps one focus. A child that spends its rounds stops in `Paused` with
its copy kept, exactly as a task's row does, and `␣` gives it the next stretch in
that same log and copy (ADR 61).

### Workspace copy

The tree a child works in, made when it is spawned. Its files are the child's
own while it runs, so two children cannot collide; when it settles, the files it
changed land in the trunk as one op, and a file the trunk changed meanwhile
refuses the landing rather than being overwritten (ADR 15, ADR 48, ADR 49). The
snapshot the landing is a diff against is written beside the child's log, so the
copy can be landed after the launch that made it is gone (ADR 61).

### ADE

Agent Development Environment: the model is the subject; the editor, if any, is
a light peripheral. PEARL is queue-centric, not editor-centric. The name is the
ecosystem's and is kept; the loop it runs is the runner.

### AppContainer

A Windows low-privilege profile: a unique SID that can touch nothing it was not
granted. Half of the Windows sandbox (ADR 5).

### Job Object

A Windows kernel object that groups processes; with kill-on-close it takes the
whole tree down when its handle closes. The other half of the Windows sandbox.

### Landlock

The Linux kernel's unprivileged sandbox: a process restricts itself and its
children without root. The Linux sandbox.

### Seatbelt

The macOS sandbox, driven by `sandbox-exec` with a profile. The macOS sandbox.

### Baseline

A snapshot of every work file in the workspace, taken on each side of a shell
command. The two are diffed to name the paths the command changed; taking the
op back puts those paths as they were: changed files go back, created files are
removed, deleted files return. Pearl's own state is not work and is left out
(ADR 31); the bytes wait on disk under content-derived names, so a run keeps
one copy of each unchanged file rather than one per command (ADR 32). The
shell's revert (ADR 13, ADR 88).

### Window of lines

What one `read` shows: numbered lines from `offset`, at most 2000 of them and
at most 64 KiB, whichever comes first, and any single line cut at 2000
characters. The cut names how many lines are left and the offset that gets
them, because a reader told only "truncated" has to guess -- and guessing is
what a `sed` one-liner was doing by hand. Only the window is held: the file is
streamed a line at a time, so reading twenty lines of a large file does not put
the file in the log and in every request after it. A row names the range it
read (`read src/x.rs:1200-1399`).

### Hit

One line `search` found, written `path:line:text`. The text is text: a leading
`^` means the line starts with it at column zero, a dot is a dot, and a pattern
only a regex engine reads is refused with the shell door that does it (ADR 34).
A search shows at most 200 hits and 32 KiB and counts the rest; no hits at all
says how many files were searched, so an empty answer cannot be mistaken for a
tool that did not work.

### Mark

What a file looked like when the last capture read it: its modification time,
its length, and the name its bytes wait under. The next capture takes the name
without reading when both still agree and the time is older than the second it
is asked in -- a filesystem that stamps whole seconds cannot tell two writes in
one second apart, and an undo built on that mark would restore the wrong bytes
in silence (ADR 35).

### Yank

`y`, handing the focused task to the terminal as an OSC 52 clipboard write: its
words, its notices and its answer, without the bills the report adds. A
terminal that refuses gets the text in a file whose path the notice names.

Unrelated to a workspace copy: one hands text to another program, the
other gives a child a tree of its own.

### Op id

The number an op reports, naming its entry in the ledger. Nothing on the
surface takes an op: `z` takes back the focused row, and the model's `revert`
does the same (ADR 66). Each op keeps its own paths, independent of every
other's.

### Lane

A line of work that runs in a copy of its own: a child under a subagent, or a
branch. A lane's files reach the [trunk](#trunk) only by landing, and only
when the landing is one revertible op, so a lane's work never arrives as a
pile of edits nobody can undo together (ADR 48).

### Work line

A serial conversation the runner hands out one row at a time. A topic is a
work line of its own; all bare rows under the root share the default line.
A launch runs several work lines at once, and `space` on a second still-queued
line is how the human asks for it. A [lane](#lane) is a different thing: that
is a fan-out child's copy, not one of these lines (ADR 89).

### Worktree

A second root belonging to one topic. `o` gives a topic a worktree under the
repository's `.git`; `O` queues one row that lands it. The topic keeps its
form and its serial line, wears `✚⌁` on the screen, and writes into its own
ops ledger until the landing checks its paths against the base and crosses
into the trunk as one undo (ADR 95). Git makes and removes the directory; it
does not perform the landing.

### Write lane

The one permission to write the [trunk](#trunk) in a launch. A tool call takes
it inside its round, holds it for that write, and hands it on when the write
is done. A line that waits stays `Running` and says so on its row; it does not
pause and re-run the round (ADR 89). A line without the lane works in its own
scratch, where its writes cannot reach another line (ADR 90).

### Trunk

The tree the human's own directory is, and the only place a [lane](#lane)'s
work can arrive: what a landing puts back, and what a conflict there refuses.

### Landing

The one op by which a [lane](#lane)'s work reaches the [trunk](#trunk): a merge
recorded with its base commit and the commits it brought, so one undo puts the
trunk back as a whole. Not an approval -- a gate the human cannot perform is a
reading they will not do -- and a landing that cannot be undone as one op is
refused (ADR 48).

### Thinking

What the model worked out before answering, when the endpoint sends it. Kept in
the log and on the node, folded on screen, never replayed as input.

### Nesting

Putting a part under a task (`n`). The parts run first, depth-first, and the
whole reads what they found; a held part holds its subtree.

### Fan-out

A running node asking for children: the `subagent` tool takes titles, each child
runs in its own log and workspace copy, and their answers return to the
parent as one tool result.

### Page

One window's height in rows, for either window. The plain key pages the queue
and carries its cursor; Alt pages the report.

### Layout

Which window the screen is given to: queue, report, or both. A direct choice
(`1`/`2`/`3`), not a focus -- every key already names the window it acts on.

### Scratch roots

The directories a confined child may write besides the workspace: `$TMPDIR` and
`/tmp`, both spellings. Where a script, a log or an intermediate goes.

### Place

The ground the work stands on: the workspace directory, the branch and its
changed-file count, and the sandbox policy in force. Shown on its own row.

### Round

One model call and the tools it asked for. A row may spend 64 of them without an
answer; then it stops where it stands, says how many it spent and that `␣` gives
it another 64. The count is the loop's bound on a model that keeps asking, and
it is the human's to pass rather than a wall.

### Plan

What a row says it will spend before it spends it: `rounds`, `tokens` and
`minutes`, the three numbers a request's fenced `plan` block names. `tokens`
is the whole row's bill, not one request: every round re-sends the
conversation, so N rounds cost roughly N times one round's weight. It is
checked and not obeyed -- the report prints the promise and every round's bill,
and the ledger prints both halves as `~3r/44.0k -> 6r/104.8k` for the rows on
this tree, so the next row prices against how far off the last ones ran.
`minutes` is the row's own clock -- the wait for the model plus the tools it
calls -- not the length of the whole human task. The ledger prints its miss
beside rounds and tokens, and the anchor names the clock of the last settled
rows (ADR 93). Beside that, the first request carries a price anchor naming the
rounds and tokens those rows actually paid, which the row can depart from by
saying why.
An answer without a plan is billed and asked once again before its tools run,
with the same anchor in the retry (ADR 92); a second unpriced answer is left
unpriced and the report says so. A plan that runs out means the next message is
the change or the reason there is none.

### Cost

Tokens up, tokens down, elapsed time and a round count for one request, summed
into a task's total and the directory's. Read at three scopes from one ledger: a
round, a task, and the directory.

A prompt the endpoint's cache already had is billed at a fraction of a fresh
token, so the `↑` on a row says which half was new: `↑6.8k+77.8k` is six
thousand tokens sent and seventy-seven thousand handed back by the cache. A
count in these readings climbs `k` to `m` and stops there, because a night of
work is measured in millions and `1456.7k` is a million spelled the long way.

A request is billed for the whole conversation it read, so a task's `↑` is what
was paid, not what the work added: the bills of one task climb as the
conversation grows, and a row of them read as "each round used more" is a
misreading the line has to prevent. Each bill therefore carries both --
`↑0.5k+1.0k` is the part that round added and the part it re-read, summing to
the 1.5k prompt it cost, spelled in one unit because they are compared. A
first round that added everything it read says `↑1.0k+0`; the zero is kept so
every row, the header and a bill have one shape.

### Bill

One round's cost as the log records it, written once the round is over -- after
its tools have run, since the round is not over until they have. The report
itemises the rounds, so a resume reads them from here rather than from a copy
inside every snapshot. The charge and the growth are kept apart on it, because a
resumed report has to say `↑0.5k+1.0k` for a round it did not watch. The time
on it is the wait: what the tools took is added to the task's total, not to the
round's bill, because a tool can take minutes and hiding that in the wait would
make the wait a lie.

Before the bill lands, the round still in hand is drawn in the same column as
`round N  in flight ... 12s so far`. That number counts the wait from the
request's start and stops when the row leaves Running (ADR 94). It is a clock,
not a charge: no token figure is printed for a bill the endpoint has not
written.

### Footprint

The resident memory the OS reports for this process, shown as `mem 14M`. The
kernel's figure, not an estimate. What it holds is the list and the request in
flight, never the night behind them: a request reads the conversation it will
send and drops it, a shell op's before-image and a write's snapshot wait on
disk, and a log a night long is streamed rather than read into memory. `FileSnapshot`
is the code name for those bytes; an old `before-image` in these pages and the
ADRs means the same thing, never a multimodal picture. So the
figure is a floor of a few megabytes plus the list's own text -- a couple of
kilobytes a row, measured by holding two forty-row lists and comparing. It
climbing means the list got longer, which is the work the human asked to see,
and it climbing with the number of steps rather than the number of rows is a
bug: the stories in `crates/pearl/tests/memory-tests.rs` are the ones that say
so.

### Credential

A key and the house it belongs to, resolved at use from the house's environment
variable or an authinfo line naming the endpoint's machine -- `~/.authinfo`, or
`~/.authinfo.gpg` through the user's gpg. Never stored.

### Keys

The motion style — plain, vim or emacs — cycled with `K` and saved with the
other defaults. Actions keep their letters in every style.

### Gauge

The live reading of the context window: what the last request was billed for
and how many times each line's history has folded, shared by the runner and the
surface. The fold count is kept per task and read only for the focused one,
because a fold is a fact about one line's log; with no task under the cursor
there is no count to show.

### Ops ledger

The writes that can still be taken back: each shell op's before-snapshot and the
command that produced it, shared by the runner and the surface. Taking one back
consumes it, so a second attempt says there is nothing there.

### Settings

The knobs in force: the model, the thinking effort, the context window and the
fraction of it at which history folds. A handle shared by the surface and the
runner, so `:` changes them for the next request rather than the next process.

### Refusal

Why the last key did nothing, in the task's own words: the state it is in and
the state the move needed. Shown above the key line until the next action works
or `␛` dismisses it. A key offered and silently refused leaves the human
guessing whether the tool is broken or they are.

### Activity

What a running task is doing right now, in the runner's words: `asking the
model`, or the tool and the thing it touches. The newest act replaces the last,
and the report takes its place when the task ends. It is what the pane shows
during the wait, so the wait is not a blank.

### Notice

A line on a task saying what the environment did to it, rather than what the
model said, and the round it happened in (`round 3: results: folded 16 older
tool outputs ...`): a write the sandbox refused, with the words the OS used and
the ground writes may land on; or history folded into a page, with how many
rounds it stands in for and the size before and after (`26.4k -> 7.1k`).
Notices are drawn above the answer and outlive it -- the
activity line is replaced when the task ends, a notice is not, because an answer
shaped by one is not the whole record without it. The header's fold count is the
log's figure; a notice is the task's.

### Report

What a task produced: its reply, or the reason it failed. Shown in the pane below
the queue for the focused task, tail-first, so the human reads the work while
shaping the next task. A badge says a task settled; the report says what came of
it.

### Scope

What discovery may find in the workspace: git's ignored paths and the build
directories are out by default, and the first line of the screen says
`scope+N` once a path has been put back. `X` opens a prompt that puts one path
back; the same
handle is read by `search`, by a baseline and by the copy given to a child, so
what is out of reach is also not captured or copied (ADR 59). A path named
explicitly can still be read or edited -- the scope governs finding, not what
a person or the model asked for by name.

### Aside

A side question held outside the queue: asked against the log read-only,
answered without entering the log, shown on the surface until dismissed. The
`/btw` move. Not work, so the scheduler never sees it (ADR 14).
