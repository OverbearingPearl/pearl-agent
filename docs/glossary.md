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
written is put right when the log opens (ADR 46). Projections collapse settled
rows to their handover line on read; they never edit the source (ADR 29).

### Entry

One line of the log: a seq, a role, its words, and the tool calls or call id it
carries. An entry names the task it was spoken for, so a row's report reads the
entries spoken for it. A tool call and its result are two entries. A settled
row's one-line handover is written as a `Role::Handover` entry when a later row
replays the line; old logs that spelled it `fold` still deserialize. The writer
stamps each entry with `at`, the epoch milliseconds it was written at, so a gap
between two entries is a duration; a record from before the stamp existed has
no `at` (ADR 193).

### Packed entry

An entry whose large text is stored as `z1:` plus the base64 of a gzip stream.
The pack guard keeps that form only when the whole stored string is shorter than
the plain text, so an entry never expands on disk; a missing marker means plain
and a corrupt envelope falls back to the original (ADR 144).

### Message

One thing said on the wire: what `replay` builds from the entries a request may
carry. Not every entry is a message -- thinking, a queue snapshot, a bill and a
handover are the log's, not the model's (ADR 36).

### Replay plan

The one-pass reading of a task's entries that replay builds before it draws
messages: the newest system sequence, the answered and asked tool-call ids, and
each entry's parsed calls by index. The message pass then parses nothing and
clones only the text that survives; the rules for dropping stale, unanswered and
unasked entries are unchanged (ADR 143).

### Queue

The flat list of rows the human edits while the runner works. Persisted outside
the model context so context compression cannot drop it. The core mechanism
(ADR 2).

### Runner

The loop, as a background task over the queue: it runs whatever is placed
and waits when nothing is, so the surface never has to start work itself. It
holds the same queue the surface holds, because a queue is a handle over one
queue (ADR 17).

### Node

One entry in the queue, with an id (`NodeId`), a state, a steering log, an
optional frame, an optional question, and the fixed line it belongs to
(`line`). Every node is a task now: there is no parent or child.

### Node id

The `NodeId` a node carries: a UUID v4 string minted from one 128-bit seed drawn
per process and an atomic serial, with the version and variant nibbles set so
every reader sees an ordinary random UUID. It names a row in one local queue and
log, survives a resume, and is never a credential: the serial is predictable
after one id is seen (ADR 145).

### Task

A node that runs, is priced, and settles. `a` and `Request::task` make one;
every node in the flat queue is a task.

### Row

The line the surface draws for one node: what the human moves, focuses, and
reads a badge on. A row is the view of a node, not a second kind
of work. The screen's words say row because the screen is what the human sees;
`task` is kept for the thing that runs, and `node` for the entry the queue
holds. "Add a task at
the cursor's row" is two true words: the new entry is a task, and the place it
lands is a row.

### Direct paint

The surface's cell-level drawing path: `paint::Paint` wraps a closure over
`(Rect, &mut Buffer)` as a `Widget`, and helpers write cells for rows, rules,
frames and paragraphs without a widget's full-area style sweep and per-frame
grapheme segmentation. ASCII takes a byte loop; non-ASCII delegates to
ratatui's `Span::render`; overlays keep `Paragraph` (ADR 146).

### Handover

The one line a settled row carries for whoever replays the line after it: what
it changed (up to three path names, the rest counted), what it committed, what
it promised and spent, and for a `Done` row the last line it established.
Rebuilt deterministically from the settled node, clipped, and never a second
model call. Written by a row that settles and read when a later row's view
collapses the settled row to one line (`leave(id, handover)`, `handovers`); it
lives on the node rather than in an entry, so what a row hands
on is one line and not a second conversation.

### Steering

An annotation on a queued, running or paused node, drained at the round
boundary; when the node is waiting on the human, `s` supplies the answer
instead. The human's "also consider X", guaranteed not to be forgotten (ADR 10).

### Follow-up

