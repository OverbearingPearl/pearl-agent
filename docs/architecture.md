# Architecture

PEARL is a queue-centric agent development environment. The queue is the subject
the human edits; the runner carries each node across the wire; the log
remembers; the tools act inside a sandbox. This page names the units, the layers,
and the mechanisms.

## Design stance

The human's attention has no object while the agent generates; the visible,
editable queue and the report read beside it are both the product. A run proves
the thesis before it proves a crate: a claim that ends at a struct field is a
claim nobody has built.

## Units

| Crate | Layer | Responsibility |
|-------|-------|----------------|
| `pearl-context` | runtime | Context policy: tool-output folding, token meter and cache-fall watch. |
| `pearl-runtime` | runtime | Shared handles, line claims, worker lifecycle and periodic watchers. |
| `pearl-core` | core | The task queue: node data, the state machine, the scheduler. The moat. |
| `pearl-cost` | core | What work took in tokens and time: per-round bills and the running cost. |
| `pearl-gauge` | core | What the window is holding: prompt fill, folds and spend, read by the surface. |
| `pearl-settings` | core | The knobs, the candidate catalog and the dialect ladder: everything the human may set. |
| `pearl-image` | core | Multimodal evidence: a row-held reference and a wire-ready picture part. |
| `pearl-log` | log | Append-only JSONL log; fold as a projection. |
| `pearl-sandbox` | adapters | Per-OS confinement for the shell: policy, spawning, Seatbelt/Landlock/AppContainer, and the refusal vocabulary. |
| `pearl-git` | adapters | Git facts: worktrees, places, ignore rules and commits that hold only a row's paths. |
| `pearl-tools` | adapters | Read, anchored edit, write; the discovery scope, search and confined shell helpers. |
| `pearl-runner` | product | The loop: dispatch, call, drain steering, persist. |
| `pearl-host` | product | The embedding face: open a log, ground it, place one keyed task, run it, return a structured outcome. |
| `pearl-ui` | product | The PEARL product surface: queue list, report, keys, telemetry, snapshots and the live host adapter. A line is a repository root, branch and optional linked worktree; rows are flat. |
| `pearl` | product | The command line: shape a queue, run it, watch it flow. |

The generic terminal UI toolkit lives in the `pearl-tui` repository: `pearl-tui`
holds geometry (`frame`), display fitting (`fit`), markdown marks (`marks`),
styles (`style`), test helpers and the one event-driven host loop (`host`);
`pearl-input` holds draft layout/caret placement and path completion over
`pearl-text` and the editors. Both depend only on `pearl-terminal` and
ratatui/crossterm, never on the queue, prices, balances, tools or sandbox
(ADR 140). The product surface in this workspace is `pearl-ui`, which builds
on both and implements the host trait for PEARL's app.

The policy that folds older tool outputs and watches a row's cache share lives
in `pearl-context`, independent of the log schema and the loop. The shared
handles, line claims and worker loops live in `pearl-runtime`;
`pearl-core` stays a synchronous state machine and reaches the runtime through
two small traits (ADR 119).

The provider workspace is a repository of its own: `pearl-provider` holds the
contract; `pearl-openai-chat-completions`, `pearl-openai-responses`,
`pearl-anthropic-messages`, and `pearl-gemini-generate-content` hold the wires;
and `pearl-protocols` is the selection facade. `stream` is the provider's one
method: it hands deltas to a callback and returns the whole completion. A wire
whose endpoint refuses streaming falls back once to one whole request (Gemini
speaks `generateContent`), reporting no delta, so the completion has the same
shape either way (ADRs 125 and 126, the latter superseding 9 and amending 125).
Business crates depend only on the contract; executables select a protocol
through the facade (ADR 115).

The money workspace is another repository of its own: `pearl-price` prices
model tokens and discounts, `pearl-balance` reports a house/account balance,
and `pearl-money` is the CLI over both. Prices are model facts and balances
are house/account facts; neither belongs to the queue. The clipboard workspace
is also its own repository: `pearl-clipboard` owns the system clipboard and
terminal OSC 52 mechanics and depends on no agent crate. `pearl-gwt` (which
holds `pearl-gwt-macros` beside it), `pearl-text`, `pearl-vim`,
`pearl-emacs`, `pearl-chat` and `pearl-keys-playground` are also repositories
of their own, each editor and story repository carrying the suite in its own
`ci/` subtree. `config/ci.toml` here declares the layers of this repository's
crates only.

### A picture is evidence on the row

A saved picture enters through a pasted path, staged on the draft and bound
to the row only when the draft lands. `pearl-image` owns `ImageRef`, the
reference the row, log and report keep, and `ImagePart`, the bytes a request
carries. The log records references beside the entries that used them; a
fold replaces words and never summarizes pixels. Replay reads the bytes
back, checks the fingerprint and names a missing file in the message. Text
and pictures share labels, so `图1` in the words names one part in the
request. The host tool `look` returns an attached picture as an image part
rather than a path, so a model can ask for pixels it no longer carries.
When no picture is on the row, the host tool `request_image(reason)` stops
the row and asks the human for one; answering that question carries the new
picture into the next request with the reason beside it. A model asks for
evidence; it never captures the screen (ADR 104-107). A person can also put a
picture on the system clipboard and press `C-M-i` in a draft: the surface
asks the OS through an injected probe, stages the bytes, and binds them on
`Enter` exactly as for a pasted path. `C-M-k` takes the last staged picture
back off, leaving the words, and the prompt shows both keys beside the count
while a picture is staged. The clipboard belongs to the surface and the
human's key, never to the runner (ADR 108-109).

One shared system clipboard serves both directions and every keyboard (ADR
110). `pearl-clipboard`, in its own workspace, reads words and pixels and
writes words through an injected implementation; the surface installs the
platform one at launch and a story installs fixed values. Each style's own
paste key reaches it: plain's bracketed paste already carries outside words,
while vim's `p`/`P` (normal and visual) and emacs's `C-y` are met before the
editor sees them -- a picture is staged and the key consumed, words are fed
into the style's own register and the key is allowed through, so `3p` and
`M-y` keep their meaning. A named register is left to vim: it asks for a
place in the editor's store, not for a paste. A yank or an emacs `M-w` copy is
mirrored back out on change, and a mirror rewrites when the clipboard no
longer holds those words, making the register and the system clipboard one
pool (ADR 110, 111, 112). The adapter judges writes by exit status -- a
silent `pbcopy` is still a success -- and accepts PNG, JPEG, WebP and GIF
pictures. The editor crates stay pure text engines with no OS dependency:
each gained a `feed_words` door, and vim also reports a pending named
register so a host does not steal its put. `pearl-keys-playground` installs
the same adapter for words; only PEARL holds image bytes.

## Layers

A `use` may point only downward; `config/ci.toml` declares the order and the
`layer-order` check enforces it.

```mermaid
flowchart TD
    gwt["their own repositories:<br/>pearl-gwt, pearl-gwt-macros"] --> core[core: pearl-core, pearl-cost, pearl-gauge, pearl-settings, pearl-image]
    runtime[runtime: pearl-context, pearl-runtime] --> core
    core --> log[log: pearl-log]
    log --> adapters[adapters: pearl-sandbox, pearl-git, pearl-tools]
    adapters --> product[product: pearl-runner, pearl-ui, pearl]
    editors["their own repositories:<br/>pearl-text, pearl-emacs, pearl-vim"] --> product
    tui["pearl-tui repository:<br/>pearl-tui, pearl-input"] --> product

    provider["pearl-provider<br/>external contract"]
    openai["protocol crates:<br/>chat-completions · responses<br/>anthropic-messages · gemini"]
    protocols["pearl-protocols<br/>external facade"]
    chat["pearl-chat<br/>external CLI"]
    price["pearl-price<br/>external library"]
    balance["pearl-balance<br/>external library"]
    money["pearl-money<br/>external CLI"]
    clipboard["pearl-clipboard<br/>external adapter"]
    core --> provider
    product --> protocols
    product --> price
    product --> balance
    product --> clipboard
    chat --> protocols
    chat --> price
    money --> price
    money --> balance
    protocols --> provider
    protocols --> openai
    openai --> provider
```

## Mechanisms

### Rows are flat, and a line is a repository, branch and optional worktree

The queue is a flat list of rows. There is no hierarchy and no narrowing: a
row is either in the list or gone. What a row belongs to is a **Line**, a
first-class work line with two required pieces of metadata -- a git repository
root and a git branch -- and one optional piece: a linked worktree. Every row
has a line (`Line` is the unit the runner locks: two rows on one line run one
after another, two lines run beside each other). A baseline has no worktree and
runs in its repository's own checkout, committing directly to its branch; a
workline has a worktree, runs there, and merges back into the baseline of the
same repository. The launch directory's repository is the default line: the
default baseline, or a forked default workline. Every other line in a
superproject is a submodule line at any nesting depth, including submodules
whose directories live outside the superproject. A new line is added with its
own worktree and branch. Forking a line with `L` inside the line picker leaves
the picker standing on the new empty line with the focused row still in hand,
so `m` moves that row onto it and `c` copies it there; the line's planned
worktree is created when its first row runs, and a row moved onto the line
keeps that destination through the run and merges back to the same
repository's baseline.

Before a row runs, the runner rebases a workline's worktree onto the
repository's current commit. A workline's committed work is merged back by a
merge row queued on the baseline of the same repository: the request
immediately adds the row there, that baseline's serial queue holds it behind
existing work, and it becomes runnable once the source line is idle. A baseline
never requests or accepts a merge, so editing a submodule baseline commits in
that submodule and never opens a merge row on the superproject's default line.
Neither step invents a commit message in git: a merge commit or a resolved sync
is finished through Pearl's commit tool, which asks the model to write a
meaningful message from the diff and recent history when the call omits one,
and the repository's commit-msg hook judges it. Reclaiming a workline's
worktree stays conservative (ADRs 138, 139, 142).

A row whose text names another line is auto-dispatched. Routing is free in
every direction -- baseline to baseline, superproject to submodule and back,
sibling to sibling, cross-repository, and workline to baseline -- with one
structural restriction: a dispatch never lands on a workline, because a
workline is a private branch a human or a running row owns (ADR 201). A row
that already carries dispatch provenance (`dispatch_group`, `split_from`,
`dispatch_continuation` or a non-empty `dispatch_lineage`) does not route
again, so provenance stops a bounce. Candidate targets are every baseline in
the queue plus repositories discovered under the launch root and the current
line's repository; a candidate is named when the task names its line, its
repository basename or its path. Routing skips the current line, worklines,
lines already in the row's `dispatch_lineage`, and lines already carrying the
same canonical work in the chain. Several named baselines fan out (`split into
N lines: ...`); one named baseline moves the row; naming only its own line
leaves it where it is. The origin checkout's own paths still win over routing
(ADR 195).

A row dispatched from a line (the default baseline, a submodule baseline or a
workline) to one or more baselines records a dispatch batch (`dispatch_group`,
`dispatch_origin` naming the line that dispatched, and the lineage the work
has visited). When every member has settled, that origin line opens one
continuation row that reviews their answers (ADRs 192, 199). The continuation
is one-shot and never auto-routes by title; if its answer ends with a `next`
move, that move opens an ordinary row on the origin line with the chain's
lineage carried forward. A dispatch batch member's own `next` move never opens
the row: the coordinator owns the next move (ADR 189). Rounds can therefore
ping-pong while the model keeps offering new work, started by the line that
dispatched. Nothing stops the chain by counting rounds or tokens: a move that
repeats work already in the chain, or names a line the chain has already
visited, stays an offer or a structural no-op (ADR 201). The continuation's
view carries each batch member's own row, not the history of the line the
member stood on, and its title names the boundary: it commits the pointers on
its own line and does not write inside another line (ADR 194). Merge rows stay
outside this mechanism: a merge is a git operation hosted on the target
baseline, not a model continuation (ADR 167). A oneshot row is a different
promise: it dispatches nothing and opens no row at all, except the merge back
to its baseline (ADR 186).

Below the list is the report of the focused row: its answer, failure reason,
bills, the line it stands on, or — while it runs — the act it is on, or
`no report yet` if it has not started. The loop calls `queue.note(id, act)`
before it asks the model and before each tool call, naming the tool and the
path or command it touches; a note is presentation, so a row that has been
cancelled refuses it and the work goes on. The list takes the rows its tasks
need up to half the surface and the report takes the rest, showing the tail so
the newest line is one in front of the eye. Reading is not a mode you enter —
the queue is what the attention rests on while the agent generates, and the
report is what it reads while shaping the next task.

The wheel is an input like a key, not a second focus. A wheel event carries a
cell but no window, so the view leaves the queue and report rectangles where it
drew them (`App::queue_rect`, `App::report_rect`) and `handle_mouse` sends the
roll to the pane holding the pointer: focus in the queue (`move_focus`), read-back
in the report (`scroll_report`). A single-pane surface routes the whole body to
that pane; a split routes by rectangle and leaves the other pane alone. A click
is not a wheel and moves nothing — there is no click-to-focus. Mouse capture is
enabled with the surface and popped on every way out, including a panic, so a
shell never inherits it.

A key that does not apply is refused by the queue, and the surface shows the
reason on a line above the keys: `pause: this task is done, needs queued or
running`. The message speaks of the state, not the id — the id is a handle
for the program, while the state is what the badge on the screen already says.
A refused move leaves the request exactly as the human typed it. The notice
clears on the next action that works, or on `␛`.

### Thinking is kept, not replayed

An endpoint that thinks sends the thinking beside the answer
(`reasoning_content`). It is recorded in the log under its own role and kept on
the node, and it is excluded from both the next request and the transcript a
fold reads: thinking is not a message the model had, an endpoint that returns it
rejects it as input, and folding it forward would carry the scratch work into
every later context at full price. On the node the thinking accumulates
across rounds, so `T` shows the whole trail rather than only the last round's
thought. On screen it is folded away by default — the answer is what the human
came for — and `T` opens it, dimmer than the answer and labelled, reading
before it. The same key also opens each round's bill underneath its line: the
fresh and cached split, thinking, images, time to first token, decode rate,
duration, house and model, the estimate when there is one, and why a round was
refused. It is one dim line indented under `round N`, wrapped to the width, and
folded away again on the next press. The report's rule names the doors `T`
holds for the row under the cursor: the thinking's lines when the row wrote
any, and the billed rounds whenever it has a bill — `+rounds` while they are
folded away, `rounds open` while they are on the page, so a row that wrote no
thinking still says what the key would open. When a row has both doors they
share one pair of parentheses, `report (thinking open, +rounds)`.

