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
| `pearl-context` | runtime | Context policy: tool-output folding, tail budget, token meter and cache-fall watch. |
| `pearl-runtime` | runtime | Shared handles, line claims, worker lifecycle and periodic watchers. |
| `pearl-core` | core | The task queue: tree data, node state machine, scheduler. The moat. |
| `pearl-image` | core | Multimodal evidence: a row-held reference and a wire-ready picture part. |
| `pearl-log` | log | Append-only JSONL log; fold as a projection. |
| `pearl-sandbox` | adapters | Per-OS confinement for the shell: policy, spawning, Seatbelt/Landlock/AppContainer, and the refusal vocabulary. |
| `pearl-tools` | adapters | Read, anchored revertible edit, write; the workspace baseline and the discovery scope. |
| `pearl-runner` | product | The loop: dispatch, call, drain steering, persist. |
| `pearl-host` | product | The embedding face: open a log, ground it, place one keyed task, run it, return a structured outcome. |
| `pearl-tui` | product | The single-focus flat view: badges for awareness, a cursor for attention, the focused task's report below it, naming the act while it runs. |
| `pearl` | product | The command line: shape a queue, run it, watch it flow. |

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
    gwt["their own repositories:<br/>pearl-gwt, pearl-gwt-macros"] --> core[core: pearl-core, pearl-image]
    runtime[runtime: pearl-context, pearl-runtime] --> core
    core --> log[log: pearl-log]
    log --> adapters[adapters: pearl-sandbox, pearl-tools]
    adapters --> product[product: pearl-runner, pearl-tui, pearl]
    editors["their own repositories:<br/>pearl-text, pearl-emacs, pearl-vim"] --> product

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

### The queue is a tree in data, a flat list in view

The data is a tree: a task can hold nested tasks. The
view is always a single-focus flat list at the current level — narrow to a
subtree, drill in and out. Parallelism is shown as status badges you scan;
attention is the one cursor. The human edits a flat list and navigates, never the
tree directly (ADR 11).

Nesting is a decomposition, so the scheduler is depth-first: a node's unsettled
children run before the node itself, and the node's first request carries what
each settled child found (`<title>: <result>`, a failure included). A held child
holds itself and what is under it, not the row beside it: the human paused that
work, and a detail of it is still that work. The parent waits while any part is
held, but a ready sibling can go. A failed child does not hold the parent: the
parent reads the failure and decides, rather than being stranded by a part that
could not be done. `n` nests a part under the focused task.

Below the list is the report of the focused task: its reply, or its failure
reason, or — while it runs — the act it is on, or `no report yet` if it has not
started. The loop calls `queue.note(id, act)` before it asks the model and before
each tool call, naming the tool and the path or command it touches; a note is
presentation, so a node that has been cancelled refuses it and the work goes on. The list takes the rows its tasks need up to half the
surface and the report takes the rest, showing the tail so the newest line is the
one in front of the eye. Reading is not a mode you enter — the queue is what the
attention rests on while the agent generates, and the report is what it reads
while shaping the next task.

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
A refused placement puts the request back in the hand, so a rejected move never
swallows what the human typed. The notice clears on the next action that works,
or on `␛`.

### Thinking is kept, not replayed

An endpoint that thinks sends the thinking beside the answer
(`reasoning_content`). It is recorded in the log under its own role and kept on
the node, and it is excluded from both the next request and the transcript a
fold reads: thinking is not a message the model had, an endpoint that returns it
rejects it as input, and folding it forward would carry the scratch work into
every later context at full price. On screen it is folded away by default —
the answer is what the human came for — and `T` opens it, dimmer than the
answer and labelled, reading before it.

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
record of the directory rather than this process's scratch. A fold, an
aside and the cost estimate all read that view, so they are in one conversation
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
legend stops being the truth. The aside moved to `/` to make room; a letter a
style needs for a motion outranks a letter that names a question. The far end of the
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
stands: ` 𝗣𝗘𝗔𝗥𝗟⋮ deepseek/deepseek-chat (m|M)⋮ auto (e|E)⋮
0k/128k ⅞ (w|W)⋮ plain(\)⋮ write:~/proj⋮ git:main*8⋮ mem 14M`. The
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

`:` keeps its place beside the settings keys: `m`/`e`/`w` step a ladder and
`M`/`E`/`W` open it to choose from, and `:` is the way to name a value off it --
another house's model, a window of 90000, or `trigger`, which has no ladder.

### No pane focus: every key names its window

There is no notion of which pane is active. The cursor keys always move the
queue, the reading keys always scroll the report, and each window's rule says so
in the style in use (`j|k task⋮ f|b screen⋮ h|l level` over the queue,
`M-j|M-k line` over the report). Layout is a separate, direct choice --
`1` queue, `2` report, `3` both, printed once in the row because it changes
which windows exist rather than moving either one -- so no keypress has to be
interpreted against a mode the human cannot see. A cycle
(`Tab`, `C-x o`) was tried and removed: it makes the next key's meaning depend on
how many times you pressed the last one.

### One table of keys, one order for help, the row's own order