A new node at the end of the queue, so the list reads in the order the human
typed it. Distinct from steering, which annotates an existing node, and from
placing a taken request after the focus, which is a deliberate reorder.

### Place and edit

The editing model: `Request` is a task not yet placed, `Position` says where it
lands (`After` the focus, `AfterRow` a named row, `Last` at the end, `Now` at the front), and `place`
puts it on the list. `a` inserts after the focus, `i` puts the row first, `r` rewrites a
live objective in place, and `s` steers or answers. There is no hierarchy to aim at:
the list is flat.

Placing is not starting. Words a human writes are placed **held** -- the row
stands where they put it and the runner passes over it -- because composing a
list is the one moment they are not ready to pay for it. `␠` lets one row go,
`!` lets every paused row and waiting question go.

### Line

A first-class work line with two required pieces of metadata -- a git
repository root (`repo`) and a git branch -- and one optional piece, a git
worktree path. The `Line` type lives in `pearl-core::line`, and git operations
on it (checkout, branch, commit, merge, sync, worktree) in `pearl-git::worktree`.
A line with no worktree is a **baseline**: its rows run in the
repository's own checkout and commit directly to its branch, and it never
requests a merge. A line with a worktree is a **workline**: its rows run in that
linked worktree, and its committed work merges back into the baseline of the
same repository through a merge row hosted there.

The launch directory's repository is the **default line**: the *default
baseline* when its line has no worktree, or the *default workline* when it was
forked from that baseline. Every other line in a superproject is a **submodule
line** -- at any nesting depth, and whether its checkout lives inside or outside
the superproject directory. A line belongs to exactly one repository, so its
merge host is always a baseline of that same repository, never another
repository's default line.

`L` forks a numbered **planned workline** without doing git I/O; the runner
creates its linked worktree from the repository baseline on the first row.
`Tab` cycles the queue views (`all lines`, `non-empty lines`, `running lines`);
`l` opens the line picker to target a line, move the focused row (`m`) or copy
it (`c`). Rows on one line run serially and different lines run in parallel,
capped by the live lane setting (two by default, one to eight via
`: lanes <n>` or `N`; `PEARL_LANES` sets the launch value). Pearl's commit tool
commits only the row's own changed paths, writes the message through the model
when the call omits one, refuses a subject that repeats the commit on top
(unless a merge or rebase is in progress), and never stages submodule
gitlinks from a superproject line.

### Repository target

The repository root a line is bound to. The launch repository is the default
line; a superproject's submodules -- discovered recursively from git's own
`.gitmodules`, nested and out-of-tree included -- each get a worktree-free
baseline line on the branch their checkout currently has checked out. A
submodule line always works in the submodule's own repository, never the
superproject's. The topology and naming rules live in `pearl-git::submodule`,
beside `pearl-git::worktree`.

### Launch scan

The work a launch does before its first frame: resolve the launch root, ask git
once per repository which of Pearl's ignore lines are missing, walk
`.gitmodules` once for every nested submodule, and read each checkout's branch
from its `HEAD`. One ignore call and one walk per launch; the scan is finished
before the list paints (ADR 174).

### Prompt module

`crates/pearl-runner/src/prompts.rs`: the one home for every system prompt,
prompt template, summary prompt and tool description the model sees. Each
text is asserted byte for byte against a golden file under
`crates/pearl-runner/tests/golden/`, and a changed byte needs an ADR
(ADR 215).

### Normal row

A normal task row added with `a` or `i`. It currently follows FreeHand's
control flow:
FreeHand's system prompt with the real tool list and bounded-inspection
guidance, and the per-line transcript path and image spelling placed in a
runtime tail after the static base, an editable `transcript.json`
under `.pearl-sessions/line-<line>/`, Pearl's product tools plus `bash`, a
`[harness]` status line appended after every turn,
transport and empty-reply retries with FreeHand's delays, and an end when the
assistant replies with no tool calls. There is no soft/hard round nudge and no
automatic continuation; `MAX_NORMAL_TURNS` (1,000) is only a runaway safety
ceiling.