### The log is replayed as the conversation it recorded

Every request is built from the log, so a resumed log is the same
conversation and not a summary of one. That only holds if the log records what
the request carried: an assistant message that asks for tools writes the calls it
asked for, and each tool message writes the id it answers. Without those, a replay
is a conversation with a question left unanswered -- which is exactly what
DeepSeek answered, `messages[84]: missing field 'tool_call_id'`, on a task whose
history held tool calls from an earlier one. Messages written before the ids were
recorded have neither, and they are left out of the replay rather than sent
bare: a tool result that names no call is not a message the model can answer.

The other half of the same rule is a call whose answer is not in the view. A row
the human stops between the call and its result leaves one, and so does a row
whose rounds a handover folded to a line: the call is in the assistant message,
the result is not in what the next request reads. An endpoint refuses that
request whole -- `An assistant message with 'tool_calls' must be followed by tool
messages` -- and the row that pays is one the human had only just typed. So a
call with no answer is dropped from the replay, and the message keeps the words
it said, if it said any (ADR 86). The mirror is the same rule: a result whose
call the view no longer carries is left out too, because a view can begin
mid-round at a fold's boundary. The log keeps the call: what happened is a call
that was never answered, and the human can read it.

### Replay reads the log in one plan

Every request rebuilds its conversation from the task's entries, and the log is
append-only, so the replay is read-only and repeated. It used to make four
passes -- newest system, answered calls, asked calls, then messages -- parsing
each `calls` field twice and cloning text the borrowed path could have read.
Now `ReplayPlan::build` makes one pass: it records the newest `System` sequence,
the answered and asked call ids, and each entry's parsed calls by index. The
message pass then walks the entries once and parses nothing; the borrowed
replay clones only the text that survives into a message, the owned replay moves
it (ADR 143). The filtering rules did not move: reasoning and queue entries are
dropped, an old system entry is dropped, a call with no answer loses the call
but keeps its words, and a result whose call is no longer in the view is left
out.

### A launch begins a conversation

The file is every run in a directory; a request is one conversation. Coming back
to a directory carries on with it, so the default launch writes no mark: the
model reads the messages the last run left off and the human gets their list back.
`--fresh` is the launch that appends the mark, and the view starts after it —
starting over is a thing a person says on purpose, not the shape of a new
window. The file before the mark is kept beside it and named by its absolute
path, so `--log` that file reads the run the fresh launch left behind. A file
named with `--log` is a conversation to carry on; a launch that finds nothing
there says so and points at `--fresh`, because a typo in a path is not a
request for a new conversation. Only the flagless default may open in an empty
directory -- that is how a first run starts. The log keeps every run either
way, which is what makes the file the
record of the directory rather than this process's scratch. A fold and
the cost estimate all read that view, so they are in one conversation
with the request. A log written before the mark existed has none, and is the
conversation it holds (ADR 23).

### Both windows scroll, and the key says which