`VERBS` is the single table: **start** (a add, A make the row a topic), **look**
(`1|2|3` panes, then `v` read, which help names and the row leaves out; the
style's motions live on the windows themselves), **work** (i first, t take,
r rewrite, s steer, n nest, ␠ pause, R retry, ! resume, c cancel, and the two readings
the same key takes elsewhere -- `c dissolve` and `c drop`), **record** (f files,
y copy, z undo), **ask** (/ btw, T reason), **set** (m/M model, e/E effort, w/W
window, `\\` keyboard, S save, `:`, q quit). The table names the plain key;
`styled_key()` gives vim its own spelling where a bare letter is already a
motion, so files is `F` there and `f|b` still page. `key_groups()` and
`help_groups()` both read it, so the row and `?` are one membership and one set
of words: a key named in one and missing from the other was a bug the two
tables made possible. A row may be help-only --
`v`, `n`, `X` and the knobs carry no words for the row.

The order is two orders, and the difference is how each is read. Help keeps the
table's, because there a group is a page and pages are found by scrolling to
them. The row has its own (`ROW_GROUPS`: start, work, record, ask, set, look),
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

`c` is the one key that carries three verbs, and the row and the key read the
same question to choose among them: `c dissolve` on a place nobody has touched,
whose parts then stand where it stood; `c cancel` on a line under way, which
stops whole the way a task does; `c drop` on a settled row, which takes it off
the list -- and a settled place takes its parts and their messages with it, because
what a place held is the place's. Where two readings would both be taken, the
one that keeps the work wins: a topic with nothing in it is dissolvable and
cancellable at once, and dissolving leaves the parts on the list.

Answering that question honestly took a fact the state cannot carry. A topic
has no lifecycle of its own -- it runs no round, so a part in flight leaves it
`Queued` while the line is plainly under way -- and a table reading the node's
own state offered to take apart lines that had already spoken, which the queue
then refused. So the tree reads the state of the work inside a place
(`parts_started`, `state_read`) before it asks the table, and the refusal that
takes a topic apart reads the same fact from the same place: the row, the key
and the sentence the refusal says are one answer, not three.

That is the whole rule, and it also decides which keys the row leaves out:
A key that asks for words refuses at the key when the focused task cannot take
them: `s` on a finished task says what the task is instead of opening a line the
queue would empty-handed refuse on Enter, and words already being typed when a
task finishes are kept -- put down, with the refusal on the notice -- because a
sentence typed once should not have to be typed twice. `v` reads a task's request, the knobs change a number the header already prints
beside the key, and `a`/`i` are dead unless something is in the hand. `y` is in
the row beside `z`, because it acts on the focused task like every other row key
and its outcome is a line in the notice, not a finger on a dial. A key the
row never prints is one the human meets in help, which is why help carries all
of them even when the header repeats the knob's name: the header answers "what
is it now", help answers "what can I press".

While a task is in the hand the row says what is held -- `in hand: <title>` --
and how to give it back: `a` and `i` place it, and `␛` returns it to the place
it was taken from, because a lift is a move half made and a mis-tapped `t` must
not cost a row. The list keeps the hole: a dim `· <title> (in hand)` stands in
the place the row will go back into, so the move is visible while it is half
made.
and stops there. It is one line about one body of work, not a second key list
to keep in step with the first; the keys that act on it are in help with every
other key. Pause is one key, `␠` (the space bar), because hold and run are
the same question asked of two states; two letters made the human read the node
before choosing. `r` rewrites the objective in place, running or queued: moving
a task through the hand would lose both its place and the work already done on
it.

The keys that move a window are written on that window's own rule, right-
aligned: the name of what the window shows stays at the left, and the keys that
move it end the same line. ` ── queue 1-2 of 9 ────  ⇧⇩ task⋮ PgUp|PgDn screen⋮
Home|End ends⋮ ⇦⇨ level ──`. A short rule and a space open the name; a space
ends it, two cells of air start the hint, and two characters of rule close the
line after it: a hint that runs
into the corner reads as a rule that was severed rather than one that ends. The
gap is two cells and not one because a rule's own glyph bleeds into the cell
beside it in most monospace fonts, so `─ ⇧⇩` is a gap the eye cannot see.

The columns that frame all of this belong to `pearl-tui::frame`, not to the
strings drawn into them (ADR 103). An `Insets` counts four edges clockwise;
a `Region` nests margin, border, padding and content the way Textual does,
with border-box sizing; an `Offset` moves a placed row or a caret without
resizing it. `Surface` is the glass with one column of margin at each side:
air before the words, and an empty last column so nothing arms the terminal's
pending wrap. Every line -- header, rules, queue rows, report, aside, notice,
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
The level keys ride on the queue's rule because the levels are the queue's
tree. The layout keys do not: they decide which windows exist, so they belong to
the surface, and the surface's own line is the row. A rule that named them would
say a key moves the queue when it moves everything.

`?` is `help_groups()`: the same words in the table's order, and every row
carries its sentence in both languages. The row has room for a name; a name without its meaning is a key
nobody presses. The look group is a line per window rather than a line per
motion kind -- `queue  ⇧⇩ one task⋮ PgUp|PgDn one screen⋮ Home|End the first
task and the last` -- because the keys are what the eye is scanning for, and a
topic per motion made a three-fact list nine lines long. The two look keys no
window owns follow those lines: the panes key, which moves the whole surface,
and `v`, which reads a request in full. Help is where the hint's short words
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
the hand, a level, steer, nest -- is explained where it is used, because a
glossary the reader has to open first is a key they never press. The two
languages are one table, not two: a row
that exists in English and not in Chinese is a key the Chinese reader never
finds, and keeping them side by side is what makes that a compile-shaped
mistake rather than a translation someone forgets. That makes the screen taller
than a terminal, so it scrolls with the same moving keys and says where it is;
any other key closes it.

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
all three share is small on purpose: `⏎` places the task, `Tab` leaves the
draft, `Esc` puts it down.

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