### Oneshot row

A oneshot row added with `o`. It currently follows mini-swe-agent's control
flow: one system
message, mini's instance prompt, a single `bash` tool, JSON observations whose
output is elided head-5k/tail-5k above 10,000 characters, format-error retries
that fail as `RepeatedFormatError` after three consecutive invalid responses,
and completion on the `COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT` sentinel with a
zero return code. It never asks a human, dispatches or opens a row except its
merge back to the baseline; the typed round, fresh-token and spend ceilings
bound it, all defaulting to `∞`. Its own model carries its candidate's
endpoint (ADR 230), so a model from another house is asked at that house, and
its effort is its own reading — `auto` sends no thinking field — stepped over
the ladder that house can say, never the status bar's (ADR 249).

### Context window and compression

The model's context window is a fact, never a user setting: it is resolved from
the model id through an exact table, family fallback, house fallback and a
conservative 128,000 default, and a provider context-overflow refusal can lower
it for the row. The fixed compression line is
`min(90% of window, window - 20,000)`. When the estimated request reaches it the
row records an alert and a queue note, asks the model for a structured summary,
replaces older history with that summary while keeping the newest work, and
archives the pre-compaction transcript under the row's session directory. The
status bar always prints the fixed window and current fill.

### Auto line

A line provisioned by rule instead of by hand: one worktree-free baseline per
discovered submodule (on the branch its checkout already has checked out), and
a numbered planned workline (`<line>-2`, branch `pearl/<line>-2`) forked by `L`.
Auto-dispatch is free in every direction -- baseline to baseline, superproject
to submodule and back, sibling to sibling, cross-repository and workline to
baseline -- with one restriction: a dispatch never lands on a workline
(ADR 201). A task naming one baseline is moved by the runner to that baseline;
a task naming two or more is fanned out into one row on each named baseline,
and the original row settles with `split into N lines: ...`. A task naming only
its own line leaves the row where it is, and the origin checkout's own paths
keep the row on its line (ADR 195). `L` forks from the line under the cursor
and opens the add draft on the new line, and inside `l` it forks the line under
the cursor and leaves the picker standing on the new empty line with the
focused row intact, so `m` moves that row onto it or `c` copies it there as a
held carrier (`Enter` then makes the new line the cursor's line). `l` itself
jumps the cursor to a line's header, moves a row (`m`) or copies it as a held
carrier (`c`). The line under the cursor is the target, running or not; the
surface never relocates a task the human placed.

### Dispatch batch

A task that names other lines dispatches rows onto those lines' baselines: one
named baseline moves the row, several fan out one row per baseline. Every
target is a baseline: nobody dispatches to a workline, and every other
direction is allowed (ADR 201). With a surface attached the human is asked
first: the question stands on the row in `AwaitingInput`, the runner waits on
that row while it stands -- so the line's later rows do not run past it --
only a `y` answer moves or fans the row out, and a refusal is remembered so
the row is asked once (ADRs 236, 244). A question never outlives its row, and a
row PEARL wrote itself (a commit of another row's paths, a sync-resolve of a
merge) is never routed by its own title (ADR 244). Every dispatched row carries a `dispatch_group`
token, the `dispatch_origin` line, and the `dispatch_lineage` of lines the work
has passed through. When every member of a batch has settled, the origin line
opens one **continuation** row that reads the member answers (ADRs 192, 199).
The continuation is keyed by the batch, carries the union of the members'
lineages, and never auto-routes by title. A dispatch batch member never opens a
row of its own (ADR 189), and a dispatch onto a line the chain has already
visited is a structural no-op (ADR 201). A continuation reads each member's own
row and not the member line's earlier history, and its title names the boundary:
it commits pointers on its own line and never writes inside another line (ADR
194). A merge row is a git merge hosted on the target baseline, not a dispatch
continuation.

### Cursor line

The line under the cursor: the line whose header holds the cursor, or the line
of the row it holds. There is no separate active-line state; `l` jumps the
cursor to a header, and `a`/`i` place into whichever line the cursor names.

### Flash

A four-second inverted marker for a value that just changed: three blinks of
one second lit and half a second dark each. `pearl_tui::Flash` owns the timing
and key; screens use it for a newly created line badge and for the header
model / effort items cycled with `m` / `e`. Opening a picker with uppercase
`M` / `E` does not flash.

### Queue view

Which line groups the queue shows: `all lines` shows every line's group on one
screen; `non-empty lines` shows groups that hold at least one row; `running
lines` shows groups with a row at work -- running, or stopped on a question it
is waiting for the human to answer, because a row on `ask` still holds its line
and its lane. `Tab` cycles all three and the footer
names the current view. The default line and the cursor's line are pinned in
every view, so the focused row never disappears under the cursor.

### Line overview

One strip above the queue whenever a line exists, including the single
default line. It fills the width with the most
active lines (running, runnable, historical activity, recent) compactly with
`◉running ◌runnable ⋄held` and `+N more · l list`. Colour means state: green
running, yellow runnable, dim idle, neutral held. A leading `›` marks the
cursor line; there is no `*` target mark. Group headers show the full
line/branch/worktree; grouped rows do not repeat the line tag.

### Naming badges

Line, branch and worktree are separate namespaces: `line:<name>` with `⑂`,
`branch:<name>` with `⎇`, and `wt:<path>` with `▣`. The default line is named
after the launch repository directory, so `line:rust` and `branch:main` cannot
be confused. Baseline and workline are classifications of a line, never
namespaces: every line wears `⑂ line:<name>` whether it is a baseline or a
workline, and the header names the classification (`default baseline`,
`default workline`, `submodule baseline`, ...) in its own tail.

### Line picker

`l` opens the list of work lines. Each row shows the owner (`default`, `yours`,
`pearl`), state counts (running, runnable, held, settled), row count, branch,
worktree (or the repository root for a baseline), classification
(`default baseline`, `default workline`, `submodule baseline`, ...), first
question and plain `git merge <branch>` hint; the owner prefix is the only
marker, with no `*` target column. Bare digits pick a numbered row directly;
`Enter` puts the cursor on the highlighted line's header, so new tasks join that
line. `m` moves the focused row to the chosen line; `c` copies it as a held
carrier. Moving changes queue membership only -- commits already made stay on
the old branch, and a running row is refused until it settles. An empty
workline is reclaimed with its worktree and branch once git proves its work has
merged (or its branch is gone) and the checkout is clean; a line that still
holds a row keeps its worktree. Baselines -- the default baseline and every
submodule baseline -- are never removed, even when empty or when a submodule is
no longer discovered under the launch root.

### Pending line

A planned workline created by the TUI with a name, repository root, branch and
planned worktree path, but whose worktree directory does not exist yet. It costs
no UI-thread git call; the runner creates the worktree and binds the line before
its first row runs. The live sweep keeps a pending line while the human types;
launch cleanup forgets one that survived a restart without a checkout, since no
draft survives a restart.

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
While that draft is focused the question stays written on the line above the
words: the draft row names only `answer: `, so the question it is answering
belongs on the glass for as long as the human is typing (ADR 250).

### Continuation

The row a line opens after a dispatch batch settles on it, reviewing each
member's answer. It is a normal row keyed by the batch, placed on the
origin line's queue, and it never re-routes by title. The same word describes
the Pearl-opened commit or resolve row queued directly after a settled row; that
hand-off is short, lowered-effort and opens no further row.

### Request

A node not yet placed: a title, an optional target (a steering request names
the row it attaches to), an optional key for idempotent placement, and an
optional fixed line (`None` takes the queue's default line). There is no
separate draft type.

### Hold and run

Hold pauses a running node and saves its frame without an urgent successor;
running restores the frame. One key toggles between them, because which of the
two a press means is the node's state, not the human's to remember. A row that
has just been written is already held, so on it the same key is the run: nothing
a human writes begins until they say so.

The other half is the human's answer to work that was stopped, `!`: it resumes
every paused row, every question left waiting in the queue, and every row the
restore held -- a row that was `◌`, approved and waiting for the runner, when
the process ended, so the relaunch, not the human, is what holds it. It never
starts a held `⋄` row that has not begun:
those are the human's unstarted work and still wait for their own `␠`. It
starts no round itself; it only says which rows the runner may pick up. A
paused row returns to line with its frame, and a row left waiting on a
question from a process that ended returns with the answer still on it.

### Frame

The saved progress of a paused node, so running it on continues rather than restarts.

### Boundary

The safe point between rounds where steering is drained into the log. Never
mid-token.

### Projection

A derived view of the append-only log, never an edit of it. The newest queue
snapshot restores the list, and replay collapses settled rows to their handover
line when a later row reads the line; the source entries stay untouched (ADR
7). Context compression is separate: it replaces only the history the next
request carries and archives the prior transcript.


### Carrier

A held row opened on another line to carry a finished row's answer by
reference. Its `carried_from` points at the source; the source keeps its line,
worktree and answer. A carrier costs nothing until the human presses `⌠`, and
`C` jumps to the newest carrier.

### Meter

The estimate of how full the context is, and the factor it learns. It counts CJK
characters one for one — a character count divided by four underestimates them
by up to four times — and divides the rest by four, then scales by the ratio it
observed between its estimate and the billed `prompt_tokens`.


### Single-focus

The view discipline: one cursor for attention, many badges for awareness. The
human tends one focus while execution runs in parallel (ADR 11).

### Badge

Awareness without attention: the state of a row the cursor is not on, drawn as a
mark rather than a line. It is the other half of single-focus -- the focus is
where the keys go, a badge is everything the human must be able to see without
moving the cursor there. A settled task's badge says it settled; the report says
what came of it.

`⋄` is the badge of the third thing a row can be: neither the runner's `·` nor
a pause the human asked for, but a row waiting for the human who wrote it.
A relaunch holds every unfinished row, so a row that was `◌` wears `⋄` too;
what separated it from one the human never started is kept on the row, which is
why `!` can let that one go and leave the other waiting for its `␠`.

The queue frame's bottom rule names every badge at its right end, right-aligned
and split the way the top rule's hint is -- the glyph read as a key, its word
furniture dim: `◌ queued· ◉ running· ? asks· ⋄ held· ⏸ paused· ✓ done· ✗
failed· ⊘ cancelled· ✎ changed· ⏏ committed· ⤓ landed`. A window too
narrow for the whole legend drops it whole, and the reading stays in this
section and on the `?` key screen.

### Balance

The selected house's last reported account balance, shown on the status row as
`bal <money> <countdown>`. A value below 10 units of its own currency -- no
conversion -- takes the alert style on the money; `~` marks a stale reading and
the countdown keeps its strong weight. No warning glyph is appended.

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

### Window of lines

What one `read` shows: numbered lines from `offset`, at most 1,000 of them and
at most 7,500 characters per answer, whichever comes first, and any single line
cut at 2,000 characters. The cut names how many lines are left and the offset that gets
them, because a reader told only "truncated" has to guess -- and guessing is
what a `sed` one-liner was doing by hand. Only the window is held: the file is
streamed a line at a time, so reading twenty lines of a large file does not put
the file in the log and in every request after it. A row names the range it
read (`read src/x.rs:1200-1399`).

### Hit

One line `search` found, written `path:line:text`. The text is text: a leading
`^` means the line starts with it at column zero, a dot is a dot, and a pattern
only a regex engine reads is refused with the shell door that does it (ADR 34).
A search shows at most 100 hits and 6 KiB and counts the rest; no hits at all
says how many files were searched (or that an optional glob matched no files), so
an empty answer cannot be mistaken for a tool that did not work. A glob without
`/` matches a file name anywhere, while one with `/` matches the
workspace-relative path with `**` spanning directories (ADR 162).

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

### Lane

A worker slot in the fleet. The launch starts enough workers for the ceiling
(eight), while the live lane setting -- two by default, one to eight via
`: lanes <n>`, `N`, or `PEARL_LANES` -- gates how many lines may be in flight
at once. A lane claims a free line, so effective parallelism follows ready
lines rather than a fixed count.

### Wait reason

Why a queued row is not running right now, as one word: its line is claimed by
another lane, its parent row on a split is still queued, or the source line of a
merge is not yet idle. One test answers it -- `Tree::waiting` in `pearl-core` is
the only judge, and `Queue::wait_reason` reads it out for a row against the busy
lines; the dispatch scan (`Tree::next_queued`) takes a row exactly when that
same test returns nothing, so the order the runner picks and what the surface is
told can never disagree. The phrases a row's tail carries are `line is busy`,
`waiting on its parent` and `waiting on the source line`. Changing the test
changes both the dispatch order and the screen, in one place.

### Work line

A first-class line the runner hands out one row at a time: two required pieces
-- a git repository root and a branch -- and one optional linked worktree. A
line without a worktree is a baseline; a line with one is a workline. Rows on
one line stay serial because they share one checkout; lines run beside each
other.

### Worktree

The optional linked git worktree a workline owns: created with `git worktree
add` (or adopted from an existing checkout), on its own branch from the
repository baseline. Its rows write there without a write lock and commit
through Pearl's commit tool. When a workline's committed work settles, the
runner queues a merge row on the baseline of the same repository; the baseline
line's serial queue runs it once the source line is idle. A baseline has no
worktree and runs in the repository checkout itself; it never requests a merge.
A commit either step needs is finished through Pearl's commit tool, which
writes the message through the model when the call omits one, so the
repository's commit-msg hook judges it. Reclaiming a worktree stays conservative.

### Trunk

The launch repository's default baseline: its checkout is the launch directory
on the branch the human has checked out. A default workline is an independent
linked worktree forked from that baseline, and its committed work is merged back
by a row queued on the default baseline through Pearl's commit tool. A
superproject's submodules are not part of trunk: each has its own baseline and
worklines, and merging a submodule workline only touches that submodule's
baseline.

### Thinking

What the model worked out before answering, when the endpoint sends it. Kept in
the log and on the node, folded on screen, never replayed as input.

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

### Tree instructions

The `AGENTS.md` files a tree carries, read from the tree's root down, with a
file nearer the work winning where two disagree. The walk stops at a nested git
checkout: a submodule or linked worktree is a tree of its own. A normal row's
system prompt carries only its own row root's files and skill names, so a
superproject row does not see a submodule's instructions and a submodule row
receives its own.

### Round

One model call and the tools it asked for. A normal row has no
soft/hard nudge or automatic continuation; 1,000 turns is only a runaway safety
ceiling. A oneshot row has no ceiling unless the human typed one and keeps
working inside itself until it submits or reaches its typed rounds, fresh
tokens or spend ceiling. Rounds are the unit the status line, bills and oneshot
ceilings count. A round is recorded the same way on either kind of row: its
note names the call it asked for, its outcome marks the line when the tools did
not do what was asked, and `T` opens the same said/call/result blocks (ADR 235).

### Plan

An optional estimate a row may write: `rounds`, `tokens` and `minutes`. The
harness no longer asks for it, retries an answer without it, or anchors it
against earlier rows. The report still displays one if a provider writes it.

### Cache share

The status row's `cache 93%` is the average cache share of the last minute's
billed requests, across every line the launch runs. The same average drives
the alert: below nine tenths the reading takes the alert style, so the number
and the colour agree and one cold round does not redden a healthy minute. It is
not the launch total in the money's `+` half: a prefix that just stopped being
cached should show up on the next answer instead of dissolving into an old
total. Nothing is printed before a request reports its share, and an empty
minute keeps the last reading rather than zero.

### Rate card

One house's published price for a model: prompt, completion and cached rates,
possibly with conditions such as an hour or a discount (ADR 99). The surface
indexes the cards by house and model, rebuilt when a new card set arrives, and
uses the first match so the old linear lookup order is kept.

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
misreading the line has to prevent. Each bill therefore carries both halves --
`↑0.5k+1.0k` is the part the cache did not serve and the part it served,
summing to the 1.5k prompt it cost, spelled in one unit because they are
compared. A first round whose prompt was all fresh says `↑1.0k+0`; the zero is
kept so every row, the header and a bill have one shape.

### Bill

One round's cost as the log records it, written once the round is over -- after
its tools have run, since the round is not over until they have. The report
itemises the rounds, so a resume reads them from here rather than from a copy
inside every snapshot. The charge and its fresh/cached split are kept apart on
it, because a resumed report has to say `↑0.5k+1.0k` for a round it did not
watch. The time on it is the wait: what the tools took is added to the task's
total, not to the round's bill, because a tool can take minutes and hiding that
in the wait would make the wait a lie.

Before the bill lands, the round still in hand is drawn in the same column as
`round N  in flight ... 12s so far`. That number counts the wait from the
request's start and stops when the row leaves Running (ADR 94). It is a clock,
not a charge: no token figure is printed for a bill the endpoint has not
written.

### Footprint

The resident memory the OS reports for this process, shown as `mem 14M`. The
kernel's figure, not an estimate. What it holds is the list and the request in
flight, never the night behind them: a request reads the conversation it will
send and drops it, a log a night long is streamed rather than read into memory,
and undo is git's rather than a copy of every file in memory. An old
`before-image` or `FileSnapshot` in these pages and the ADRs is history: those
bytes are gone. So the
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

The live reading shared by the runner and the surface: prompt fill, cache share,
first-token wait and decode rate over a sliding minute, plus launch spend and
bills. Each sticky metric picks its aggregate: window fill is the minute's
maximum (the risk is crossing the compression line), while cache, TTFT and
decode show the minute's average; the decode rate is weighted by each round's
run time. TTFT keeps the minute's worst sample for the alert style; the cache
share and the decode rate alert on that same average.

### Settings

The settings in force: model, thinking effort, lane count, keyboard style,
dialect, refusal ladder and the oneshot picker defaults (model together with
its candidate's endpoint, effort, round, fresh-token and spend ceilings). The
oneshot readings are kept apart from the bar's: its effort and the ladder the
page steps belong to the row's own endpoint, so neither moves the other (ADR
249). The context window, compression threshold and
history policy are model facts, not settings; there is no window, compression or
flow knob to set. A handle shared by the surface and the runner, so `:` changes
the live knobs for the next request rather than the next process.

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

A line on a task saying what the environment or harness did to it, rather than
what the model said, and the round it happened in: a write the sandbox refused,
with the words the OS used and the ground writes may land on; or context
compression, with how many messages became one summary and the size before and
after (`26.4k -> 7.1k`). Notices are drawn above the answer and outlive it --
the activity line is replaced when the task ends, a notice is not, because an
answer shaped by one is not the whole record without it.

### Report

What a task produced: its reply, or the reason it failed. Shown in the pane below
the queue for the focused task, tail-first, so the human reads the work while
shaping the next task. A badge says a task settled; the report says what came of
it.

### Surface feed

The last frame the loop drew, with the whole report and list behind it, for
the runner's `surface` tool and the replay stories. A frame that changed
nothing shares the report and list by handle, so publishing it copies only
the frame; an idle screen draws no frames at all until a key or a pending
wake.

### Scope

What discovery may find in the workspace: git's ignored paths and the build
directories are out by default, and the first line of the screen says
`scope+N` once a path has been put back. `X` opens a prompt that puts one path
back, or takes it back out again when the path is prefixed with `-`; the same
handle is read by `search`, by a baseline and by the copy given to a child, so
what is out of reach is also not captured or copied (ADR 59). A path named
explicitly can still be read or edited -- the scope governs finding, not what
a person or the model asked for by name.