Each window has a line motion, a page motion and a jump to either end, and one
rule names the target: **the plain key acts on the queue, Alt acts on the
report**. Every style owes all eight, and each answers with the keys its hand
already has. `Home`/`End` and `PgUp`/`PgDn`, `Alt` for the report, belong to the
plain keyboard: those four sit outside the letters, and vim or emacs reaching
for them would be leaving the keys the style lives on. Vim has `gg`/`G` and
`Alt+gg`/`Alt+G`; emacs has `M-/` and `M-\` for the queue -- the two ends of a
file, the way nano spells them -- and `C-M-<`/`C-M->`, or the `M-<`/`M->` a
terminal that cannot send the chord answers to instead, for the report. A name
never means one window on one terminal and the other window on the next. The
plain keyboard also keeps the page and the ends it alone has, so the row it
draws says so; the other two say what they have. The legend names
the keys that are bound, not the ones that would read nicely: vim's page is
bare `f`/`b`, one name per motion, and `C-f`/`C-b` are not bound at all -- two
names for one motion, one of which the row has no room to print, is how a
legend stops being the truth. The far end of the
report is a place only the drawing can measure -- wrapping decides how many lines
there are and the frame decides how tall the pane is -- so the jump asks for the
far end and the view clamps it to the top of the first full screen. Clamped as a
distance from the end of the text instead, the window shrank as it walked back
and finished in blank pages.

A page is the reader's, not the work's. A distance from the end is the right
place for a window that follows the run: the newest line keeps being the newest
line, and a round that lands pushes the words up by one row, which is what a
reader at the bottom asked for. Past the bottom it is the wrong place -- the
window is pinned to the end of a document still being written, so paging back
through a running task moves the words out from under the eye at the speed of
the work. So the distance is carried: `report_seen` remembers how long the
document was when the human last walked back, and the rows they reached stay
the rows in front of them however many rounds land under them. The page also
belongs to the task it was chosen in, and only that task's report has those
rows: when the cursor really lands somewhere else -- a key, or a task settling
and handing the cursor on -- the pane below is a different document and it opens
where a reader starts, at its newest line. A motion key that had nowhere to go
is not a move, and does not cost the reader their place. What every style
shares is only what all three editors really share: the arrows for a line, and
`Alt` for the report. The page and the two ends come from the style's own
letters, because the keys that carry them -- `PgUp`, `Home` -- are the ones a
hand has to leave the letters to reach. Letters belong to the
style that owns them -- `j/k` and `J/K` are vim's, `C-n/p` and `C-v/M-v` are
emacs's -- because a vim letter in a plain legend is a vim key wearing the wrong
clothes. Vim adds `f`/`b` and `C-d`/`C-u` for the queue and `Alt` plus the same
keys for the report; emacs has `C-M-v/C-M-S-v`, which is `scroll-other-window`:
emacs already had the report's page as a command rather than a focus to switch
first, and down is one control byte, so that half of the pair arrives on any
terminal. On a MacBook `PgUp` is `fn+↑`, which is the plain style's honest answer.

What a style can offer is also what the terminal can send, and a legacy
terminal cannot send all of it: `Ctrl` and a letter is one control byte, so
Shift under Control has nowhere to live, and `Alt` and an arrow is an `␛`
followed by a sequence the parser reads as three separate events. `C-M-S-v`,
`C-M-<` and `Alt+Down` therefore do not exist on such a terminal, however the
code is written. So the surface asks before it offers: at startup it sends the
protocol query and a device-attributes query, waits two seconds for the answer,
and pushes the kitty encoding only if the terminal says it speaks it -- a
terminal that says no is left exactly as it was found. The flags are a stack
and are popped on both ways out, the ordinary one and a panicking frame,
because a stack left pushed is a terminal whose next program reads keys it
never asked for.

The answer is not only about encoding: it decides what the legend may name. A
terminal that answered is promised `C-M-v`/`C-M-S-v` and `C-M-<`/`C-M->`; one
that did not is promised `C-M-v`/`M-P` and `M-<`/`M->`, and the help prints
those names instead of the ones a terminal with the encoding would send. Only the report's page and ends move, because only
they needed a modifier a legacy terminal cannot carry; the queue's pairs are the
same everywhere, and `M-P` is the capital letter half of `M-n`/`M-p` -- the
report's line -- which is the rule the style already follows for a page.

Meta is a modifier, not a key. Where the encoding names modifiers, macOS's
Command key arrives as `SUPER` and Option as `ALT`, and the row answers both:
`M-` is the name the legend prints and either key is the one a hand presses.
Nothing in the key table had to learn which terminal it is in -- both bits mean
Meta, and a legacy terminal simply never sends the second one. Answering the
query says what the terminal can send, not what it is set to send: Option still
composes `π` where the terminal has not been told to treat it as a modifier, and
a Command chord the terminal keeps for a paste of its own never becomes a key.
Escape and the letter is Meta in every case.

The help is a table of keys and carries no line about the terminal. What the
terminal can send is never a thing to read there; it is spelled into the name of
a key the human can press, or it is not said at all.

A shifted key is read as the legacy encoding would have sent it. `Shift+/` is
`?` on the wire from a terminal without the encoding and `/` plus Shift from one
with it; the surface rewrites the second spelling into the first at the one
point every key passes through, because the help names keys the way the first
spelling spells them and a key printed in the help has to be a key that can be
pressed. The table holds the letters and the punctuation a US keyboard shifts,
and a key it does not know is left as the terminal spelled it rather than
guessed at -- a layout that reaches `{` by another key sends the symbol itself
and never asks.

A page is the window's own height: each pane hands back the rows it was drawn
with, and the next page key moves by that number. Measured twice -- once by the
layout and once by a count of the furniture in the event loop -- the two
disagreed by the rows the notice and the place took, so a page was not a screen
and every page repeated or skipped a few lines of the one before it. Paging the
queue carries the cursor, because the window follows the cursor -- it can never
end up outside what is on screen.

### Two rows of furniture, one at each edge

The first line leads with the name and carries what the log is and where it
stands: ` 𝗣𝗘𝗔𝗥𝗟⋮ deepseek/deepseek-chat(m|M)⋮ auto(e)⋮
0k/128k ⅞ (w)⋮ plain(\\)⋮ write:~/proj⋮ ttl 4(t)⋮
lanes 2(N)⋮ mem 14M`. The
last line carries the keys, actions before motions. Both rows speak one
punctuation: `⋮ ` (U+22EE, East Asian Neutral, with a trailing space) stands
between fields on either row; `|` inside a key hint or a motion names alternate keys, never a
field; `/` is a path or a group of window names; a space joins parts of one
reading (`0k/128k ⅞`, `bal ¥4.6 297s`). A reading is named by its value, not a
category word -- effort is `auto`, the window is `0k/128k ⅞`, and the keys
beside them say which is which. A key hint keeps its parentheses but no field
does, so a reader never has to guess whether a pair of marks is decoration or
structure. Both rows start one
column in from the edge and leave the last column of the row empty, so they
read as a frame around the work rather than as the terminal's own first and
last line, and an input method's composition has somewhere to land. Everything
between them is the work.

The sandbox is named as a directory, because that is what it is: `write:~/proj`
says where the work is and where writes may land in one item, and a policy that
allows nothing says `read-only` in words. `workspace-write` named a policy and
left the reader to guess which directory it meant. The path is the tree and not
the words the launch was given: a root that arrived as `../elisp` is resolved
once per refresh, so the item names the directory the writes land in rather
than one that means something only in the shell the runner was started from --
and once it is absolute, `~` can shorten it.

`:` keeps its place beside the settings keys: `m`/`e`/`w`/`t`/`N` step a ladder and
`M`/`E`/`W` open it to choose from, and `:` is the way to name a value off it --
another house's model, a window of 90000, or `: lanes 2`.

### No pane focus: every key names its window

There is no notion of which pane is active. The cursor keys always move the
queue, the reading keys always scroll the report, and each window's rule says so
in the style in use (`j|k task⋮ f|b screen` over the queue,
`M-j|M-k line` over the report). Layout is a separate, direct choice --
`1` queue, `2` report, `3` both, printed once in the row because it changes
which windows exist rather than moving either one -- so no keypress has to be
interpreted against a mode the human cannot see. A cycle
(`Tab`, `C-x o`) was tried and removed: it makes the next key's meaning depend on
how many times you pressed the last one.

### One table of keys, one order for help, the row's own order

`VERBS` is the single table: **start** (a add, i first), **look**
(`1|2|3` panes, `d` telemetry, `?` this screen, `v` read, `X` scope and
`T` reason -- everything that reads a line or changes how much of it is drawn;
the style's motions live on the windows themselves), **work** (r rewrite, s steer,
␠ pause, R retry, ! resume, c cancel, and the reading the same key takes on a
settled row -- `c drop`), **record** (f files,
which opens a card read from the queue on every frame so a running row's
paths land as they arrive, and `y copy`), **set** (m/M model, e/E effort, w/W
window, `\\` keyboard, S save, `:`, q quit). The table names the plain key;
`styled_key()` gives vim its own spelling where a bare letter is already a
motion, so files is `F` there and `f|b` still page. `key_groups()` and
`help_groups()` both read it, so the row and `?` are one membership and one set
of words: a key named in one and missing from the other was a bug the two
tables made possible. A row may be help-only -- `v` and `X` carry no words for
the row.

The order is two orders, and the difference is how each is read. Help keeps the
table's, because there a group is a page and pages are found by scrolling to
them. The row has its own (`ROW_GROUPS`: start, work, record, set, look),
because the row is fitted from its end -- `fit` drops whole items from the
right -- so the group that rides last is the group a narrow terminal gives up.
The table's order put `1|2|3 panes` at the front: a key that decides which
windows exist, pressed once a session, outlived `␠ run`, the key a row that has
just landed asks for, on any terminal under a hundred and ten columns. The row
now leads with the keys that make a row work, then the keys that say what it
did, then the knobs, and yields the screen's key first. Only the order moved:
the words are the table's in both places, which is the part that must not drift.

The row is the keyboard of the task in front of the cursor; help is the list of
every key. `pearl_core::Verb` is the table both sides read when they ask whether
a verb applies: the queue builds its refusal's words from it and the row shows a
key only while `Verb::accepts` says the queue would take it, so a key the row
offers and the queue refuses is not a state two tables can drift into. A verb
whose work depends on the state is named for this state -- `s steer` / `s
answer`, `c cancel` / `c drop`, `␠ pause` / `␠ run` -- because the word is what
the human reads to know what the key will do, and a row that says "steer" over a
task that is waiting to be answered is a row that has to be decoded. The order
never changes, so an eye that learned the row keeps its place as the words move.
Help carries every verb with both words, since it is the list a human reads when
the row has already gone quiet.

`c` carries two verbs on a row, and the row and the key read the same question
to choose between them: `c cancel` on a line under way stops whole the way a
task does, and `c drop` on a settled row takes it off the list. Dropping a row
touches no branch and no worktree: the commit stays on the line's branch and
git decides what happens to it. There is no hidden merge and no undo key, so a
key never has to ask whether a place has been touched.

That is the whole rule, and it also decides which keys the row leaves out:
a key that asks for words refuses at the key when the focused task cannot take
them: `s` on a finished task says what the task is instead of opening a line the
queue would empty-handed refuse on Enter, and words already being typed when a
task finishes are kept -- put down, with the refusal on the notice -- because a
sentence typed once should not have to be typed twice. `v` reads a task's
request, the knobs change a number the header already prints beside the key,
and `y` is in the row because it acts on the focused task like every other row
key and its outcome is a line in the notice, not a finger on a dial. A key the
row never prints is one the human meets in help, which is why help carries all
of them even when the header repeats the knob's name: the header answers "what
is it now", help answers "what can I press".

`r` rewrites the objective where it stands, queued or running: the node keeps
its place and its completed work, and a running loop is told to re-plan around
the new objective at its next boundary.

The keys that move a window are written on that window's own rule, right-
aligned: the name of what the window shows stays at the left, and the keys that
move it end the same line. ` ── queue 1-2 of 9 ────  ⇧⇩ task⋮ PgUp|PgDn screen⋮
Home|End ends⋮ Tab view ──`. A short rule and a space open the name; a space
ends it, two cells of air start the hint, and two characters of rule close the
line after it: a hint that runs
into the corner reads as a rule that was severed rather than one that ends. The
gap is two cells and not one because a rule's own glyph bleeds into the cell
beside it in most monospace fonts, so `─ ⇧⇩` is a gap the eye cannot see.

The columns that frame all of this belong to `pearl_tui::frame` (re-exported as
`pearl_ui::frame`), not to the
strings drawn into them (ADR 103). An `Insets` counts four edges clockwise;
a `Region` nests margin, border, padding and content the way Textual does,
with border-box sizing; an `Offset` moves a placed row or a caret without
resizing it. `Surface` is the glass with one column of margin at each side:
air before the words, and an empty last column so nothing arms the terminal's
pending wrap. Every line -- header, rules, queue rows, report, notice,
prompt, and the picker, reader and help screens -- is rendered into a
rectangle the surface gave it. Top and bottom are docked furniture rows,
not air; the queue's cursor is content and keeps the report's left margin.

Three places write keys -- the queue's rule, the report's rule, the bottom row
-- and all three separate them with `·` and `|`, so a key met at the bottom and
the same key met on a rule are punctuated the same way. `·` divides facts; `|`
divides the keys that answer one fact (`PgUp|PgDn` reads one screen up or down,
`a|i` one place after or before), so the punctuation says which keys are
alternatives and which are different jobs. The bar and not the slash, because
the slash is a key of its own -- emacs's `M-/` is the queue's first task -- and a
separator that is also a name cannot be told from it. No space sits inside a
key either: `M-<|M->` is two keys, and `M-< / M->` is a puzzle.

Keys are ASCII and nothing else: a full-width `：` from an input method is not
`:` and is not a key, and the surface neither detects an input method nor
accepts a full-width alias. The spelling used for a count is the same one the
row and help print, so `usage` lines and help lines cannot drift apart.

A key that has a glyph is written as its glyph: `⇧⇩` for the up/down pair,
`⇦⇨` left-then-right, `⏎` for Return, `␠` for the space bar, `⌫` for Backspace,
`␛` for Escape. A name costs six cells where a glyph costs one, and the row is
the scarce line; a glyph also reads the same in both help languages, so
`⇧⇩ one task` needs no translation where `up|down one task` would. The order is
the order an arrow cluster is printed on a keyboard -- up above down, left
beside right -- so a hand that knows the keys finds the glyph where it already
looks. The rule is drawn at every width and
was empty; the row was the scarce one, and it had been spending eighty columns
on two captions that each named a window the eye was already looking at. A rule
too narrow for the whole hint keeps the name and drops the hint -- half a hint
is a key nobody presses -- and `?` still has every list with a sentence per key.
That rule decides what a hint may cost: the emacs report hint names two hands of
chords and, with `C-l` on the end of it, needed eighty-three columns -- so on an
eighty-column terminal the report's rule drew no keys at all, and a reader
without paging keys has a window that appears not to move. `C-l` is in `?` with
its sentence, where the width is the window's, and off the rule, where the width
is the terminal's.
The layout keys do not ride on either rule: they decide which windows exist, so
they belong to the surface, and the surface's own line is the row. A rule that
named them would say a key moves the queue when it moves everything.

`?` is `help_groups()`: the same words in the table's order, and every row
carries its sentence in both languages. The row has room for a name; a name without its meaning is a key
nobody presses. The look group is a line per window rather than a line per
motion kind -- `queue  ⇧⇩ one task⋮ PgUp|PgDn one screen⋮ Home|End the first
task and the last` -- because the keys are what the eye is scanning for, and a
hint per motion made a three-fact list nine lines long. The `look` page is one
card like any other, so the keys no window owns follow those two lines in the
table's order: `1|2|3` panes, which moves the whole surface; `d` telemetry and
`?` this screen, each on a page of its own; `v`, which reads a request in
full; `X` scope; and `T` reason, which lives in the same group because it too
only changes what a row shows. Help is where the hint's short words
get their sentence: the rule says `task`, `screen`, `ends`, and these rows say
which end is which. Keys that belong to one style only
(`C-l`) ride at the end of that style's own window line instead of opening a row
of their own. The emacs `C-x 1|2|3` chord still answers, but it is the row's
`1|2|3` under a habit's spelling, so it is printed nowhere; a key that repeats
what the style's list already says is dropped, so help is the whole list rather
than the row plus notes.

`Tab` translates the screen, and neither language is the other's shadow: the
English is written for someone who has never read this repository, the Chinese
for someone who has never read it in English. A word the project invented --
a line, steer, hold, settle -- is explained where it is used, because a
glossary the reader has to open first is a key they never press. The two
languages are one table, not two: a row
that exists in English and not in Chinese is a key the Chinese reader never
finds, and keeping them side by side is what makes that a compile-shaped
mistake rather than a translation someone forgets. That makes the screen taller
than a terminal, so it scrolls with the same moving keys and says where it is;
the footer names the close key for the style in use (`C-g` in emacs, `⎋`
otherwise), and any other key closes it too.

m, e and w are in help and not in the row: the header prints each reading with
its key beside it, so a knob is learned where its number is, and the row stays
the queue's own verbs. Help has no readings section -- it names the keys and
what they change, never the values, because a second copy of the header is a
second place to look and a third place to disagree. The `?` key is the one row
help cannot hold, because it is the row's way in; the header says how to leave.

While a draft is open the bottom row is the draft. A legend drawn over what
the human is typing is a legend that ate their input -- which is exactly what
happened when the rows were merged, and a story caught it.

### The draft is a buffer, and the two editors edit it

A prompt holds a paragraph, not a line. `⇧⏎` breaks the line where the
terminal can send it apart from `⏎` (`M-⏎` and `C-j` are there for the ones
that cannot), a paste keeps the breaks it arrived with, and the row is drawn
with a real caret the arrows and the editor's own keys move -- not a `_` typed
into the end of the string. The keys inside the draft are the chosen style's:
emacs's `C-a`/`C-e`/`C-f`/`C-b`/`C-n`/`C-p`, `M-f`/`M-b`, `C-k`/`C-u`/`C-y`,
`C-w`/`M-w`, `C-Space` and `C-/`, and vim's Normal and Insert modes with
`h`/`j`/`k`/`l`, `0`/`$`/`w`/`b`, `x`/`dd`/`cc`/`yy`/`p`, `v` and `u`. What
all three share is small on purpose: `⏎` places the task (and brings a
put-down draft back), `Tab` leaves the draft, `Esc` puts it down.

The editors are not the surface's: the buffer and the keys they speak live in
`pearl-text`, and the two styles are `pearl-emacs` and `pearl-vim`, each a
state machine over such a buffer (ADR 27). The surface builds each style's
table, rebinds `⏎` to `Submit` and `⇧⏎` to `Break`, and hands the key over;
the editor returns `Outcome::Host(..)` for the verbs only the form can carry
out. That table is why `⏎` places a task in vim's Normal mode too, where the
editor's own `⏎` would move a line down.

**A table can say what the terminal will not deliver.** `KeyMap::unreachable`
walks the bindings the surface will actually use and reports each one a plain
terminal folds into another key -- `C-j` arriving as `⏎`, `C-h` as `⌫`, a chord
the terminal cannot tell from the same key without `Alt` -- with the reason in
words. Nothing is dropped on the strength of it: the binding stays, because the
terminal behind the terminal may be the one that can send it. What changes is
what the surface promises: the hint names `M-⏎` where `C-j` would arrive as
`⏎`, and the help's draft row ends with the keys this terminal cannot send. A
hint is the only place the fold is invisible otherwise.

**The editor's keys are the editor's document.** `pearl-text`, `pearl-emacs` and
`pearl-vim` each carry a `help()` naming the keys they answer, in the order a
hand meets them. The `?` screen does not repeat them: it names the keys this
surface answers, and a second copy of another crate's table is a copy that goes
stale the moment that table changes -- which is exactly how a human came to ask
whether `C-k` existed at all. `KeyMap::unreachable` still reports what the
terminal folds, so a host that prints an editor row can print it truthfully.

A message names the task it was spoken for, so a row that stays on the list
keeps its messages through every edit (the stamp written when the message was
recorded is only the fallback for a task that has left the list). Joining
refuses one thing: work in flight, whose next round is already being written.

Four rules keep that from overflowing:

- **The draft takes its rows before the panes do.** It cannot be rebuilt; the
  report is already on disk and the queue is written down. It grows one row
  per line, to `clamp(height/3, 1, 8)` and never past what the window can
  spare, then scrolls with the caret.
- **A row is one line tall.** A task holding a paragraph shows its first line,
  `…`, and `(v shows it all)`; the whole of it is behind `v`.
- **`Tab` parks a draft; `Enter` brings it back.** `Tab` takes the keys to the
  queue, where a second `Tab` cycles the queue view, and `Enter` returns to the
  words, so reading the report or changing the view while writing costs one
  keystroke and loses nothing. There is no tabbing between the queue and the
  report: bare keys are the queue's and `Alt` is the report's, and a focus ring
  would make the two rules say different things depending on what had focus.
- **Nothing throws the words away.** `Esc` puts a draft down with the words
  kept, and a second `Esc` drops it; opening a second draft is refused with
  the notice that says where the first one is. A key that means "cancel"
  elsewhere does not delete a paragraph here. A line with no words in it is
  not a draft: opened and left, or written and taken back out letter by
  letter, it closes on that first `Esc` (or `Tab`) and the surface says
  nothing, because there is nothing to keep and nothing to come back to. A
  notice that claims words survived an empty row is a notice that teaches the
  human to stop reading notices. The question a task stopped to ask is the
  exception, because there the line itself is the thing that would be lost.

`y` hands the focused task to the terminal: its words, the notices the
environment left on it, and its answer, without the bills the report adds.
There is no system clipboard a program can write to, so the surface asks over
OSC 52; where the terminal refuses, it writes the text to a file and names the
path in the notice, because a copy that did nothing and said nothing is worse
than no copy at all.

The settings list obeys the same rule from the other side: it owns the screen,
so its own letters are the only keys that reach it, and `a` and `e` drop it
before they open a prompt. A list left standing over a prompt is a list that
swallowed every letter typed next -- `M` then `a` looked like nothing at all.
`d` keeps the list, because dropping rows is one sitting, and draws what it did
on the list's own last line, because a sentence the screen does not own is a
sentence nobody reads.

### A narrow window drops whole items, and says so

A row cut mid-word is worse than a shorter row: `48k/` without its ceiling and
`b b` without its key look like readings and are not. Every row is a list of
whole items in importance order, fitted to the width, ending in `…` when
anything was dropped. A path shortens from the left, because the tail is what
identifies a directory.

Width is measured in columns, not characters: a title in Chinese draws two
cells per character, and a row fitted by counting characters runs past the
glass and is clipped without a mark (ADR 21). The report obeys the same rule:
its answer is wrapped in display columns, and no line leaves `report_lines`
wider than the pane, because the terminal cuts a wide character in half and
from then on the cells on the glass are not the cells the console thinks it
drew.

### The answer is drawn through its own marks

A model answers in markdown, and the report used to print the syntax of it: a
heading arrived as `### 一句话`, a list as dashes in the first column, a code
block as three backticks and a gap under them. The console owns presentation and
the log owns none (ADR 26), so the marks are read once, in
`pearl-tui`'s `crates/pearl-tui/src/marks.rs`, on the way to the glass: the log still holds
the model's answer and only its drawing knows the answer was written in
markdown. A heading is drawn bold and, in the first two levels, underlined with
a rule; bullets and numbers keep a hanging indent so a second row lines up under
the words; inline code is underlined, `**strong**` is the weight and a third
level heading is weight plus italic; a fence
becomes a left edge with its language named; `>` becomes an edge too; a line of
nothing but rule characters is a rule.

### The surface reads an optional next block

A model that has just read the file, the failing test or the diff may end an
answer with a fenced block; the surface offers up to three moves on `M-1`..`M-3`.
The harness does not ask for the block and no correction follows an answer
without one. `pearl_core::next::split` reads the block as text and the report
draws the words without it; taking a move puts its sentence in the draft rather
than sending it. An answer with no block is an ordinary answer.

The block has to open with `left:` and one sentence naming what the message
asked for that the answer did not do, before any of its lines count: a row that
has finished has nothing to write there, so a block padded out to fill its three
lines is not an offer at all. Its lines stay in the answer as words and no key
takes them. A `need:` line says whether the work must continue (`need: yes`, the
default when the line is absent) or the task is delivered and the moves are
optional polish (`need: no`); a `need:` line is never offered as a move, and a
word other than `no`, `false` or `optional` still needs the move (ADR 204).
Each move opens with one of four kinds -- `fix` writes, `check` runs,
`read` looks, `commit` lands -- and the report draws the kind in a column of its
own between the key and the sentence, so three offers that differ only in what
taking one costs say that cost where the human compares them. A move written
without a kind leaves the column blank rather than guessing one; a word before a
colon that is not one of the four is part of the sentence. No two moves in a
block wear the same kind: two `fix:` offers ask the human to choose between two
lines the surface draws alike, and the reading keeps the first move of each kind
and drops the repeats, so the block still offers its other keys (ADR 164). The
rounds' own hard-limit continuation
opens a row only from a block that named its gap. In cautious an ordinary
answer keeps the block as an offer and waits; aggressive opens the next row
from the first move unless it repeats work already in the chain (ADR 201) or
the block says `need: no` (ADR 204), and it still answers the row's own `ask`
and `request_image` calls (ADR 186).
A oneshot row never opens another row:
when its answer still leaves a gap or names a move, the harness appends a
keep-going instruction and asks again inside the same row until the answer has
neither, its typed ceiling is reached, or a provider error fails it. A block
marked `need: no` completes the row and leaves its moves as offers instead of
another turn. The
dispatch continuation takes its named move on the origin line, and a
dispatch batch member's own move is left to the coordinator (ADR 189). A
workline row routes like every other row: every baseline is a target and only
a workline is never one (ADR 201).

### A row is flat, and a line is a repository, branch and optional worktree

The list is flat: no key steps into or out of anything. Every shown line
opens with a selectable group header (`❯ ▾ ⎂ line:name` when the cursor rests
on it, `  ▾ ⎂ line:name` otherwise), including when the queue holds only the
default line, and its task rows hang off it with `↳` in the column the
header's `⎂` holds (`❯   ↳ ● title`, `    ↳ ● title`). The cursor walks
headers and rows alike, so there is no separate "active line": the line under
the cursor -- the line of the row it rests on, or the line whose header it
rests on -- is the line new tasks join, and `l` only jumps the cursor to a
line's header. A row belongs to a fixed **Line**, and the line is the only
work boundary: the runner locks a line while one of its rows runs, so two
rows on one line stay serial while two lines progress together. The report
names the line a row stands on (its repository path, branch, and either its
worktree or `baseline`); the overview strip above the list and every group
header carry the `⎂ name` mark, so the shape of the list does not change when
a second line is forked.

A line without a worktree is a baseline: the runner points the row's tools at
the repository checkout and commits directly on the line's branch, and the line
never requests a merge. A line with a worktree is a workline, created on its
own branch from a base commit (or adopted from an existing checkout). Before a
row runs on a workline, the runner checks that the worktree still exists as a
checkout of that repository on the line's own branch: a vanished registration
is pruned and the worktree rebuilt on its branch, while a path holding anything
else is refused without being deleted and the row fails with the reason. The
runner then rebases the worktree onto the repository's current commit.
Committed work on a workline is merged back by a merge row on the baseline of
the same repository, requested as soon as the line has work to land: the row
waits in that baseline's serial queue behind earlier work and runs when the
source line is idle. A submodule workline's merge is therefore hosted on the
submodule baseline, never on the superproject's default line. Neither step
invents a commit message in git: a non-fast-forward merge is staged with
`MERGE_HEAD` and a conflicted sync is left mid-rebase, each waiting for a
commit row that calls Pearl's commit tool. The tool asks the model to write a
meaningful message from the diff when the call omits one, and the repository's
commit-msg hook judges it. A row commits through Pearl's commit tool in its own
line's checkout; it never commits on its own at row end, and a drop only takes
the row off the list. Cleaning up stays conservative: Pearl reclaims an empty
workline once git proves its branch has landed (an ancestor or an equivalent
patch already in HEAD) and its checkout is clean; the same sweep runs at launch
and while the runner serves, so lines left empty by an earlier run, a merge
outside the runner, or a cancelled last row do not wait for the next launch
(including snapshots from before `owned` existed). A line whose checkout and
branch were both removed outside Pearl retires on the next sweep instead of
lingering forever. A freshly forked line is **planned** until its first row
creates the checkout: the live sweep keeps it so the human can finish typing,
while launch cleanup forgets a plan that survived a restart with no checkout
because no draft survives a restart. A line holding a row and every baseline --
the default baseline and every submodule baseline -- stay, even when empty or
no longer discovered, while empty worklines retire (ADRs 136-139, 142).

### The screen goes where the attention is

Two panes, a rule under each rather than a box around each: the sides of the
screen hold text. The list windows around the cursor and says where the window
sits in the whole (`queue 33-40 of 40`), so a long queue never hides the task
being worked. The overview strip above it names the shown lines (and the rule
adds a line count once more than one exists), and the report names the focused
row's line. The report follows the newest line, and `PgUp`/`PgDn` hold it back
to read; moving the cursor resumes following, because a new task's answer should
not arrive behind a scroll offset from the last one. The cursor is the
attention, so the queue moves it and never the other way round: `a` and `i` put
it on the task they place, a focused task that settles *with an answer* keeps it,
because the moment the answer lands is the moment there is something to read,
and only a row that stopped without one -- a cancel, a failure with no words of
its own -- hands the cursor to the next row that still has work. A human who
walked back to a finished task keeps it there: a walk is not a queue move.
`Tab` cycles the queue through all lines, non-empty lines and lines with a
running row, keeping the default line and the cursor's line pinned; it parks a
focused draft, and `Enter` brings the words back. The list's name
rides in the rule's title (`view:running lines`) and the key that changes it
rides in the rule's hint with the keys that move the queue (`Tab view`): the row
leaves Tab out because it changes the shape of the list rather than the row in
front of the cursor, and the title's dim shimmer is not where a key is learned.
`l` opens the line
picker to move the cursor to a line's header, move (`m`) or copy (`c`) the
focused row.

### A launch reads the tree once

The first frame is the list the human can act on, so everything the list
depends on is resolved before it paints: the launch root, the ignore rules, the
submodule lines and their branches. Those reads used to repeat. The ignore check
started one `git check-ignore` per rule per repository, walked the submodule
tree a second time, and called `discover` for each directory; the line chooser
then asked `worktree::repositories` again, and auto-line provisioning read every
submodule branch through git. A fifteen-submodule superproject spent nearly a
second there before anyone could type.

Now one batched `git check-ignore` per repository answers all Pearl probes at
once, one `worktree::repositories` walk names the root and each nested
submodule, and `worktree::branch_at` reads a checkout's branch from its `HEAD`
before asking git (ADR 174). The ignore rules and checkout validity are still
git's answers; only the number of processes and walks changed.

### The hot path paints cells, not widget trees

A key press redraws the screen, and the draw path used to pass every frame
through ratatui's `Paragraph`, `List` and `Block`, each of which swept its area
with `Buffer::set_style`, allocated lines and segmented spans into graphemes
before writing cells. The hot paths in `view.rs` and `surface.rs` now paint
cells directly through `paint::Paint`, a `Widget` over a closure that receives
the rectangle and the buffer (ADR 146). ASCII spans write one cell per byte;
non-ASCII text still delegates to ratatui's `Span::render` so wide cells keep
the widget's own semantics, and the layout arithmetic the surface depends on --
truncation, alignment, borders and title fitting -- is kept exact. A default
style is not filled, because the buffer is already reset. Overlays keep
`Paragraph`. The snapshot and test path reuses one thread-local
`Terminal<TestBackend>` per size and resets its buffer before each paint, so the
cells read by a story are the cells a fresh terminal would hold.

### A bill is priced once per frame

The spend meter and the money on each row read the same bills, and every draw
used to price them again: the status line cloned the whole gauge ledger, scanned
all 459 cards linearly for each bill, and the report and row caches formatted
money before they could tell the screen had not changed. The surface now walks
the ledger once (`Gauge::for_each_windowed`), prices each selected bill once
under the frame's resolved house and model, and adds it to every window the
bill lands in. A lazy card index maps house and model to the first matching
card and is rebuilt only when the card set changes. The report digest and the
row key fold the card epoch, the resolved house and model, and each bill's own
instant, house and model, so a card refresh, a model switch or a bill whose
price depends on its hour still rebuilds the row, while an unchanged screen
prices nothing (ADR 175). The status line holds its exact spend text for the
current whole second; the next second, a new bill or a card refresh recomputes
it.

### The snapshot reuses its documents and an idle screen parks

The live feed the runner's `surface` tool reads used to copy the whole report
and list on every drawn frame, and `HostAdapter::moving` returned `true`, so
an idle screen woke every 33 ms to redraw an unchanged page and republish the
same 40 KB answer. The feed now holds the frame, report and list as `Arc`
strings: a frame that changed nothing shares the report and list behind it,
and text is materialized only when a task reads a part. Flattening the report
is keyed on the laid-out row `Arc` and the width, and one formatter serves
both `snapshot_text` and the feed (ADR 176).

The loop parks in the terminal reader whenever nothing can change without a
key: `HostAdapter::moving` is a stop, a moving queue, a live flash, an
unsettled bill or an unanswered balance ask. A running row keeps the 33 ms
busy tick, while a flash wakes at each blink edge (three times over its one
second) and a balance answer keeps a one-second wake.
A balance ask records the slot contents and a three-second deadline, so an
answer that lands while idle is painted without a key and a stalled fetch
parks again. The place read still runs off the loop; its result is taken on
the next frame rather than through a throwaway runtime's waker.

### Selection is the terminal's

Pearl takes the mouse only for the wheel. Mouse capture is enabled so a roll
reaches the pane under the pointer; a drag still belongs to the terminal when
its bypass modifier is held (Option on macOS, Shift in most other terminals),
and so do the selection, the scrollback it reaches into, double-click for a
word and the rectangle mode some terminals have. None of those can be
reproduced inside an alternate screen that only knows the rows it drew. A drag
that leaves the window takes the scrollback above it with it -- the build log
and the command that started the run -- because that is what the terminal's
screen holds; the alternative was claiming the left button and reimplementing
selection, which stops at the window's edge and which the terminal still does
better. The terminal's own copy key (`Cmd+C` on macOS, `Ctrl+Shift+C` in most
Linux and Windows terminals) copies that selection, because `y` is Pearl's
copy only while the queue has the keys; an open draft owns the letter.