A message names the task it was spoken for, and a topic is read off that task's
row, so lifting a finished task onto another topic carries its messages with it
(the stamp written when the message was recorded is only the fallback for a task
that has left the list). Joining refuses one thing: work in flight, whose next
round is already being written.

Four rules keep that from overflowing:

- **The draft takes its rows before the panes do.** It cannot be rebuilt; the
  report is already on disk and the queue is written down. It grows one row
  per line, to `clamp(height/3, 1, 8)` and never past what the window can
  spare, then scrolls with the caret.
- **A topic's row is a topic: `✚ parser  1/2` says how many of its parts have
settled, so the human can see the line of work closing without opening it. A
row is one line tall.** A task holding a paragraph shows its first line,
  `…`, and `(v shows it all)`; the whole of it is behind `v`.
- **`Tab` is one stop, not a ring.** It takes the keys to the queue and brings
  them back to the words, so reading the report while writing costs one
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
topic arrived as `### 一句话`, a list as dashes in the first column, a code
block as three backticks and a gap under them. The console owns presentation and
the log owns none (ADR 26), so the marks are read once, in
`crates/pearl-tui/src/marks.rs`, on the way to the glass: the log still holds
the model's answer and only its drawing knows the answer was written in
markdown. A topic is drawn bold and, in the first two levels, underlined with
a rule; bullets and numbers keep a hanging indent so a second row lines up under
the words; a part steps in at its own depth, badge and bill included, behind a
`↳`; inline code is underlined, `**strong**` is the weight and a third
level of topic is weight plus italic; a fence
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
takes them. Each move opens with one of four kinds -- `fix` writes, `check` runs,
`read` looks, `commit` lands -- and the report draws the kind in a column of its
own between the key and the sentence, so three offers that differ only in what
taking one costs say that cost where the human compares them. A move written
without a kind leaves the column blank rather than guessing one; a word before a
colon that is not one of the four is part of the sentence. The rounds' own
hard-limit continuation opens a row only from a block that named its gap.

### A level is a place, and the topic names it

`narrow` moves the view into a task's parts and `unnarrow` comes back out; `⏎`
goes in and `u`/`⌫` come out in every style, with `⇨`/`⇦` beside them in plain,
`l`/`h` in vim and `^` in emacs. The topic reads `queue 1-2 of 2 in "fix the
parser"`, because "(narrowed)" said that you moved without saying where to, and
the way back was a key you had to trust.

The level is not only what the cursor is standing on. A row that holds work --
a topic, or a task with steps of its own -- is a place words can go into, so
standing on a topic means the words land inside it: `i` on a topic puts the new
task first among its parts, and a topic that had finished is reopened for the
work it is given -- Queued again, so the runner reads it, and still stopped, so
the new part waits with the rest until `␠` (ADR 81). That reading alone has a hole in it. A root that holds nothing but
topics has no row to put a root task beside, so no new root task can be written
at all, and a part lifted out of a topic has nowhere to land that is not
another topic. The level therefore has to be a thing that can be said as well as
read: `u` steps the words out of the row the cursor stands on, and the answer
holds until the cursor moves.

In the queue that is one field. `place_level` answers where a typed task lands,
and the answer is either the cursor's reading or a level named outright -- `Aim`
in `queue.rs`. Any move of the cursor, a step into a topic, a narrow and an
unnarrow all put it back to the cursor's reading, because a level said about one
row is not a claim about the next; a lift pins it to the level the lifted row
came from, so the hand is not re-read through a topic it was handed. The prompt
says which level it is while the words are typed (`append in "parser": `,
`append at the root: `), and the row that lands says where it went. Nothing
about a landing spends anything: a row a human types lands stopped in every
place, inside an empty topic, a stopped one and one that is at work, so the same
key costs the same at every moment (ADR 81). A landing that carries a row
already finished says so, because a settled answer filed into a line is a thing
the human meant and the line would otherwise look like work.