### History is git's, not a second ledger's

The surface has no undo key. `z` and `Z` were removed with the before-image
ledger and the move-undo stack they drove: a row's work is a git commit on
its line's branch when the model commits through Pearl's commit tool, and
undoing a row or its files is git -- `reset`,
`revert`, `restore` -- on the branch the human is already looking at. Two
histories of the same tree disagreed the moment either one moved, and a second
copy of every written byte on disk was the largest thing the tool owned that
nobody read.

`c` on a finished row only withdraws it from the list: it deletes no branch
and removes no worktree. A workline's committed work is merged back by a row
queued on the baseline of the same repository, and its worktree and branch are
reclaimed only after that merge lands, the line holds no row, and git can prove
the checkout is clean and fully merged. A baseline is never reclaimed. The
model has no `revert` tool and Pearl keeps no before-image ledger: `f` answers
"what did this row touch?" from what the runner read out of git -- the paths
its writes named, the `git status` of its shell commands and the paths its
commits carried.

### A question is news, never a modal

A task that stops to ask does not move the cursor and does not open the input
line. The row carries its question, the notice names the row and the key that
answers it (`s`), and the human answers when they choose to. Before, a question
arriving in the background took the cursor off the row being read and replaced a
half-typed draft; a human who looked away for one second came back to words
they had not typed. The surface keeps a list of declined questions so the same
one is not announced twice.

### A question stops the task and shows on its row

An agent that cannot ask guesses, and guessing is paid for twice: in the money
spent on the wrong work and in the files it writes. So a task may call `ask`
with one question; the row goes to `AwaitingInput`, keeps the question beside
its title, and the runner waits -- not by polling the model, but on the node's
own state. The answer arrives at the keyboard: the line opens itself for the
first waiting task the frame finds (`answer: ` with the question on the notice
line), because a run that stops and says nothing leaves a still screen and no
reason to press `s`; a draft being typed, a request in hand, or a question
already put down keeps the line where it is, and `s` on a waiting row still
opens it. The words are written as the human's next message, and the runner's
wait ends the moment the state is `Running` again. If the human takes the row away, or the
task ends while the question stands, the wait ends with a tool result that says
so instead of hanging: a question nobody can answer is not a reason to spin.

### The list has a journal beside the log

The queue is not a projection of the conversation log any more: it lives in
`pearl-state.jsonl` beside the log (or `<log>.state` for another log name), one
checkpoint plus one small delta per change, compacted when the deltas outgrow
the base (ADR 134). A launch puts the newest state back -- the newest before its
launch mark when the log was started fresh -- with every unfinished task held,
so coming back to a directory shows the work that was left and spends nothing
until the human says which row goes on (ADR 29). A row that was `◌` -- approved
and waiting for the runner -- when the process ended is marked as held by the
restore itself, so the list can tell "the human wrote it and has not said go"
from "it was going and the restart stopped it". `!` is that saying: it lets
every paused row, every waiting question and every row the restore held go
back into line, while the held `⋄` rows the human wrote and has not started
stay held. A paused row goes back
with its frame; a row left waiting on a question from the process that ended
goes back with the answer the human already gave still on it. The surface names
how many rows it let go, and the runner -- not the key -- starts the round.
No request ever reads state entries, so the list costs the model nothing.

The state carries the list and not the transcript: a row's answer, its thinking
and its rounds are the entries written when they happened, and a resume reads
them back from there, stamped with the task that spoke them (ADR 33). The watcher samples the queue's write revision instead of serializing
the whole queue every tick, and writes only the nodes and top-level fields that
moved. A workspace written by an older version still restores from the newest
queue snapshot in its log; the journal is read first, and the log is the
fallback. The `pearl-log.jsonl` a long night used to grow -- hundreds of
megabytes of full list snapshots -- now carries only the conversation.

Large conversation logs keep their line index on disk beside the log
(`pearl-log.jsonl.idx`): offsets, role, sequence and task for every
record, plus the launch mark. A fresh process loads the index, checks that it
still names the same file at no greater length, and walks only the bytes
appended since it was saved; the tail since the last save is at most a quarter
of a megabyte. A log rewritten shorter, a different inode, or a changed file of
the same length discards the index and rebuilds it.

A log too small for an index to pay for itself is read from the start in one
pass instead: a launch clears the records in hand, the folds met along the way
are collected, and their ranges are applied when the walk ends (ADR 150).

One window per directory is what makes that safe. The log file carries a
claim beside it (`pearl-log.lock`), taken exclusively when the log opens and
released when the last handle closes; a second window is told the directory is
taken and which file to remove if it is not. A claim whose process is gone --
a window closed by its terminal manager, a process killed -- is cleared on the
next open, because a lock that outlives its holder makes one crash into a
directory nobody can open again. Without the claim a default launch
would let two processes restore the same list and run the same tasks twice,
paying twice.

A line an interrupted append left behind is put right when the log opens, and
only what the file's own invariant decides: a record whose newline never landed
is kept by writing it, half a record is dropped because it was never one, and a
tail that is neither is reported rather than guessed at (ADR 46).

### A packed entry is stored only when it is shorter

An entry's large text is stored as `z1:` plus the base64 of a gzip stream. The
packer used to keep that form whenever the *deflate stream* was shorter than
the plain text, but base64 grows four bytes for every three and the marker adds
three more, so a deflate stream can be shorter and the stored envelope still
longer. `pack` now builds the whole envelope and keeps it only when the stored
form is shorter than the plain text; `unpack` treats a missing marker as plain
and a corrupt envelope as the original, so both forms read the same (ADR 144).
The log is never rewritten on read. `pearl compact` repacks an existing file,
so a log written before the guard can still shrink.