The rule answers two questions and used to answer them with one phrase. The list
is a level: `in "parser"` while the view is inside it. The words are aimed at a
level, which is the cursor's reading and can be a topic the list is not inside.
So the rule names the view, and adds the aim only when the two are different:
`queue 1-1 of 1 → in "parser"` on a list of roots says `a` goes in there, where
`in "parser"` alone would have claimed the rows themselves were parser's. The
hand's row says the same place while a row is carried, in the same words: `in
hand: one⋮ → at the root⋮ a place⋮ ␛ put back …`, or `→ into "parser"` when
the drop is a merge.

A move is also a thing that can be taken back: `Z` puts the row just moved back
where it came from, and the line that reports the move names the key, because
the rule drops it on a narrow window. A merge is not, because it spends a
title, so dropping a topic on a topic asks twice and the second press is the one
that does it.

A move is a place change. The hand carries a row and asks it nothing: `a`, `␛`
and `Z` write no state, so a row at work goes on working while it is carried and
a stopped row lands stopped (ADR 80). Nothing is refused -- a row with a part at
work can be lifted, because a round's entries name the task and not the level
the row stood on -- and the row's own badge is what tells the human whether the
lift is free. A part that settles while its topic is in the hand is reported to
the place when the row lands, so a line whose last part finished in the hand
reads as finished rather than staying open on a part that is over.

### The screen goes where the attention is

Two panes, a rule under each rather than a box around each: the sides of the
screen hold text. The list windows around the cursor and says where the window
sits in the whole (`queue 33-40 of 40`), so a long queue never hides the task
being worked. It names the view when the view is a topic (`in "parser"`), and
points at the level the words are aimed at when that is somewhere else
(`→ in "parser"`): a part drawn at the root is inside its topic, and a header
that said only "queue" would name a place nothing lands in. The report follows the newest line, and `PgUp`/`PgDn` hold it back
to read; moving the cursor resumes following, because a new task's answer should
not arrive behind a scroll offset from the last one. The cursor is the
attention, so the queue moves it and never the other way round: `a` and `i` put
it on the task they place, a focused task that settles *with an answer* keeps it,
because the moment the answer lands is the moment there is something to read,
and only a row that stopped without one -- a cancel, a failure with no words of
its own -- hands the cursor to the next row that still has work. A human who
walked back to a finished task keeps it there: a walk is not a queue move. `Tab` cycles split → report
→ queue, which is the switch between watching the model and reviewing the work.

### Selection is the terminal's

Pearl does not take the mouse. Selection, the scrollback it reaches into,
double-click for a word and the rectangle mode some terminals have are the
terminal's own, and none of them can be reproduced inside an alternate screen
that only knows the rows it drew. A drag that leaves the window takes the
scrollback above it with it -- the build log and the command that started the
run -- because that is what the terminal's screen holds; the alternative was
claiming the left button and reimplementing selection, which stops at the
window's edge and which the terminal still does better.

### Taking a write back is the human's move

The ledger of takeable writes (`pearl_tools::Ops`) is a handle like the queue
and the settings: the runner records which row each op served, and `z` at the
keyboard takes the focused row's writes back without waiting for the loop or
asking the model. Every kind of op records paths and their two sides: `edit`
and `write` the one file, a shell op the difference between two captures of the
tree taken around the command, a child's landing every path it left in the
trunk as one op. The bytes wait on disk under content-derived names, so taking
a row back writes each of its paths as it stood when the row began, and one
undo takes a landing's paths all back. `Ops` owns the id counter, so two tasks
on one ledger never share an op id.

A row is the unit of undo, not an op: `z` takes back every write the row made,
in reverse order, so the earliest before-snapshot lands last and the tree is how
the row found it (ADR 66). Repeated writes share their bytes in the
content-addressed store, so twenty rewrites of a two-megabyte file do not cost
forty megabytes of before-snapshots. A row is undone only while every path it
touched still holds the bytes the row left: the newest write's fingerprint is
checked first, and a file written afterwards by the human or another row refuses
the whole undo, naming the path and leaving every file as it is -- an undo may
not take back work that came after it (ADR 28). The sentence that answers `z`
says how many paths came back and how many commits landed since, so the human
can tell a file undo from the commit it does not touch (ADR 13).

A commit is outside that reach. A topic's rows write in a git worktree of
their own, so committing the tree whole carries nothing another line wrote:
there is no shared index to dodge and no foreign file to name. When a topic
row ends, whatever its worktree changed is committed there and a merge of its
branch is queued for the main line; the main line drains queued merges when
it is idle. Before a topic row opens, and before a merge runs, the tree syncs
with the user's current branch. A conflict in either direction opens a resolve
row of its own for the model, and the original work continues when it settles.
The root line works on the user's current branch, serial with merges.

Each op records the task it served, so `f` answers "what did this row touch?"
from the same ledger the undo reads: the paths it is on the hook for, oldest
first, and the count of commands that ran among them. A command's paths come
from its own before-and-after capture, so the list does not hide a write behind
a whole-tree image. A row that touched nothing says that, which is also an
answer.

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

### The list is a projection of the log

The queue is written into the same log file as the conversation: a `Queue`
entry carries the serialized tree whenever the list changes, and a launch puts
the newest one *of its own conversation* back -- the newest before its launch
mark belongs to a run `--fresh` put behind it -- with every unfinished task
held, so coming back to a directory shows the work that was left and spends
nothing until the human says which row goes on (ADR 29). `!` is that saying:
with the cursor on a row it lets that row and the ones after it on the same
level go, opens the topic the row sits in, and leaves earlier rows held. A
paused row goes back into line with its frame — and with one press, because the
press that goes on from a paused row is also the word that lifts the launch's
hold on it; a row left waiting on a question
from the process that ended goes back with the answer the human already gave
still on it. The surface names how many rows it let go, and the runner -- not
the key -- starts the round. A held part holds itself and what is under it, not
the row beside it, so one row of a resumed line can be picked up without first
releasing every row above it. No request ever reads those entries -- `replay()`
and `view()` drop them before budgeting -- so the list costs the model nothing.

The snapshot carries the list and not the transcript: a row's answer, its
thinking and its rounds are the entries written when they happened, and a
resume reads them back from there, stamped with the task that spoke them
(ADR 33). A child's report is read from the child's own log beside this one.
What counts as a change is the list -- `Queue::standing`, the tree without an
activity line or a running total -- so a night of asking the model writes a
handful of snapshots rather than one per round. A snapshot from an older window
still carries its answers, and what it carries wins.
The ledger of takeable writes is not restored: after coming back, `z` has no
before-snapshots and says so.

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

### The window is visible while it fills

A fold that happens silently is indistinguishable from a model that forgot. The
runner reports each request's billed prompt tokens and each fold into a `Gauge`
handle; the surface reads the same handle, so the status row shows the fill
against the configured window and how many times history has folded. The
reading is the provider's own token count, not an estimate.

The fold count is the focused line's own, not the directory's. A fold is one
task's log written down, so a count of every fold in the launch, printed beside
the row under the cursor, said "this row folded" about a row that had not and
said nothing about which row gave its history up. `folded 1x` therefore appears
only while the cursor is on a task whose own history folded; a cursor on a topic,
or on a row that never folded, shows no count at all -- the row says nothing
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
the rest was this conversation re-sent every round; if the row holds more than
one acceptance, split it into rows` -- once per window crossing, not once
per round, because a row in its fortieth round does not need the same sentence
forty times, and never on a stretch's first round, because a row the human
resumed was born billed and the notice it earned before is still on the row.
The total is the provider's own count across the row's rounds, and most of it
is the conversation carried into every request rather than the row's own
appetite -- the notice names both numbers, because a total that read as the
row's own spend would read as a lie to anyone who checked, and a total that
read as work done would read as a result. `600 of it new` is the sum of what
each round's bill said was not billed before (`Bill::added`), which is the
only part of the number the row itself spent; on this repository's own log a
row that stopped at 605.0k had added 33.9k, and the human reading that line
was the one who worked it out by hand. The remedy named is the split
itself -- several rows of work standing in one place is what ran past the
window -- and the key that makes one is the help page's, not the report's.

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
cache to lose -- a task's first request is billed whole by design, and a
notice that names a designed cost twice is a notice that teaches the human to
stop reading notices.