### The window is visible while it fills

A fold that happens silently is indistinguishable from a model that forgot. The
runner reports each request's billed prompt tokens, how much of it the endpoint
served from cache, and each fold into a `Gauge` handle; the surface reads the
same handle, so the status row shows the fill against the configured window,
the latest round's cache share, and how many times history has folded. The
reading is the provider's own token count, not an estimate.

The fold count is the focused line's own, not the directory's. A fold is one
task's log written down, so a count of every fold in the launch, printed beside
the row under the cursor, said "this row folded" about a row that had not and
said nothing about which row gave its history up. `folded 1x` therefore appears
only while the cursor is on a task whose own history folded; a row that never
folded shows no count at all -- the row says nothing
rather than a total that belongs to no line on the screen. The count is also only
what this launch saw: it is not rebuilt from the log on resume, and the
per-task notice is what survives a quit.

The status row answers "how full", and the report answers "what happened to this
task". So a fold also leaves a line on the task it folded for: `noted` sits
above the answer with `19:03 round 3: history: folded 2 rounds into a page,
26.4k -> 7.1k, to fit the window` -- once per page, with the hour it happened
at, the round it happened in and the size before and after, because a count
alone says how often the row folded and never what it bought, a line read
under a dozen bills has to say which one it belongs to, and a row read back
after a resume spans hours whose notices the round alone cannot date. The line
is the task's; a human reading a report after the work stopped can see why the
answer quotes its last round and not its first. It outlives the activity note,
which the answer replaces -- an answer shaped by a fold is not the whole record
without it.

A fold stands in for rounds, not for the human. What they said -- the request, a
direction sent while the row worked, an answer to a question the loop put to
them -- comes back with the page and after it, in the order they said it,
while the rounds it covers stay folded. The two are measured apart: the fill and
the fold decision count the view, and the human's turns go on the wire on top of
it, so a row whose human spoke often does not buy its page twice. A number is
not an answer without the list it counts: on this repository's own log a row
spent fifty rounds re-deriving a codepoint because the round that offered
seventeen glyphs had been folded away and all the request still held was "the
human said 17".

An answer carries the question it answers. When the loop stops to ask, the
human's turn is written as their words and, under them, the question -- so a
fold that takes the round which offered the list leaves the answer standing:
`2` beside the four glyphs it counts, not `2` alone. The question is quoted into
the human's own turn because that turn is the part a fold keeps, and because an
answer nobody can read as an answer is one the loop has to re-derive from the
workspace, which on the same log cost fifty rounds.

A fold says what the window did to the task; the spend notice says what the task
did to the window. A row whose rounds have billed a whole window upstream
without settling carries `spend: 2 rounds have billed 1.2k up, 600 of it new --
the rest was this conversation re-sent every round` -- once per window crossing,
not once per round, because a row in its fortieth round does not need the same
sentence forty times, and never on a stretch's first round, because a row the
human resumed was born billed and the notice it earned before is still on the
row. The total is the provider's own count across the row's rounds, and most
of it is the conversation carried into every request rather than the row's own
appetite -- the notice names both numbers, because a total that read as the
row's own spend would read as a lie to anyone who checked, and a total that
read as work done would read as a result. `600 of it new` is the sum of the
fresh half each round's bill carries (`Bill::added`), the part the endpoint's
cache did not serve -- the only part of the number the row paid full price
for; on this repository's own log a row that stopped at 605.0k had sent 33.9k
fresh, and the human reading that line was the one who worked it out by hand.
The notice reports the two numbers and stops there: what to do about a long
row is the human's call, and the help page carries the keys that make a new
line.

One price arrives without the row asking for it. A page written by the row
moves the head of the conversation, and a cache is a promise about prefixes,
so the request after it is billed whole -- the row's own write, on the row's
own bill, which the spend notice already counts as new. What the report adds
is the fall: a row that rode its cache for rounds and then sees the share
served from cache fall off a cliff, on a conversation that only grew, carries
`cache: 10% of 5.0k was served from cache -- the rest was full price; the
prefix was rewritten or the endpoint's cache let it go`: a pause long enough
to outlive the cache, a knob changed mid-row, a cache evicted under load. The
bill always carried the price; what it never carried was the fall, which is
the part a person can act on. The notice does not fire on a round that had no
cache to lose -- a task's first request is billed whole by design, and so is
the round after a fold of either kind and the retry after a refused request
trimmed to the fold point, because each of them rewrote the head of the conversation:
the first reading of the new shape is the baseline the rounds after it are
compared against, and a notice that names a designed cost twice is a notice
that teaches the human to stop reading notices.

### A row says what it changed

A row's answer is words and the tree is the fact, so a settled row carries the
paths it wrote and the count is how many there were. The report draws both
above the answer -- `nothing in the tree changed`, `one path changed: made.txt`,
`3 paths changed: a.rs, b.rs, c.rs` -- because `Done` is a state and a person
needs to read what the answer changed, not take its word for it. The names come
from git as the row goes -- each write names its path, a shell command asks
`git status`, and a commit carries its own paths -- and belong to the row's
task, never to the whole tree: two work lines can write at once without one
row claiming the other's files. When the row's last write was its own commit,
settling trusts the paths that commit landed and asks git no further status
question; a write or shell command after the commit withdraws that trust and
gives the check back to git (ADR 151). The same paths feed `f`. A row restored
from an older log keeps its count and has no names; the count still reads true.
A row that promised more rounds than it spent adds its two numbers to that line --
`nothing in the tree changed; promised ~3 rounds, spent 1` -- because a row that
announced work and a row that answered a question both end this way, and the
price is the one thing on the screen that tells them apart.

The names are bounded, because a command that builds a tree moves hundreds of
paths: the report prints five and counts the rest -- `12 paths changed: f01.txt,
f02.txt, f03.txt, f04.txt, f05.txt, and 7 more`. A name moves whole to the next
line rather than being split by the width, since `f10.txt` broken after the `f`
reads as two paths and sends a person looking for a file that is not there.