### A row says what it changed

A row's answer is words and the tree is the fact, so a settled row carries the
paths it wrote and the count is how many there were. The report draws both
above the answer -- `nothing in the tree changed`, `one path changed: made.txt`,
`3 paths changed: a.rs, b.rs, c.rs` -- because `Done` is a state and a person
needs to read what the answer changed, not take its word for it. The names come
from the undo ledger, which records the task behind every write: a named write,
a shell command's before-and-after difference and a child's landing all leave
paths that row can own. That attribution matters once two work lines share one
trunk -- a whole-tree comparison taken across a row would add paths another
line wrote while this one was reading, and the reader would be told it had
changed files it never touched. The same paths feed `f` and the undo, so the
screen and the take-back answer one question (ADR 88). A row restored from an
older log keeps its count and has no names; the count still reads true. A row
that promised more rounds than it spent adds its two numbers to that line --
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
work stands, what the policy allows, where the project keeps its own
conventions (`AGENTS.md`) and reusable task procedures
(`.agents/skills/*/SKILL.md`), anywhere under the root, both named but not
loaded, and how an answer ends. It does not prescribe a
plan, a set of moves, a reading strategy or a workflow. The model manages its
own context. A fold stands in for rounds, never for the system statement: the
runtime rules stay on the wire.

Each request ends with a single ephemeral status line,
`[harness] turn 3 | context 8.2k / 128k tokens`, and near the fold point that
line says a `carry` page may be written. The status line is not stored, so the
next request shares every stored message before it and pays only for the new
tail.

Tool results are bounded once, at the edge of the wire, by
`pearl_context::truncate_output`: the middle of a result over 12,000 characters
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

The floor is the window fold's own: below it the row is cheaper to carry than to
count. A row still in hand is left whole, since its rounds are what it is about
to answer from, and a row the human holds or that ran out of rounds is waiting
for an answer that is still unwritten.

### A refusal moves the fold point

The fold point is `window × trigger`, and the window is the human's to set for
a model that cannot be asked how much it takes without spending a request on
the question. So a window set too large is not a preference the loop can
honour: it is a request that comes back refused, after the whole prompt has been
paid for and none of it answered -- and a row that then folds and asks again
pays for the first prompt twice.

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
watermark: every entry at or after the oldest of the twelve newest tool outputs
stays readable, backed up so an exchange -- a question and its answer, a call
and its results -- is whole on one side of the cut, and capped at a quarter of
the fold point with the newest four entries always kept (ADR 75). Nothing else
is drawn from the fold point, and there is no separate tail setting: a smaller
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
person has widened discovery with `X`: the count is the one they changed, so a
key that lets the agent find more is visible to anyone reading the screen.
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
- a **task** carries its total on its queue row, and a child's rounds are charged
  to the child -- a parent is not billed twice for work it delegated;
- the **directory** total sits on the status line, and includes asides: a side
  question enters no task and no log, but it is still billed.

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
They depend on no agent crate; the queue knows nothing about money. An aside is a surface state, held in
`pearl-tui`. A dialect is a setting the queue must validate, so it stays in
`pearl-core` (ADR 100).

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
only motion changes: `a`, `i`, `s`, `n`, `t`, `r`, `z`, `/`, `T`, `m`, `e`, `w`,
`S`, space and `:` mean the same thing in all three, so learning a second style
is learning four keys rather than a second tool.

- **plain**: arrows move, Left/Right change level, Alt+Up/Down read back,
  `PgUp`/`PgDn` and `Home`/`End` reach a screen and an end. Those two keys are
  fn-combinations on a MacBook, which is exactly why the other two styles never
  ask for them: the plain keyboard is the one that has a page key on it.