While the number is still zero the round is told so in its own words, in the
row's facts (`### A row's facts are rebuilt, not folded` below). The loop does
not refuse the answer that follows, since it cannot read words and tell a
finished job from a cheerful one, and a row that only had to read changed
nothing on purpose. On the log this was read from, a row ran 135 rounds and
2.8M tokens with the file it was asked about untouched, and the screen said
`Done`.

### The prompt is short, and the prefix is stable

The harness sends one short runtime statement: what the loop is, where the
work stands, what the policy allows, the project's own conventions
(the `AGENTS.md` words under the root and pearl's user-level file), the
reusable task procedures on offer (`.agents/skills/*/SKILL.md` and pearl's
home, named by description while their bodies wait for the `skill` tool),
and how an answer ends: a reply that calls no tool, written in the language
the human wrote in, with code, paths, tool arguments and the words a reader
matches (`left:`, the four kinds, the fence tags) left as they are, and kept
to a few sentences -- what is now true and what the human does next, since
the rounds are already on the surface -- and, when the row is unfinished, that
the last thing in the answer is the `next` block, since prose after it means
the answer is talking about moves and no key is offered (ADR 182). The rule is
written as a rule and not
as a citation: a tree wanting a standard's full vocabulary
(ASD-STE100 and the like) carries it in its own `AGENTS.md`.
It asks for the `plan` and `next` blocks as report shapes,
not as a reading strategy or a workflow; the model decides how to read and
reason. The statement carries only the launch tree's instructions: the walk
stops at a nested git checkout, so sibling repositories' `AGENTS.md` files stay
out of the prefix every superproject row pays. A row that works in a different
tree receives that tree's own instructions and skill names once as a `Note`
after its request; the note replays as a user turn, folds away with the row's
interior, and never rewrites the shared System prefix. A fold stands in for
rounds, never for the system statement: the runtime rules stay on the wire.

Each request ends with a single ephemeral status line,
`[harness] turn 3/32 | context 8.2k / 48k fold | spent 12.4k up (94% cached)
340 down, 8.1s | cwd /path/to/line-worktree`, and near the fold point that line
says a `carry` page may be written. The `cwd` is the row's own worktree:
the system statement names the launch root, which is not where a line's
commands run, and without the path the model spent a round asking `pwd` and
then prefixed every shell call with a `cd` it had to reconstruct. The status
line is not stored, so the next request shares every stored message before it
and pays only for the new tail; the path rides that tail because it must be
repeated for every round the model has not seen it. Once a task has folded the
same line names the `read {"seq": N}` door, because a stub's `[seq N]` alone
left the model re-running the command that produced it (ADR 162).

Tool results are bounded once, at the edge of the wire, by
`pearl_context::truncate_output`: the middle of a result over 8,000 characters
is removed and the head and tail remain. The same result therefore projects to
the same bytes on every replay, the log still keeps the whole text, and no
round rewrites an older output to move a fold line. A request that carries the
whole conversation is exactly the previous prefix plus appended messages and
the status line; that is what the provider's prefix cache matches.

### A finished row is a line

The window fold fires when the window is nearly full, which is late: a row's
rounds are read once and then carried by every request of every row after it.
So a row folds when it settles, and not when the window notices (ADR 56). What
is left is the request, the last word, and a count --
`[folded: 12 rounds, 31 tool calls, 214k bytes of output] this task's working,
kept in the log` -- because a finished row is a question and an answer to
whoever reads the conversation next, and the rounds between them were the way
there. The last word is the answer for a row that answered, and the note saying
it was stopped for a row that was not, so a stopped row does not keep the rounds
it happened to be in.

The fold line is also the node's handover, rebuilt deterministically when the
row settles: the changed paths (three named, the rest counted), the commits it
landed, promised versus spent, and -- for an answer -- the last line it
established plus the `left:` gap and first move from its `next` block (ADR 172).
The parts are clipped on character boundaries and stay on one line, so the next
row sees the conclusion and the open move without re-reading the rounds. A node
from an older log without paths or a result carries fewer fields and still
reads; a failed or cancelled row carries its stop reason and no claimed result.

The floor is the window fold's own: below it the row is cheaper to carry than to
count. A row still in hand is left whole, since its rounds are what it is about
to answer from, and a row the human holds or that ran out of rounds is waiting
for an answer that is still unwritten.

### A refusal moves the fold point

The point in force is the fixed three-eighths share of the window (ADR 147),
and the window is the human's to set for a model that cannot be asked how much
it takes without spending a request on the question. So a window set too large
is not a preference the loop can honour: it is a request that comes back
refused, after the whole prompt has been paid for and none of it answered --
and a row that then folds and asks again pays for the first prompt twice.

A refusal for length is therefore kept. It is the only reading of the endpoint's
real window that is not a guess, so the fold point moves to half of it for
the
rest of the run (ADR 57), and the retry is drawn under it: half, because the
estimate that let the request out in the first place is the same estimate, and
it must not be trusted to land just under the edge. The task says so once, on
the row that met it -- `window: the endpoint would not take 105.8k -- folding at
52.9k from here` -- because a number the human set is now not the number in
force, and the difference is theirs to fix.

A page covers from the first entry to a boundary the loop computes, not to the
watermark: every tool output named by the live `ttl` knob (four by default)
stays readable, backed up so an exchange -- a question and its answer, a call
and its results -- is whole on one side of the cut. Nothing else is drawn from
the fold point, and there is no second token budget for the tail: a smaller
window makes a tighter page, not a page that reclaims nothing. A tail that would
be the whole view is the other end of the same rule: the page would replace
nothing, so it is not taken, and the round that wrote it is told so in the next
request's facts instead of settling as an answer that says nothing else. The
same refusal is weighed: a page that costs more tokens than the rounds it would
replace buys no room, so taking it would leave a request larger than the one
before with the history already gone.

### The ground is named on its own row

The knobs and the bill share a row; the ground gets one of its own:
`~/Projects/rust/pearl  git:main*8  sandbox:workspace-write`. Three facts whose
absence is noticed only after the files have changed -- which directory the
writes land in, what the sandbox allows there, which branch a commit would join.

The branch is read from `.git/HEAD` (following a `.git` file into a worktree),
because a subprocess per frame is a cost rather than a reading; the dirty count
asks `git status --porcelain` at most every two seconds and counts untracked
files, since a file the agent created is a change to the tree. An unasked count
shows `*?`, never a clean tree. The first line also carries `scope+N` when a
person has widened discovery with `X`, and falls back to zero when a leading
`-` takes the path back out: the count is the one they changed, so a key that
lets the agent find more is visible to anyone reading the screen.
`RUNNER_POLICY` is declared once in the binary
crate and used by both the runner and the surface, so the row names the
confinement actually in force rather than a second opinion about it.

### One bill, three readings

`Cost` is tokens up, tokens down, elapsed milliseconds and a round count, from
the provider's own usage and the clock around the request. The same ledger is
read at three scopes, so the readings add up instead of being three opinions:

- a **round** is itemised in the report, and the line names the round's work
  beside its bill (`round 2  read crates/x.rs  ↑1.2k+0 ↓340 0.4s`): every call it
  made, each with the argument that says what it was for, or `answer` when it
  was the last one. A round that asked for two tools said `read, bash`, which
  is a list of names and not an account of the round -- two reads and one read
  are different rounds with the same word, and the path is the only thing that
  says what was looked at. Past two calls the note counts its tail (`+2`)
  rather than running off the edge of the pane. A bill with no subject says a
  round was expensive and not what it bought, so the work comes first and the
  numbers follow it;
- a **task** carries its total on its queue row: every row pays for its own
  rounds;
- the **directory** total sits on the status line.

A count climbs the units and stops at `m`: `900`, `12.4k`, `1.5m`. `1456.7k` is
a million spelled the long way, and one decimal of a thousand that rounds to
`1000.0k` is promoted rather than printed. A reference implementation would
climb on to `b` and `t`; a night of work does not reach them, and a unit that
can never appear is a branch no story can fail.

The `↑` is the prompt, always told as its two halves: `↑6.8k+77.8k` is what
was sent new and what came back without being sent. The total on its own hides
the number that decides the bill -- the tenth round of a task is cheap or dear
depending on how much of it was already known, and `↑84.6k` looks the same
either way. Both halves are spelled in one unit, because two units in one
number is a division the eye does before it can compare; `↓` and the time are
separate readings and keep their own. The shape does not change with the
reading: a request the cache did not serve says its second half as `0`
(`↑84.6k+0`), and a prompt the cache served whole says `↑0+84.6k`. A row, the
header and a bill are read side by side, and a zero that is dropped is a shape
the eye has to identify before it can compare.

An empty cost is not rendered. `↑0 ↓0 0.0s` on a task that has not run is a
claim, not a reading.

A lifetime total answers no question a person can act on. Each round's bill
carries the instant the endpoint answered and the house that billed it. The
meter folds those bills into `5m`, `1h` and `1d` windows on the same row as
the total; two amounts did not earn a whole line of the work. The token split
stays as the total; the meter would only repeat it, so the meter speaks money
alone: `1h/1d≈¥0.0042`, tight against the sign and without a second line.
A window earns a reading only when a card can price it or the endpoint
reported money; a narrow window drops the meter before it drops a key or the
ground. A stamped bill from an earlier launch joins the windows; an older
bill with no stamp stays a fact nobody can place in time (ADR 98, ADR 99).

Each bill is priced where it happened, not where the eye happens to be. A
charge carries its own house, the model that answered it and a millisecond
stamp; the model is captured when the request goes out, before any row change.
The meter reads each bill's rate with that card and that stamp, so a peak-hour
request keeps its peak price even when the window is drawn after the peak, and
an old bill is neither repriced into another house's currency nor into another
model's rate because the selected row moved. A bill with no house or model is
taken as this row's values, so a charge written before attribution still
prices; a bill from another house waits for its own row. (ADR 101).

The balance on the first row is a different reading. It belongs to the
selected row's house, not to a model id, and only the five houses publishing
a balance endpoint show one. It is fetched off the loop into a mailbox the
surface reads while drawing. The time beside it is a countdown to the next
refresh, not an age: `bal …` waits, `bal ?` never answered, `bal ¥4.6 297s`
has nearly five minutes left, and `bal ~¥4.6 due` is a known value whose
refresh is overdue. A five-minute TTL from the last successful answer and `B`
for an explicit refresh are the only reasons to ask again; changing the
selected house asks once with that house's key and drops the old reading,
while changing model inside it does not. A fresh answer is stamped with its
own instant, so a refresh starts the countdown again; a failed one keeps the
last success's stamp, so the countdown reaches `due` in view. One request per
target is in flight, and a late answer from a target that has changed is
dropped. No currency conversion.

A price belongs to the house that sends the bill, and to the model that
answered it -- never to a model name alone. A card carries its house; the
snapshot is read into the surface as a set. At draw time each bill picks a card
with the house and model it recorded when the request went out, so `m` and `M`
change the card for *new* work without repricing work already billed. A model
named `deepseek-flash` is priced in CNY from DeepSeek's own page when the bill
came from `api.deepseek.com`, and in USD from OpenRouter only when the bill
came from OpenRouter. A house or model with no card leaves the meter silent
rather than borrowing one. DeepSeek's peak hours are read in Beijing time
(UTC+8) with a weekday mask;
Chinese public holidays are the one condition an estimate cannot evaluate and
are named as such (ADR 99, ADR 101).

Money the endpoint reported with the answer is different from a card's
arithmetic: `usage.cost` becomes a bare `$0.00012` and needs no card, while a
rate card's estimate carries `≈`. Both write the currency as one glyph: `¥`
for yuan, `$` for dollars; credits, which have no currency, are written bare.
Both use two significant figures: `4.57` reads `4.6`, `0.006962` reads
`0.0070`, and a small bill never rounds to zero. A window sums actuals only
when every bill in it reported one; otherwise the estimate takes over.
Neither crosses houses or currencies (ADR 98, ADR 99).

The snapshot is not fetched on a timer. Refreshing it is the explicit
`pearl price --allow-network` command, because a launch must be able to draw
without a network (ADR 87, ADR 99). Night and peak discounts do not depend on
how often that command runs: they are conditions stored *inside* the card,
and `rate_at` evaluates them against the clock of each draw. A card captured
at noon still prices a 10pm request at the vendor's night rate. What a
refresh buys is a *new set of rates and rules* after the vendor changes its
page -- not a fresher reading of a rule already held (ADR 99).

### Money is an adapter, not the queue

Balances and rate cards are facts about a house: a balance URL may live on a
different host from the chat endpoint, and a price carries conditions that
change with the hour. Neither is part of the queue's state machine, so
`pearl-price` and `pearl-balance` hold them in the separate money workspace.
They depend on no agent crate; the queue knows nothing about money. A dialect
is a knob the human may set, so it lives in `pearl-settings` with the rest of them
(ADR 100).

### The footprint is the kernel's figure

`mem 14M` on the status line is resident memory read from the OS each frame:
`/proc/self/status` on Linux, `MACH_TASK_BASIC_INFO` on macOS,
`GetProcessMemoryInfo` on Windows. No estimate stands in for a number the kernel
already has, and no dependency is taken for one reading. macOS needs
`MACH_TASK_BASIC_INFO` rather than `TASK_BASIC_INFO_64`: the latter answers with
the 32-bit layout and a success code, so every field after the first is garbage
while the call looks like it worked.

### The key is resolved at use, and it can name its house

Two sources, in order: the environment variable of the house the endpoint
belongs to (`DEEPSEEK_API_KEY`, `OPENAI_API_KEY`, derived from the host), then an
authinfo line whose `machine` matches that host -- `~/.authinfo`, or
`~/.authinfo.gpg` decrypted by the user's own `gpg --quiet --batch --decrypt`
when only the encrypted form exists (ADR 20). A `.gpg` file that cannot be
decrypted -- gpg missing, a refusal, a pinentry the ten-second wait cuts off --
is no key, never a fallback to reading the bytes as text, and the decrypted
text is parsed and never logged. The environment wins
because a key set for this run is a deliberate override of a file that serves
every tool on the machine (ADR 17). Nothing is stored, and nothing is read
early: `Houses` is the provider the loop holds, and it asks where the request is
going and who is paying each time it makes one. A client built at launch could
not follow a model chosen at the keyboard -- it would send the new model's name
to the old model's server. No other house's key is borrowed: a wrong key is
worse than no key, because it is sent.

No key is a valid answer. A local server that wants none is asked with no
Authorization header at all, and the surface starts either way -- refusing to
run until a key appears would make every local endpoint second-class.

An authinfo line names the machine, so it can also name the house, and the
status line says `deepseek/deepseek-chat` rather than a bare model. A known
house seeds the candidate list with the models it serves; an unknown one seeds
nothing, because guessing a name for someone's local endpoint replaces a
working choice with a broken one. Either way the list is the human's to edit.

`M` opens the rows however many there are: arrows move, `RET` chooses, and
`a`, `e` and `d` add, edit and drop from where the rows already are -- `e` opens
the prompt carrying the row as it stands, so editing starts from the row rather
than from a blank line and a grammar to remember. A row whose key cannot be
found says `no key`; it is still choosable, because a local endpoint needs
none, but it must not look like one that can be paid for. The header names the
house of the chosen candidate, not the house of the launch credential.

### Three keyboards, one product

Motion is a style; action is the product. `\` cycles plain, vim and emacs, and
only motion changes: `a`, `i`, `s`, `n`, `t`, `r`, `/`, `T`, `m`, `e`, `w`,
`S`, space and `:` mean the same thing in all three, so learning a second style
is learning four keys rather than a second tool.

- **plain**: arrows move, Alt+Up/Down read back,
  `PgUp`/`PgDn` and `Home`/`End` reach a screen and an end. Those two keys are
  fn-combinations on a MacBook, which is exactly why the other two styles never
  ask for them: the plain keyboard is the one that has a page key on it.
- **vim**: `j`/`k`, `f`/`b` and `C-d`/`C-u` to read,
  `gg`/`G` for the ends. `h` is not bound in the list, so pausing is `space` in
  every style: a key that moves in one keyboard and pauses in another is the one
  collision the table cannot absorb.
- **emacs**: `C-n`/`C-p`, `M-v`/`C-v` to read, `M-/`/`M-\` for the queue's
  ends and `M-<`/`M->` for the report's,
  `C-x o` for the other window, `C-l` recentre, and `C-g` quits whatever is
  pending -- inside a draft it puts the words down, as `Esc` does.

The hints on the two rules are written from the style, because a style whose
keys are not on screen is a style nobody can use.

**A paste is text, not keystrokes.** The terminal is asked for bracketed
paste, and the text arrives as one event, with the breaks it was written with:
a draft holds a paragraph, and a tab becomes one space because there is no
column in a line for it to mean anything. Read as keys instead, a pasted
paragraph is a Return per line: the first line places a task, the rest of the
paragraph is read as commands, and the surface ends up several prompts deep
with tasks nobody wrote. With no prompt open a
paste is the answer to nothing, so it places nothing.

**A chord is not a letter.** The action table is bare keys, and a terminal that
speaks the kitty encoding sends `C-M-v` as one event carrying `Char('v')`. Read
as the letter it looks like, that event opened the request screen, and through
`\` it changed the keyboard itself, after which every keystroke went into a
prompt nobody had asked for. So the action table answers nothing while Control
or Alt is held -- `C-c` is the one chord the surface answers, and it is answered
before any mode is consulted; inside a draft it puts the words down rather than
deleting them, because a paragraph is not something a stray chord gets to
throw away, and with nothing open it asks to leave: an idle surface quits at
once, while a running row starts a graceful stop that halts new dispatch and
lets the row in flight settle before exiting; a second `q` or `C-c` leaves at
once, and the queue snapshot is written before the terminal is handed back, so
no edit or pending merge row is lost and the next launch recovers it. The
same door answers `q`, and a prompt takes text only while neither is held. `C-M-v` in the emacs keyboard still pages the
report: motion is asked first, and it is the layer that names its own chords.

### The status bar is the control panel

Every reading that has a key names it beside itself:
`deepseek-reasoner(m|M)⋮ low(e)⋮ 48k/128k ⅜ (w)⋮ folded 1x`, and the
money closes the
row in `↑601.2k+540.0k ↓17.7k 2m30s`, spelled exactly as a task's row spells
it: the prompt split into what was new and what the cache handed back, then
completion and time. The latest round's cache share sits with the spend
readings as `cache 93%`: the share of the latest billed request's prompt the
endpoint served from cache, across every line the launch runs -- the same
request whose fill the window shows. It is not the launch total in the money's
`+` half, so a prefix that just stopped being cached is seen on the next answer
instead of dissolving into an old average. Below nine tenths the reading takes
`!` and its percentage alone takes `alert` (`cache !87%` before styling); it
says nothing until a request reports its share, because an unknown rate is not
a zero rate. The money closes the row and does not yield to a long path -- the ground is fitted
from the left, and everything after it used to fall off the end with it -- but
it does yield to the names: a row with no room for both keeps the window and the way
out of a mode, gives up the bill's time before the bill, and the bill before
either name. The window is stated as what it is: `48k/128k` is how full the page
is against the ceiling `w` and `W` change, and the share is where history folds
against that ceiling -- a fixed three eighths of it, spelled as the fraction it
is. Told as `48k→96k` the row read as two ceilings and left the key that moves
one of them pointing at a number it does not move; a person reading `128k`
beside `w/W` knows which number the key is for. The share is a fraction rather
than a percentage because `⅜` is the exact invariant; `38%` would name a
rounded number nobody set -- and because a glyph costs two columns where a
percentage costs six on a row with none to spare.

One rule for all three settings: the lowercase letter steps to the next value,
the uppercase letter opens the values to choose between. No count
decides which one a press means -- a rule that changes with the length of a
list is a rule the human has to test before every press. `:` still takes a
typed line for a value off a ladder. The window ladder runs 16k, 32k, 64k, 128k, 200k, 256k, 400k, 1M: it
names the windows models actually have rather than stopping at the smallest
house's, and a fold threshold is a share of whichever one is chosen. `S` keeps every knob at once, in `~/.pearl/config` (or `PEARL_CONFIG`),
written in the same lines the `:` prompt takes -- a second grammar for the same
knobs is how a file and a prompt disagree.

The legend never asks the queue the same question once per key:
`App::key_facts` takes the focused row's state and held flag and whether any
stopped row can resume under one read, and each label is decided from those
facts through `Verb::accepts`, the same table the queue uses to allow the move.
The report's thinking count and the pane line count likewise come from one
borrowed read (`with_focused_task`, `ViewRows::line_count`) rather than a
snapshot cloned per row.

### Configuration is a live edit

`Settings` is a handle like the queue: the surface and the runner hold the
same one. `:` opens a line and `model`, `effort`, `window`,
`keys`, `dialect`, `refused` or `tests` changes it; the next request reads the
new values, so nothing is restarted and no file is edited. The models to choose between are the human's list, not a
table in the code: `models` numbers it, `add <endpoint> <model>` appends a row,
`edit <n> <endpoint> <model>` rewrites one, `remove <n>` drops it and `choose
<n>` takes it. A candidate is an endpoint and a model id and nothing else --
the house is read off the endpoint, because a second field that has to agree
with the first is a field that will disagree with it, and the key is not a
field at all. A multi-tenant address is named by the domain its vendor owns
rather than by its leftmost label, because there the first label is the
customer's deployment id; the thinking fields belong to the gateway, not to
the deployment (ADR 42). Two servers on one machine are two rows: a host that names no
house carries its port, so `localhost:11434/qwen3` and `localhost:8080/qwen3`
are distinguishable. `-` stands for the endpoint the process was launched
against, which is what a row written before endpoints were choices means; a
model id on its own says the same thing in one fewer word, and a word carrying
`://` is read as an address, so half a line is still refused rather than filed
as a model. A line that does not parse changes nothing and says why.

`M` opens that list and `a` and `e` write a row in two stages, because a row
has two fields and they are not the same kind of thing. The address comes
first, from the ones already in use -- every distinct endpoint in the list,
then the launch endpoint, then every machine the key file names, completed
with the path its house publishes, then the bases the major houses publish --
plus a last row for one that is not there yet; the id comes second, typed by hand
against the address just chosen. A row added this way becomes the one in force:
adding is an act of use, and the new row otherwise sits at the bottom of a list
the human has to find again. Each row shows the whole request URL, path
included, and the lists wrap at their ends, because the address list is as long
as the houses a human has heard of and a cursor that stops at the bottom makes
the bottom row the most expensive one to reach; and the address stage reads what is typed the way the request will be
sent: a whole URL keeps only its base, a missing scheme is supplied by the host
-- `http` for this machine and https for a house -- and `/responses` or
`/messages` becomes `/chat/completions` with a notice, because PEARL speaks one
protocol (ADR 43). Two examples stand above the prompt with the base carrying
weight and an underline, so the one substring a human must produce is visible
inside the whole (ADR 44). The address stage is titled by the row it is
rewriting, because that row is behind the list and nothing else on the screen
says whose address is being moved. An address is reused and an id is not, so
the address is the one that gets a list. The offers are the rows the config
holds: an address joins the list only when a complete pair is committed, so
one typed and then left is never on the next list, and one saved yesterday is
on it today. The published bases are a fixed list rather than a fetched one,
and
each is a promise that requests to it work, so an entry goes in only when the
house's own documentation names it and the address answers a request without a
key -- 401 or 403, which is "who are you", not "no such path". The launch row
names the address it sends to and the published list does not name it again:
two rows for one place is a list arguing with itself, and the human has no way
to see they are the same.

A row reads as the house, then the address, because the house is what the eye
knows: `open.bigmodel.cn/api/paas/v4` is a host, and `bigmodel` is the word the
header calls the chosen row and the key is filed under. It is read off the
address rather than stored beside it, so the column cannot disagree with the
derivation it shows, and a host that belongs to no company reads `local`. The
launch row shows its address and adds that it is the launch, and the last row
says the act -- `enter an address of your own` -- because it is not an address
and must not look like one. Neither stage asks the human for the row number,
the house or the key: the cursor says which row, and the address supplies the
house the list prints and the host the key is looked up under. The notice
names what the pair resolved to, so a row typed as
`https://api.openai.com/v1` + `gpt-4o` is answered by `openai/gpt-4o`: the one
thing the human did not type is the one thing they are shown.

A notice is the answer to the last act, and the next key ends it. A line that
waits for a particular key to clear it -- Esc, or the close of a list -- says
the wrong thing about every act in between, and one of them is the act the
human just did. The one place a remark outlives its key is inside an open
list, where it stands until the list is used again.

The address is normalised on the way in and checked for the protocol it names.
A base that already carries `/chat/completions` loses it -- the provider
appends that itself, and a copied quickstart URL would otherwise ask for it
twice -- and a path that belongs to somebody else's API is refused before the
id is asked for, in a sentence that names the address that would have worked:
`/messages` is Anthropic's, `:generateContent` is Google's, `/api/chat` is
Ollama's, and a bare `/completions` is the legacy one. A 404 four messages later
reads as pearl being broken; the same fact at the moment the address is typed
is a correction.

Thinking is one ladder of intent -- `auto` and then `off`, `minimal`, `low`,
`medium`, `high`, `xhigh`, `max` -- and a dialect per house that says which of
those it can put on the wire and how. The ladder is one vocabulary, not one per
endpoint: a rung means the same strength wherever it lands, which is what lets
the same menu stand in front of every house. `auto` sends nothing and lets the endpoint decide; `off` is a
rung, not the absence of one, because "do not think" and "you decide" are
different requests. The dialect is read off the house and can be stated by
hand with `dialect <name>`; DeepSeek has no rungs at all, since its model id
decides, so `e` there says why it did not move rather than moving to a word
the endpoint would drop. A rung the dialect cannot express is refused with
the list of ones it can, never quietly downgraded: a setting the endpoint
cannot honour is a setting that lies. The list `E` opens shows the whole
ladder and marks the rows this endpoint cannot say, so a house with none shows
every rung as unspoken rather than showing a shorter menu -- a menu that
changes shape with the endpoint teaches nothing about the endpoint, and
`xhigh` is on it because a word one house invented is still a strength the
others can be asked for. The translation to fields
lives in one place, `pearl-openai-chat-completions`'s `wire`, so the ladder and the request
cannot disagree about what a word means. A house that wants a number rather
than a word -- Anthropic's `budget_tokens`, Qwen's `thinking_budget` -- gets
one derived from the same rung, so a number house can say the whole ladder,
under a ceiling taken from the window, with `max_tokens` sent so the budget
has something to sit under. The arithmetic is ours, so a refusal for it would
be the ladder blaming the endpoint for our own sum. The saved config states the dialect first, because a
file read top to bottom has to know it before it meets a rung.

A refusal is the endpoint's own words, kept: a non-2xx answer carries its
status and its `error.message` rather than becoming "the response had no
usable choice", which is true of a refusal and tells the human nothing to
change. When that message names a thinking field, the endpoint has answered a
narrower question than the dialect asks -- not "can you speak this dialect"
but "will you take this word" -- so the answer is kept at the width the
sentence actually names. A message about a value files the rung in force; a
message about the parameter itself ("unsupported parameter", "unrecognised")
files every rung the dialect has, because an endpoint that does not know the
field will say the same thing about the next four words. The narrow reading is
the default for a sentence nobody anticipated: being wrong narrowly costs one
more round trip, being wrong widely throws away a setting the endpoint would
have honoured. Either way `effort` returns to `auto` and the task asks once
more without the field -- one correction per task, since an endpoint that
refuses the retry is refusing something else and looping would spend the
human's money finding that out.

What is filed is a mark, not a deletion. `E` still lists the refused rung,
with the reason beside it, and `e` steps over it -- a row that vanished would
hide the only fact this screen knows and the human does not. Refusals are keyed
by the address that answered -- `-` for the launch endpoint -- because the
dialect is guessed from the house but a 400 is one machine talking, and two
gateways under one house may disagree about a word. A word DeepSeek would not
take is therefore still offered against Qwen; a
refusal recorded once is written to the config as `refused <address> <rung>`,
because the next log should not have to earn it with the same 400, and
`refused clear` is the one way back when the endpoint starts taking it. The
header names a dialect that was stated or learned, and stays quiet about one
that is merely the house's own.

Both entry points build their knobs the same way: the house's models seeded,
the kept file read over them, the result handed to the agent. A one-shot run
that built its own defaults would answer a different question from the one
the human configured, and the file is the only statement of what that was. The
window lives here rather than in `FoldPolicy`, which keeps only what a fold
retains — one source of truth, and the fold point is the only weight in the
loop: the tail is bounded by the count of entries it leaves readable (ADR 148).
A status line above the keys names the model, the effort, and the window with
the share of it the history folds at.

The fold share is fixed at three eighths, so a 128k window folds at 48k. The
share is late because a stable prefix is cheap to carry through a provider
cache, while rewriting the conversation head is paid in full; the window still
keeps a reserve for the answer and the next round. The reading on the row
states the point in force as a share of the window -- `⅜` at every window -- so
the number the human sees is the number the loop folds and trims at.

A row is not stopped by a count, a bill, or an estimate. The loop had four of
those -- `rounds`, `budget`, `plan`, `ceiling` -- and each one was a number a
machine wrote about work it could not measure, paid for with a keypress the
human made without knowing what the next round would do. The knob that remains
is the window: `w` and `W` move it, and history folds at a fixed three eighths
of it. A refusal for length still teaches the loop a hidden ceiling and moves
the fold point to half of it (ADR 57), but that is a runtime safety bound, not
a second human-facing knob.

`plan <n>`, `rounds <n>`, `fold <model>` and `timeout <n>` are gone, and so are
`trigger` and `budget`. A launch skips old config lines that carry them instead
of failing the file, and typing either at `:` says the fold point is fixed at
3/8 of the window. The harness no longer asks a row to price itself or retries
an answer without a plan. The first message is the work and its answer is the
answer.


A command still has a bound, because a shell command can run for a day:
`COMMAND_LIMIT` is ten minutes, hard-coded, and it kills the command rather
than the row.

### The node state machine

A node is `Queued`, `Running`, `AwaitingInput`, `Paused`, `Done`, `Failed`, or
`Cancelled`. `Running` is one row's round loop: it executes, drains steering at a
boundary, and settles on its own. Two hard guarantees: steering injects at a
boundary, never mid-token; a paused node's frame and the queue are persisted
outside the model context, so "do not forget" is a system guarantee. There are
no parent rows to wait on: a row settles when its own work does (ADR 138).

A row is not stopped by its round count, and a row that stops leaves a line.
The stop that used to exist here bought one more round to say what it was for
and then ended a row that was still working; what is left is the human's key
and the line the row writes when it settles.

### One seed and one serial mint an id

`NodeId` is a newtype over a `Uuid` with the same serde form as before. Placing
a node used to call `Uuid::new_v4()` per placement, paying for an OS random draw
each time. `crates/pearl-core/src/id.rs` now draws one 128-bit seed per process
into a `OnceLock`, takes the next number from an `AtomicU64` serial, mixes the
two through the splitmix64 finalizer, and sets the version-4 and RFC 4122
variant nibbles (ADR 145). The id is still a valid UUID v4 string that logs and
queues read and write unchanged. It is a handle for the program, never a
secret: the serial is predictable after one id is seen, and nothing in PEARL
uses a node id as a capability.

### Editing the queue

A task is written with `a` (insert just after the focused row, or at the end
when nothing is focused) or `i` (put it at the front of the list); `r`
rewrites a live objective in place and `s`
steers a queued, running or paused row or answers a waiting question. There is no
separate draft type: `Request` is a new task not yet
placed, and `Position` is simply `After` the focus, `Last` at the end, or
`Now` at the front. Placing refuses a title with nothing in it
(`QueueError::Empty`), because a row with no text costs a request with no
question in it: Enter on an empty prompt keeps the queue as it was and says
what is missing.

Placing is not starting. Words a human writes land **held**: the row stands
where they placed it, wears `⋄` rather than the `◌` of a row the runner is
about to pick up, and nothing is spent until they press `␠` -- which is also how a
paused row goes on, so one key means "let this row work". `⋄` is not always
that: a relaunch holds every unfinished row, and a row that was already `◌`
keeps a mark saying the restore -- not the human -- held it, so `!` can let it
back into line without touching the `⋄` rows the human wrote and never
started. `!` resumes the work that had already begun -- paused rows, questions
left waiting, and rows the restore held -- without
touching held `⋄` rows the human wrote and has not started: work the runner
writes does not wait, because a follow-up a settled row leaves is work already
under way.

### The runtime operations

- **Follow-up** appends a new node; **steering** annotates a queued, running or
  paused node and drains at the round boundary (ADR 10); when the human is
  asked, `s` supplies the answer.
- **Hold** pauses without an urgent successor; **run** puts a paused node back
  in line (`Queued`, frame kept), or lets go of a row just written and still
  held -- only the runner dispatches, so a row marked `Running` by anyone else
  is one the runner never looks at again. **Resume stopped** (`!`) is the same
  door for every paused row, waiting question and row the restore held,
  leaving held `⋄` rows the human wrote alone.
- **Rewrite** retitles a node in place -- a queued node's words are the whole
  objective, a live one is also steered; **cancel** stops one, and on a settled
  one `c drop` forgets the row leaving git untouched; **retry** queues a
  finished one again.
- A sentence whose row settled while it was being typed is refused by the row
  and kept by the surface as a task one `Enter` back and one `Enter` to place
  away: retyping is the human paying for a race they did not run.
- An agent confirmation is a state (`AwaitingInput`), not a new task, so it
  never swallows queued work; a background question never steals the caret.

### One queue, several holders

The surface and the runners are the same log. `Queue` is a handle over one
queue behind a mutex, so the surface edits what the runners drain and neither
holds a copy (ADR 17). A launch forks one runner per work line, and each runner
claims a row whose line nobody holds, then follows that row's line until the
row settles: if a run auto-routes a row to a submodule line, its claim leaves
the old line at once and protects the new one (or defers the row when another
worker already holds it). A settled dispatch batch is coordinated from the same idle
gate, so a serving fleet opens the origin line's continuation without
waiting for a human to wake it. Two lines progress together while rows on one line
stay serial. The
runners share the queue, log, gauge and an `Arc` of the provider; each has its
own conversation state and points its tools at its line's checkout -- the
linked worktree for a workline, the repository checkout for a baseline. Rows
on one line stay serial because they share that checkout; different worklines
write different trees, so they never wait on a write lock. `serve_lanes`
starts a fleet up to the lane ceiling and waits on a `watch` channel when no
line has work; a shared `LineClaims` gate reads the live lane
setting on every poll, so at most that many lines are in flight and a change
from the status row takes effect without a restart. An empty queue is a state
and not the end of the process. A provider that refuses fails the node, not the
log: the queue's other lines still run, and the failed badge is what the human
retries.

A queued row that the scanner passes over says why on its own tail, and the
phrase comes from the same predicate the scan uses: `Tree::waiting` is the one
judgement, `Queue::wait_reason` reads it for a row given the set of busy lines,
`Tree::next_queued` accepts a row exactly when it returns nothing, and `wait_note`
in the view turns the reason into words (line busy, waiting on the parent, waiting
on the source line). A rule about who may run is therefore written once: change
`waiting`, and the dispatch order and the screen move together instead of
disagreeing.

### Folding is a projection

The log is the full append-only record. `view(entries)` hides what a later page
covers, and the source is untouched: the queue lives outside the model context,
so no projection can drop it (ADR 7). When the context reaches the fold point --
three eighths of the window by default -- the status line asks the row for a
short `carry` page. The row writes it in an answer, the loop stores it as a
`Role::Fold` entry with the `covers` range it stands in for (ADR 16), and keeps
the newest work readable. No second model call is made. A page heavier than the
rows it would replace is refused; a page that replaces nothing is not taken.

`pearl_context` bounds one tool result when it first enters the view; older
results are never rewritten afterwards. That is the cache rule: bytes before
the new tail stay where the provider last saw them. A repeated read, search or
plain shell file range (`sed -n`, `cat`, `head`, `nl`, including
line-preserving pipes) is answered by the seq that first answered it; a write,
or a shell command that can write, invalidates the entries it can have made
stale, while a read-only shell keeps them and records the range it printed
(ADRs 162, 170). The log still keeps every original output, and
`read {"seq": N}` recalls it. A window the endpoint
refuses is retried under the learned ceiling by leaving whole old rounds out of
the request, one at a time; the log keeps them, and the row is told once how
many were left out. A fold is counted on the row and in the gauge, so the
report says `folded once` when a page actually replaced history.

### Edits are anchored

`Workspace::edit` requires a unique text anchor; undoing a write is git's, on
the line's worktree. Paths are confined to the root (ADR 8). Several changes to one file are one call: `edit` also takes
`edits`, an array of `{anchor, replacement}`, applied in order and all or
nothing -- every anchor is checked against the file the edits before it will
have left, and one that is missing or ambiguous names itself and leaves the
file exactly as it was. A round per change re-sends the whole conversation to
learn what one read of the file already knew; the log this was read from held a
run of four edits to one file that took four rounds.

### Shell commands are confined and run as they are

A `bash` call runs the platform's own shell -- `sh -c` on Unix, `cmd /C` on
Windows, with the command carried in a batch file where cmd's own quoting rules
make argv unusable (ADR 19) -- under the OS confinement policy. Its output is
captured through a per-call scratch file: under the OS temp directory on Unix,
and a unique `.pearl-out-<pid>-<n>` in the workspace root on Windows, where
`cmd` needs a real path for its redirection. No fixed name a command could
collide with is reused, and the file is removed as soon as its output is read
(ignored by git through `.pearl-*`) before it reaches the
model, so the compiler is the feedback channel (ADR 13). A long output is cut
at the last whole character its byte budget affords, never inside one. What a
command changed is asked of `git status` afterwards; nothing keeps a copy of
the tree on either side, and there is no private ledger to pay for, grow or
disagree with git. A command the human stops is stopped the same way: the wait
asks the row whether it is still wanted between polls, so no key waits for the
loop.

### Work lands as it happens

Every write lands as it happens, so no step waits for a confirmation. The
framework is git: a line's checkout holds the changes until the model commits
them with Pearl's commit tool, and taking anything back is `git reset`,
`git revert` or `git restore` on the branch the human is reading. A row's end
does not commit on its own and does not invent a message: uncommitted changes
stay in the line's checkout and the row says so. Each workline's merge is
requested as a real row on the baseline of the same repository: it is queued
immediately so that baseline's serial queue schedules it, and it becomes
runnable once the source line is idle. When it runs, it syncs the source
worktree, merges its branch into the baseline's branch, and may spawn a resolve
or commit row ahead of itself on the line whose checkout holds the merge -- a
submodule workline's merge is resolved in the submodule's own baseline, not the
superproject's -- before trying again. Baselines never request a merge: a row on
a baseline commits directly to its branch. Pearl never invents a commit message
inside git for either step: a non-fast-forward merge is staged with `MERGE_HEAD`
and a conflicted sync is left mid-rebase, each waiting for a commit row that
calls Pearl's commit tool. That tool asks the model to write a meaningful
message from the diff and recent history when the call omits one, and the
repository's commit-msg hook then checks it. A merge that still fails after its
retries is left on the list as a failed row rather than dropped. Merge rows are not dispatch continuations: they
run git merge logic on the target baseline and never start or join a
ping-pong round. A plain
directory outside git still runs rows; it simply has no commit to make.

A workline's worktree is created outside Pearl by `git worktree add` (or
adopted from an existing checkout) and recorded as a `Line` with its
repository root, branch, optional worktree and base commit. A baseline is a
`Line` with a repository root and branch but no worktree, and runs in that
repository's checkout. The default line is the launch directory's repository on
its current branch; a launch does not require git, so scratch directories work
for single rows while repository top levels can commit through Pearl's commit
tool.

### The sandbox is the OS's own primitive

`Policy` is `ReadOnly`, `ScratchOnly`, `WorkspaceWrite`, or `Full`. Every
row runs `WorkspaceWrite` in its line's checkout (the linked worktree for a
workline, the repository checkout for a baseline), or in the checkout a merge
resolve row names when the merge sits in another repository such as a submodule:
worklines have no shared tree to contend over, so
nothing waits for a write lane and no line is reduced to scratch-only. macOS
uses Seatbelt
(`sandbox-exec`); Linux uses Landlock; Windows uses an AppContainer profile inside
a Job Object with kill-on-close (ADR 5). The boundary is a copy, not a cage.
Where a command may connect is a second axis beside the policy, `Network`, and
the two are not folded together: a policy answers where a command may write,
and a launch that opens the network still writes only in the tree (ADR 87).

**A child is given no terminal.** The surface owns every cell it draws, and its
model of the screen is what it last put there, so anything else that writes to
the terminal writes over a frame the console will leave alone until it is
cleared: half a line from a shell's complaint, a neighbour's numbers, a border
that does not come back. So a command's stdio is set by us and never inherited:
stdin is the null device, and its words go to the capture file the tool reads,
or nowhere. The capture is opened by the parent and handed over as a handle, so
a command the shell cannot parse has its complaint land in the report instead of
on the glass -- it used to land on the glass, and the report was empty.

**It is a write boundary, not a read boundary.** On macOS and Linux the confined
process may read anything the user may read: the profile allows `file-read*`, and
Landlock grants read on `/`. Windows cannot say that, because a container touches
nothing it was not granted: it reads the system's own trees through the packages
every container carries, and it reads the directory of the program the command
names -- one descriptor per file beside it, which is where the loader looks for
its libraries. So one policy means one thing everywhere (ADR 18) and the price is
paid per command: what a Windows container cannot read is a file the user can
read but no program the command named lives beside. Writes outside the root fail
with a permission error and nothing is created; `rm` outside fails and the file
survives; outbound network is denied unless the launch was opened (a `curl`
fails to resolve). So the agent can
read a file outside the workspace and quote it into the workspace or into the
model's context -- the boundary stops it changing your machine, not it seeing your
machine. The workspace's write grant is an ACE on its security descriptor: it
outlives the process and pearl, and a revert does not take it back. A grant is
priced by the objects a directory already holds, so a tree is never granted as a
whole: one inheriting descriptor on a program tree cost 59 seconds of a first
command, and the drive roots are not touched at all.

**The network is a second axis, and the platforms do not agree on the default.**
`Network` is `Loopback` or `Any`. Only `--allow-network`, typed at the launch,
chooses `Any`; it is not a setting, nothing remembers it, no row can ask for it,
and `pearl usage` refuses it because a report opens no process. A launch that
carries it says so in the three places a person reads: `net:on` in the header
beside the write boundary, a sentence in the ground the model is born with, and
the launch mark in the log, so a week later the record still says which run
could send something. What the default means is stated rather than smoothed
over: macOS keeps ADR 55's `localhost:*`, which is this machine's own
addresses -- Seatbelt's network filter takes `*` or `localhost` and nothing
else, so the loopback alone cannot be named; Linux denies every TCP bind and
connect, loopback included, because Landlock's network rights are global and
its port rules name a port rather than an address, and the ruleset that
confines them is built with `HardRequirement` so a kernel without ABI 4 refuses
the launch instead of running it with every socket open; Windows grants no
capability, which is what an AppContainer already did, and the flag adds
`internetClient`. So a project's own tests need the flag to bind a port on two
of the three platforms, and the price of the flag is that a launch can send
what it read (ADR 87).

**Writes are the workspace plus the scratch roots.** `$TMPDIR` and `/tmp`, in both
spellings where `/var` is a symlink into `/private`. An agent that cannot write a
scratch file cannot use the shell for more than one-liners: a script, a log, a
compiler's intermediate all need somewhere that is not the human's tree. The
per-login TMPDIR leaf is granted, not all of `/var/folders`, which would hand
over every other application's scratch with it. `ReadOnly` refuses scratch too.
The header names the tree the writes land in, `write:~/proj`, and not the
scratch grant: the scratch roots are writable on every such launch, so a
`scratch:tmp` field would be a constant on the row, spending columns the branch
and the bill need to say a fact nobody compares. The grant is still named where
it changes a decision -- in the ground the model is born with.

**The repositories the tree is part of are part of the boundary.** A plain
checkout keeps `.git` inside the tree and needed nothing said. A submodule and a
linked worktree keep it elsewhere, as a one-line pointer to the superproject's
`.git/modules/...`, and every write a commit makes lands there: the index, the
message, the objects, the refs, the reflog. The grant is the tree's own git
directory and common directory, and the same for the submodules the tree
records, two levels down -- found with `git rev-parse` and `git ls-files -s`,
resolved before they are named, cached per root, and skipped when they already
sit inside the tree. Without it a row could read a repository and not commit to
it, which is the one thing a repository is for (ADR 64).

**The ground is said at the start, and kept current.** The header names the sandbox and
the OS enforces it, but the model was told neither, so a task could spend
dozens of rounds finding out where it may write -- paying for the discovery in
tokens and in a tree it then had to undo. The first round of a conversation is
a `System` entry that names the root, says what the policy allows and that the
OS refuses the rest, asks for a patch instead of a write for a file outside,
and says what the message is: the whole task, answered in words in one round
when it asks for no work, with no tool called to get one's bearings. A greeting
is the case that taught this: `hello` was read as an errand in the repository
it was typed in, and cost 601k tokens up over twenty-two rounds and forty tool
calls before stopping to ask a question that had no answer, because the only
thing it had been told was where writes land. The words are compared on every
launch, so a log carries one copy of the ground in force -- not the copy it was
born with, which a fix to the sentence would never reach -- and a launch that
finds the current sentence in force adds nothing.

**The prompt states contracts, not a reading strategy.** At one point the
ground also said which tool each kind of work belongs to: commands already run
in the root, so a `cd` prefix is never needed; reading a file and finding text
belong to `read` and `search`, which skip the workspace baseline every shell
command pays; writing belongs to `write`, not a shell redirect. The tool
descriptions said why and the log showed the model reaching for the shell
anyway -- 430 of 1190 commands on this repository's own log were a `grep` or a
`sed` the tools answer cheaper, and nearly every command opened with a `cd` the
working directory had already made true. Moving those sentences into the ground
did not change the measured habit: after v0.16.0 the log still held 110 `sed -n`
reads and 57 repeated reads, while the words were re-sent on every round. ADR
173 removed the prescriptive sentences; the tool descriptions keep the choice,
and runtime memory (ADR 170) points a repeated read at the log entry that
already answered it.

**Looking is a tool, not a shell command.** `read` takes `paths` and answers
each file under its own `== name` heading, so the ten files a change touches are
one round instead of ten; `offset` and `limit` window each of them, and an
answer holds 12,000 characters, naming the files that did not fit. It returns
numbered lines under a budget of 1000 lines and 16 KiB per file, cutting any
one line at 2000 characters; the cut says how many lines are left and the offset
to continue from. It streams the file, so only the window is held. This is not
only a convenience: a shell op captures a whole-workspace baseline before it
runs (1.9 ms warm and 90 ms cold for 275 files on this repository), which a read
cannot need, and a
tool result is appended to the log and replayed into every request after it. A
log whose messages were 278 shell calls and 5 reads was paying that baseline
for `grep`, `sed` and `head`. The row names the range: `read src/x.rs:1200-1399`.

`search` is the other half of that habit: the same log held 166 `grep`
invocations. It returns `path:line:text` across the workspace, skipping git's
ignored paths and the operational directories (`.git`, `target`, `node_modules`,
`dist`, `.cache`), capped at 100 matches and 6 KiB with the rest counted. It
takes `text` (also accepted as `pattern`) and an optional `glob`; a glob with no
`/` matches the file name, so `*.rs` finds nested files, while a glob with `/`
matches the workspace-relative path, where `**` spans any number of directories
(`crates/**/*.rs`) (ADR 162). A glob that matches no file says so instead of
reporting a clean workspace. The
same scope is read by a baseline and by the copy a child gets, so what cannot
be found is also not captured or copied. A person can put one ignored path back
with `X` and a typed path, or take it back out with a leading `-`; the first
line carries `scope+N` while that many exceptions stand (the default needs no
furniture) (ADR 59). It matches text,
not a pattern -- a leading `^`
anchors at column zero, a dot is a dot, and anything else a regex engine owns is
refused with the door that does it (ADR 34). Finding and reading are offered to
the model as the cheaper doors, and the descriptions say why.

**The file tools keep the policy themselves.** The shell is confined by the OS;
`write` and `edit` run inside this process, so a `read-only` launch used to be
able to write anyway -- a policy the header printed and the code did not keep.
Those tools now refuse a write under `read-only`, and a path that climbs out of
the workspace root is refused with the root named, both of them leaving the
same kind of line on the task: `sandbox: a write was refused; the policy is
read-only`, `sandbox: a write was refused (outside the workspace); writes land
under ~/proj and the scratch roots`.

**A file name is taken from the workspace root.** `read`, `search`, `edit` and
`write` all say so on their door, because that is the spelling the log,
the baseline, the undo and the report all share, and a file named twice is two
files to a reader. The model learns the other spelling anyway -- `pwd` prints
it, a compiler error prints it -- so a name from `/` is read as the file it
points at when that file is inside the workspace, and recorded as the name from
the root. A path that names something outside is refused, and the row says
`outside the workspace`, because that is the edge that was crossed; the
spelling was not wrong and the model is not told that it was.

The report's own line follows the same rule: a round that wrote `/…/crates/x.rs`
reads `write crates/x.rs`, the way a command that opened with `cd` into the
workspace already lost its `cd`.

**A refusal is named in the report.** The OS says no in words on the command's
stderr -- `Operation not permitted`, `Permission denied`, `Read-only file
system`, `Access is denied` -- and no exit code is reserved for it. The bash tool
reads those words out of the output it already captured, and when the policy
could have been the one that said no, it records a line on the task: `sandbox: a
write was refused (Operation not permitted); writes land under ~/proj and the
scratch roots`. The model's copy of the output is untouched. Only a failed
command is read, and inside it only a line in the shell's own shape -- a
program, a path, the phrase closing the line, `sh: /etc/x: Operation not
permitted` -- because a task that `cat`s this page prints the same words and was
called a refusal once already. This is a reading of the text, not a syscall
audit, and it is one because the alternative is a `Operation not permitted` on
the glass with nothing to say what the boundary is or where it lets writes land;

Seatbelt and Landlock hand back no rule, and `(debug deny)` prints nothing on
current macOS. `Full` confines nothing, so a refusal there is the filesystem's
and is left to the command.

**The null device is writable under every policy**, with `/dev/zero`, `/dev/fd`
and the descriptor links `stdout` and `stderr`. They discard what is written or
address the child's own pipe, so the grant adds no reach; refusing them failed
`ls -la 2>/dev/null` with a message about `/dev/null` rather than about the
command, and cost a task two extra model rounds (ADR 22).

The confinement is proved where it runs, not just where it compiles: four stories
spawn a real confined process and assert what it could and could not touch, and
the check suite runs them on macOS, Linux and Windows. Seatbelt matches resolved
paths, so the macOS profile names the canonical root (`/var` resolves to
`/private/var`) or a write inside the workspace would be denied.