- **vim**: `j`/`k`, `h`/`l` for levels, `f`/`b` and `C-d`/`C-u` to read,
  `gg`/`G` for the ends. `h` is a level here, so pausing is `space` in every
  style: a key that moves in one keyboard and pauses in another is the one
  collision the table cannot absorb.
- **emacs**: `C-n`/`C-p`, `M-v`/`C-v` to read, `M-/`/`M-\` for the queue's
  ends and `M-<`/`M->` for the report's, `^` up a level (dired's own key),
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
no edit or pending merge request is lost and the next launch recovers it. The
same door answers `q`, and a prompt takes text only while neither is held. `C-M-v` in the emacs keyboard still pages the
report: motion is asked first, and it is the layer that names its own chords.

### The status bar is the control panel

Every reading that has a key names it beside itself:
`deepseek-reasoner (m|M)⋮ low (e|E)⋮ 48k/128k ⅞ (w|W)⋮ folded 1x`, and the
money closes the
row in `↑601.2k+540.0k ↓17.7k 2m30s`, spelled exactly as a task's row spells
it: the prompt split into what was new and what the cache handed back, then
completion and time. The row carries no rate of its own. `cache 90%` was the
same fact as that split, told as a third number the human had to divide before
it said anything, and a row that says one thing twice is a row read twice. The
money closes the row and does not yield to a long path -- the ground is fitted
from the left, and everything after it used to fall off the end with it -- but
it does yield to the names: a row with no room for both keeps the window and the way
out of a mode, gives up the bill's time before the bill, and the bill before
either name. The window is stated as what it is: `48k/128k` is how full the page
is against the ceiling `w` and `W` change, and the share `⅞` is the share of that ceiling
the history folds at, which is the trigger's own value spelled as the fraction
it is. Told as `48k→96k` the row read as two ceilings and left the key that
moves one of them pointing at a number it does not move; a person reading `128k`
beside `w/W` knows which number the key is for. The share is a fraction rather
than a percentage because the trigger is typed as a decimal -- `⅞` is `0.875`
and `38%` is not, and a reading that rounds the knob names a value nobody set --
and because a glyph costs two columns where a percentage costs six on a row with
none to spare.

One rule for all three settings: the lowercase letter steps to the next value,
the uppercase letter opens the values to choose between. No count
decides which one a press means -- a rule that changes with the length of a
list is a rule the human has to test before every press. `:` still takes a
typed line for a value off a ladder. The window ladder runs 16k, 32k, 64k, 128k, 200k, 256k, 400k, 1M: it
names the windows models actually have rather than stopping at the smallest
house's, and a fold threshold is a share of whichever one is chosen. `S` keeps every knob at once, in `~/.pearl/config` (or `PEARL_CONFIG`),
written in the same lines the `:` prompt takes -- a second grammar for the same
knobs is how a file and a prompt disagree.

### Configuration is a live edit

`Settings` is a handle like the queue: the surface, the runner and the aside
hold the same one. `:` opens a line and `model`, `effort`, `window`, `trigger`,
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
window and the fold fraction live here rather than in `FoldPolicy`, which
keeps only what a fold retains — one source of truth, and the fold's own budget
is scaled to the window in force so a small window can still reclaim room. A
status line above the keys names the model, the effort, and the window with
the share of it the history folds at.

The default fraction is 0.875, so a 128k window asks for a page at 112k. The
point is late because a stable prefix is cheap to carry through a provider
cache, while rewriting the conversation head is paid in full; the window still
keeps a reserve for the answer and the next round.

A row is not stopped by a count, a bill, or an estimate. The loop had four of
those -- `rounds`, `budget`, `plan`, `ceiling` -- and each one was a number a
machine wrote about work it could not measure, paid for with a keypress the
human made without knowing what the next round would do. The knob that remains
is the window: `w` and `W` move it, `trigger` sets the share the history folds
at, and the fold point is the product of the two.

`plan <n>`, `rounds <n>`, `budget <n>`, `fold <model>` and `timeout <n>` are
gone, and the file that named them is read by a launch that ignores what it
does not know. The harness no longer asks a row to price itself or retries an answer without a plan. The first message is the work and its answer is the answer.


A command still has a bound, because a shell command can run for a day:
`COMMAND_LIMIT` is ten minutes, hard-coded, and it kills the command rather
than the row.

### The node state machine

A node is `Queued`, `Running`, `AwaitingInput`, `Paused`, `Done`, `Failed`, or
`Cancelled`. `Running` is composite: it executes, drains steering at a boundary,
and waits on its children. Two hard guarantees: steering injects at a boundary,
never mid-token; a paused node's frame and the queue are persisted outside the
model context, so "do not forget" is a system guarantee. A parent finishes only
when every child has settled or is paused waiting for the human: a child that
spent its rounds is not work the parent is still doing (ADR 61).

A row is not stopped by its round count, and a row that stops leaves a line.
The stop that used to exist here bought one more round to say what it was for
and then ended a row that was still working; what is left is the human's key
and the line the row writes when it settles.

### Editing the queue: take and place

An unexecuted node is not edited in place. It is **taken** into the hand as a
`Request` (`take(id)`), the human edits that value, and **places** it back
(`place(request, position)`). One model covers append, insert and reorder: a
`Request` is a task not yet placed, carrying a `Form` (`Task` or
`Steering`) and an optional target; a `Position` says where on a level it lands
— `After` the focus (the deliberate move a taken request is placed with),
`Last` at the end (what append means), `Now` before everything on it — and which
level that is comes from the aim rather than from the variant. Two variants do
name a level of their own: `Into(id)` for a part inside that parent, and `Root`
for a row or a topic that belongs at the root whatever the aim says. `a` and `i`
read one place from its two ends — the back and the front of the aimed level —
so on a topic they land among its parts, after the cursor's part and at the
first place, and at the root they land beside the cursor's row; `u` steps the
aim out to the level above, which is what puts either of them beside the topic
instead. Placing looks at what was placed: `a` and `i` move the cursor to the new
task, `n` leaves it on the whole the part belongs to. Placing also refuses a
title with nothing in it (`QueueError::Empty`), because a row with no text costs
a request with no question in it and reads as nothing on the next run: Enter
on an empty prompt keeps the queue as it was and says what is missing. There is
no separate draft type; the request is the disassembled node. The hand holds one
request at a time, so attention stays single-thread (ADR 11). `t` takes, `Enter`
steps into a topic, `a`/`i` place it, `Z` puts the last move back.

Placing is not starting. Words a human writes land **held**: the row stands
where they aimed it, wears `⋄` rather than the `◌` of a row the runner is about
to lift, and nothing is spent until they press `␠` — which is also how a
paused row goes on, so one key means "let this row work" and the row's own word
says which reading applies. Composing a list is the one moment the human is not
ready to pay for it, and a row that runs before the list around it is arranged
is a row they cannot arrange. `!` resumes the work that had already begun -- a
paused row, or a question left waiting -- and opens the place it sits in,
without touching the held `⋄` rows the human wrote and has not started: those
still wait for their own `␠`, so `!` spends nothing on a batch nobody asked to
start. Work the runner writes does not wait: a follow-up a settled row leaves, a part a
task is being divided into, are rows of work already under way, and a part
holding for a keypress nobody is standing at would park the line it belongs to
with nothing on the screen to say why (ADR 73).

A topic that receives a row opens for it — a held place hides everything inside
it, and a place that says "done" is not looked at at all — but opening is not
running, so the line says nothing about a run it is not making.

A lift changes a place and nothing else (ADR 80). A row at work goes on
working while it is carried and after it lands, because a round's entries name
the task and not the level it stood on; a stopped row lands stopped; `t`, `a`,
`␛` and `Z` never start or stop anything. Nothing is refused, so a lift cannot
leave the queue half changed, and a row a human wrote stays held wherever it is
put down — moving a list is not releasing it.

Moving a task is not the only way to change its words. `r` rewrites the
objective where it stands, queued or running: the node keeps its place in the
list and its completed work, and a running loop is told to re-plan around the
new objective at its next boundary. Taking it into the hand instead would move
it and throw away what it had already done, which is the wrong price for a
change of words.

### The runtime operations

- **Follow-up** appends a new node; **steering** annotates a queued or running
  node and drains at the round boundary (ADR 10).
- **Preempt** pushes an urgent node, saving the running node's frame and pausing
  it. **Hold** pauses without an urgent successor; **run** puts a paused node
  back in line (`Queued`, frame kept), or lets go of a row that has just been
  written and is still held — only the runner dispatches, so a row marked
  `Running` by anyone else is one the runner never looks at again. **Start from
  here** (`!`) is the same door for a row and every row after it, which is how a
  list composed in one sitting begins.
- **Take** changes only where a row stands (ADR 80): a row at work is lifted
  and goes on working, a held row stays held, and nothing is refused, so a
  refused lift cannot leave a queue half changed. A written row is already
  waiting, so a list still being composed is moved without spending anything.
- **Rewrite** retitles a node in place -- a queued node's words are the whole
  objective, a live one is also steered; **cancel** stops one, and on a settled
  one it forgets the row; **retry** queues a finished one again.
- A sentence whose row settled while it was being typed is refused by the row
  and kept by the surface as a task one `Tab` and one `Enter` away: the aim is
  gone, and retyping is the human paying for a race they did not run.
- An agent confirmation is a state (`AwaitingInput`), not a new task, so it never
  swallows queued work.

### One queue, several holders

The surface and the runners are the same log. `Queue` is a handle over one
tree behind a mutex, so the surface edits what the runners drain and neither
holds a copy (ADR 17). A launch forks one runner per work line: a topic is a
line, and the bare rows under the root share the default line. Each runner
claims a row whose line nobody holds, then keeps that line until the row
settles, so two topics progress together while a topic's own parts and two
loose root rows stay in their old order (ADR 89). The runners share the queue,
log, ledger, gauge and an `Arc` of the provider; each has its own conversation
state and points its tools at the tree of the line it is carrying. A topic's
rows write its own worktree, so lines never wait on a write lock; the root
line is serial with merges. `serve_lanes` waits on a `watch` channel when no
line has work, so an empty queue is a state and not the end of the process. A
provider that refuses fails the node, not the log: the queue's other lines
still run, and the failed badge is what the human retries.
### Folding is a projection

The log is the full append-only record. `view(entries)` hides what a later page
covers, and the source is untouched: the queue lives outside the model context,
so no projection can drop it (ADR 7). When the context reaches the fold point --
seven eighths of the window by default -- the status line asks the row for a
short `carry` page. The row writes it in an answer, the loop stores it as a
`Role::Fold` entry with the `covers` range it stands in for (ADR 16), and keeps
the newest work readable. No second model call is made. A page heavier than the
rows it would replace is refused; a page that replaces nothing is not taken.

`pearl_context` bounds one tool result when it first enters the view; older
results are never rewritten afterwards. That is the cache rule: bytes before
the new tail stay where the provider last saw them. A window the endpoint
refuses is retried under the learned ceiling by leaving whole old rounds out of
the request, one at a time; the log keeps them, and the row is told once how
many were left out. A fold is counted on the row and in the gauge, so the
report says `folded once` when a page actually replaced history.

### Edits are anchored and revertible

`Workspace::edit` requires a unique text anchor, snapshots the file before the
first change, and `revert` restores the prior state. Paths are confined to the
root (ADR 8). Several changes to one file are one call: `edit` also takes
`edits`, an array of `{anchor, replacement}`, applied in order and all or
nothing -- every anchor is checked against the file the edits before it will
have left, and one that is missing or ambiguous names itself and leaves the
file exactly as it was. A round per change re-sends the whole conversation to
learn what one read of the file already knew; the log this was read from held a
run of four edits to one file that took four rounds.

### Shell ops are revertible by baseline

Every `bash` op captures a `Baseline` of the workspace before it runs and
reports its op id -- the id is a handle in the log and in `[op N]` on the tool's
answer, not something a human has to name; `z` and the model's no-argument
`revert` take the row back instead (ADR 66). The bytes wait in a
content-addressed store in the system's temporary directory, shared by the whole
ledger, so an unchanged file is written once for the run and each op keeps a name
and a length per path (ADR 32). A file that has not changed since it was last
read is recognised by its modification time and length rather than read again,
and a mark stamped
inside the current second is never trusted: 90 ms cold, 1.9 ms warm for the 275
files of this repository (ADR 35). Pearl's own state -- the log, its claim, a child's log, the
per-op scratch -- is named where it is opened and left out of every capture and
every copy, so an undo cannot rewind the conversation that recorded it (ADR 31).
The shell is the platform's own -- `sh -c` on Unix,
`cmd /C` on Windows, with the command carried in a batch file where cmd's own
quoting rules make argv unusable (ADR 19). The command's output is captured
through a per-op file and reaches the model, so the compiler is the feedback
channel (ADR 13). A long output is cut at the last whole character its byte
budget affords, never inside one.

### Work lands as it happens

Every write lands as it happens and a row's writes are taken back together, so
no step waits for a confirmation. `Runner::step` drains one queued row at a
time; a topic is a work line whose parts stay serial, and two topics can run
alongside each other. Every write is recorded as one revertible op with its
before-snapshot, so one undo puts the row's tree back.

Every topic owns a git worktree from its first row, cut from the user's
current branch and kept under the repository's common git directory, so it
never appears in `git status` or in a tree a `ci/` subtree check walks. A topic
row writes there with no write lock and no scratch-only policy; the root line
writes the launch directory on the user's current branch. Before a topic row
starts, the worktree reads the current branch and merges it in if it moved; a
conflict opens a resolve row at the front of the topic and the row waits for
it. When a row ends, committed or failed, any change is committed on the
topic's branch and a merge is queued for the main line. When the main line has
no root row to run, it takes the oldest queued merge, merges the branch, and
runs a resolve row at the root when the merge conflicts. Dropping a finished
topic is a final check: a clean worktree whose branch is already merged leaves
at once, a dirty one is refused with the uncommitted work named, and an
unmerged one stays marked `merging to drop` until its last merge lands and the
check passes. The launch requires its root to be a git repository top level; a
plain directory or a subdirectory of another repository is refused before
anything runs.

### An aside is not work

A side question (`b` on the surface, `Runner::btw` in the loop) is answered
against the log read-only and returns to the surface without entering the
queue or the log. It is a single loose node with a three-state life, held
outside the tree until dismissed (ADR 14).

### The sandbox is the OS's own primitive

`Policy` is `ReadOnly`, `ScratchOnly`, `WorkspaceWrite`, or `Full`. A topic
row runs `WorkspaceWrite` in its own worktree, and the root line runs it in the
launch directory: there is no shared tree for two lines to contend over, so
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

The ground also says which tool each kind of work belongs to: commands already
run in the root, so a `cd` prefix is never needed; reading a file and finding
text belong to `read` and `search`, which skip the workspace baseline every
shell command pays, and a read of an unchanged file answers in one line the
second time; writing belongs to `write`, not a shell redirect. The tool
descriptions said why and the log showed the model reaching for the shell
anyway -- 430 of 1190 commands on this repository's own log were a `grep` or a
`sed` the tools answer cheaper, and nearly every command opened with a `cd` the
working directory had already made true -- so the rule moved into the words the
task is born with, where pi puts its own: `Use read to examine files instead of
cat or sed`.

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
`dist`, `.cache`), capped at 200 matches and 32 KiB with the rest counted. The
same scope is read by a baseline and by the copy a child gets, so what cannot
be found is also not captured or copied. A person can put one ignored path back
with `X` and a typed path; the first line carries `scope+N` while that many
exceptions stand (the default needs no furniture) (ADR 59). It matches text,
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
