# Keys and launches

A release tag publishes one raw binary per platform on the [releases
page](https://github.com/OverbearingPearl/pearl-agent/releases) —
`pearl-vX.Y.Z-aarch64-apple-darwin`, `-x86_64-unknown-linux-gnu`,
`-x86_64-pc-windows-msvc.exe`. Download it, make it executable if your system
cares, and run it. Nothing else to install.

To build from source:

```sh
cargo build --workspace
cargo run -p pearl-agent
DEEPSEEK_API_KEY=... cargo run -p pearl-agent -- run "summarize this repo"
```

## Naming: line, branch, worktree

A **line** has two required pieces of metadata -- a git repository root and a
git branch -- and one optional piece, a git worktree:

- `line:rust` / `⎂ line:rust`: the line's name; the default line is named after
  the launch repository directory.
- `branch ⎇ main` / `branch:pearl/auth`: the Git branch the line is bound to.
- `wt ▣ /path`: the linked worktree, when the line owns one.

A line with no worktree is a **baseline**: its rows run in the repository's own
checkout and commit directly to its branch. A line with a worktree is a
**workline**: its rows run in that linked worktree, and its committed work
merges back into the baseline of the same repository. A line whose repository
root is the launch directory is the **default line** (the default baseline, or
a forked default workline); every other line in a superproject is a
**submodule line**, at any nesting depth and whether its checkout sits inside
or outside the superproject directory.

Automatic rules remove most manual line work:

- Launch discovers submodules recursively (nested and out-of-tree included)
  from git's own `.gitmodules` data. Each discovered submodule gets one
  worktree-free baseline on the branch its checkout currently has checked out.
  A baseline is never reclaimed, even when empty or when the submodule is no
  longer discovered. A workline that holds a row is kept; an empty workline is
  reclaimed once git proves its branch has landed and its checkout is clean.
- The surface never retargets a task: `a` puts the row on the line under the
  cursor and nowhere else. The runner routes a row whose text names another
  line when the row starts:
  - Routing is free in every direction -- baseline to baseline, superproject
    to submodule and back, sibling to sibling, cross-repository and workline to
    baseline -- with one rule: a dispatch never lands on a workline (ADR 201).
  - A task naming one baseline is moved to that baseline and the row says so.
    A task naming two or more baselines is fanned out into one row on each
    named baseline; the original row settles with `split into N lines: ...`.
    A task naming only its own line leaves the row where it is, and the origin
    checkout's own paths keep the row on its line (ADR 195).
  - When every row dispatched by a line has settled, that origin line opens one
    continuation row that reviews their answers (ADRs 192, 199). If the
    continuation's answer ends with a `next` move, the origin line opens an
    ordinary row for it and the chain can ping-pong. A move that repeats work
    already in the chain stays an offer, and a dispatch onto a line the chain
    already visited is a no-op; no round or token cap stops the chain
    (ADR 201).
  On a workline forked with `L`, or on a row already dispatched, the text runs
  exactly as written -- naming several baselines never blocks sending. A row
  still never writes into another repository.
- A merge row is a git merge hosted on the target baseline; it is never a
  dispatch continuation and does not start a ping-pong.
- A running line does not fork by itself: adding a task to it appends to its
  serial queue, as on any other line. Parallel work is asked for with `L`, or
  with `l` + `L` on the line to fork.
- `Tab` cycles the queue between all lines, non-empty lines and lines with a
  running row; the default line and the cursor's line stay pinned in every
  view. `l` opens the line picker to jump the cursor to a line's header
  (`Enter`), move the focused row (`m`), copy it as a held carrier (`c`) or
  fork the line under the cursor (`L`) and start typing there. Outside the
  picker `L` forks a numbered sibling from the line under the cursor and opens
  the add draft. Naming and worktrees stay lazy: the UI never runs git.

## The surface

`pearl` with no argument opens the surface, because the surface is the program:
a flat list you edit by keyboard. Every row belongs to a fixed **line** — a git
repository root, a branch and an optional linked worktree. Rows on one line run
one at a time; two lines run beside each other. A baseline runs in the
repository's own checkout and commits directly to its branch; a workline runs
in its linked worktree and merges back into the baseline of its own repository.
A row commits through Pearl's commit tool on its line's branch; the runner syncs
and merges a workline through that same commit tool, so the repository's
commit-msg hook judges every commit. When a commit call omits its message, the
tool asks the active model to write one from the diff and recent history; an
explicit message still overrides it. Worktree removal stays conservative.

- `a` adds a task on the line under the cursor -- the header names its line, a
  row names its own -- just after the focused row when the cursor rests on one;
  `i` puts one at the front; `r` rewrites a live objective; `s` steers or
  answers; `o` opens the oneshot picker (model, effort, window, ttl, typed
  round, fresh-token and spend ceilings -- the spend ceiling only when a cost
  unit is known -- all ceilings starting at `∞`, the flow fixed aggressive,
  then the task).
- `Tab` cycles the queue through `all lines`, `non-empty lines` and `running
  lines`; the queue's rule names the current view (`view:all lines`) and its
  right-hand hint carries `Tab view` beside the keys that move the queue,
  because nothing else on the surface prints it -- the row leaves Tab out,
  since it changes the shape of the list rather than the focused row. The
  default line and the
  cursor's line stay pinned, so the focused row never disappears under the
  cursor. With a draft focused, `Tab` parks the draft and takes the keys to
  the queue; `Enter` returns to the words, and while the draft is parked `Tab`
  still cycles the queue view.
- `l` opens the work-line picker (a reusable `pearl-tui` Chooser). Every row
  shows its owner (`default`, `yours`, `pearl`), state counts (running,
  runnable, held, settled), `settled/total row(s)`, branch, worktree, first
  question and a plain `git merge <branch>` hint; its owner prefix is the only
  marker, with no `*` target column. `Enter` puts the cursor on that line's
  header, so new tasks join it, `m` moves the focused row onto it (queue
  membership only; commits stay on the old branch), and `c` copies the focused
  row onto it
  as a held carrier. A running row cannot move. The copied carrier names the
  gap the answer left, pointed at its source by `carried_from`; the source
  keeps its line and its worktree, the carrier reads the source's line as
  context, and nothing is paid until `␠`. `L` in the picker forks the line under
  the cursor and opens the add draft.
  Navigation follows the chosen keyboard style: plain arrows/PgUp/PgDn,
  vim `j/k` and `C-u/C-d`, emacs `C-n/C-p` and `C-u/C-d`; Home/End jump.
- `C` jumps to the newest row carried over from another line: it pins that
  line, puts the cursor on the copy, where `␠` sends it and `c` drops it. A
  carrier that was already sent still answers, so the key does not go dead
  after `␠`.
- `L` forks a numbered sibling from the line under the cursor (`rust-2`,
  branch `pearl/rust-2`, `wt:pending`) and opens the add draft on it: `L`, the
  words, `⏎`. A line with no rows has nothing to act on yet, so the second key
  would only be `a`. A draft that was put down with `Tab` keeps the caret: the
  line is still made and announced, and the notice says the draft is waiting.
  The runner creates the linked worktree on first run, never on the UI thread.
- When several lines exist, one strip above the queue fills the available width with the most
  active lines (running, runnable, historical activity, then most recent) with compact counts
  `◉running ◌runnable ⋄held`, and the tail `+N more · l list`. Colour is state,
  not identity: green = at least one running row, yellow = runnable rows
  waiting, dim = idle, neutral = held. Grouped task rows do not repeat the line
  tag. very many lines collapse to
  `lines +N more · l list`. Below it, the queue shows line groups whose headers
  are selectable rows (`❯ ▾ ⑂ line:rust · ⎇ main · ▣ /work/rust · N row(s)
  serial queue` when the cursor rests there, `  ▾ ⑂ ...` otherwise), with their
  task rows hanging off it under a `↳` that stands in the header's `⑂` column
  (`❯   ↳ ● title`, the `↳` under the header's `⑂`). A queued row the
  dispatcher passes over says why on its own tail — `line is busy`,
  `waiting on its parent`, `waiting on the source line` — from the same test
  that sets the dispatch order, so the phrase and the turn cannot disagree
  (see **wait reason** in `docs/glossary.md`). `Tab` cycles `all lines` (every group on
  one screen), `non-empty lines` (groups holding rows) and `running lines`
  (groups with a running row), while the default line and the cursor's line
  stay pinned. The footer names the current view. `l` opens the full scrollable
  picker with `[x-y/N]` range, and the `+N more · l list` tail means the rest
  is one keystroke away.
- The top status bar keeps global readings only (model, effort, flow, window,
  tool-result ttl, live lane count, key style, the latest round's cache share,
  memory, balance, spend); it does not repeat worktree/branch/line. `t` cycles
  the ttl and `N` cycles the lane count; `: ttl <n>` and `: lanes <n>` name a
  value directly. Both take effect on the next poll or fold, without a
  restart, and `S` keeps them with the other settings.
  Those live in line group headers (`❯ ▾ ⑂ line:rust · branch ⎇ main · wt ▣ ...`)
  and the report.

## Flow modes

The status bar shows the flow mode beside reasoning effort as `aggr(A)` or
`caut(A)`; `A` toggles it directly. Changing model (`m`), effort (`e`) or flow
(`A`) flashes that header item inverted via the shared `pearl_tui::Flash`
component, blinking it three times: each lit beat lasts one second with half
a second of darkness between beats, so the whole flash lives four seconds (the
uppercase model picker `M` does not flash).
`:mode aggressive` (default) runs without a human: it asks the model to start
concluding from round 16, answers the row's own `ask` and `request_image`
calls, and tells the model not to hand a decision back. An ordinary answer's
first `next` move opens the next row on the line; a move that repeats work
already in the chain stays an offer (ADR 201). `cautious` halves the round
budgets to 16, leaves every `next` move as an offer, and waits for the human to
answer questions. Neither mode changes where a task lands: `a` puts the row on
the line under the cursor either way, and `L` and `l` remain available. The
mode is saved with `S`. `L` flashes the new `line:<name>` badge inverted in the
queue's top-left, blinking three times over four seconds.

`o` opens a oneshot row: fixed to the aggressive pace, but it must settle
inside its own row, opening no new rows and dispatching nothing except its
merge back to the baseline. The picker takes model, effort, window, ttl and
three typed numeric ceilings -- rounds, uplink fresh tokens with cache
excluded, and spend only when a cost unit is known from settings, the live
balance or a rate card. Every ceiling starts at `∞`; `0`, a negative number or
an infinity word (`∞`, `inf`, `infinity`, `unlimited`, `none`, `-`) mean `∞`.
Rounds and tokens are positive integers, spend is a positive decimal (up to
nine fractional places) with its unit, and invalid input is refused and stays
in the prompt. With infinite ceilings the row finishes by itself or fails on a
provider or network error; no harness limit interrupts it. Spend is compared
only in its own unit and never converted.
- One line belongs to exactly one git repository. A baseline line runs in that
  repository's checkout; a workline cuts its worktree from the same
  repository's HEAD and merges back into its baseline. A superproject line
  never stages or commits a submodule gitlink and refuses file-tool writes
  inside it, so work in a submodule belongs on that submodule's own line
  (discovered recursively, including nested and out-of-tree submodules). A
  row that names one is dispatched there by the runner.
- The commit tool commits only the paths the row actually changed. Unrelated
  dirty files in the human's checkout are never swept into a row's commit.
  It writes the commit message through the model when the call does not supply
  one, so sync, merge and ordinary commits never fall back to a bare
  `Merge branch ...` subject. A commit whose subject repeats the one on top
  is refused: the row is told to name what this call adds, or to make the
  change in one commit. A merge or rebase in progress is exempt, since its
  message is the one the merge asks for.
- `␠` pauses or starts a row. A just-written row waits in `⋄` until released.
- `!` lets every stopped row go on: paused rows and waiting questions resume,
  while `⋄` rows you wrote and never started stay where they are.
- `c` cancels a live row; on a finished row it withdraws it from the list.
  When that row held the cursor, the cursor stays on the same line: the next
  row on the line, else the previous one, else the line's header. The line's
  branch and worktree are untouched: no branch is deleted and nothing is
  merged for you. `q` leaves at once when nothing is running, starts a graceful
  stop while a row is in flight, and a second `q` forces the exit.
- `⇧⏎` breaks a paragraph (`M-⏎`, `C-j` in emacs); `Tab` gives the keys back to
  the queue while the words wait (or completes a path under the caret); `Esc`
  puts a draft down with its words kept. `C-c` does the same outside plain
  style; in plain style it copies the draft's own selection instead.
- `y`, with the keys on the queue, copies the focused task — words, notices,
  answer — to the clipboard. While a draft is focused, `y` edits the draft: put
  it down with `Tab` or `Esc` (its words wait for `Tab` back), then press `y`
  on the row you want.
- `v` reads the focused task's whole request; `T` shows its reasoning; `f`
  opens the list of files git says the row touched, read from the queue on
  every frame so a row still writing shows them as they land; the read screen's
  keys scroll it, `y` copies the paths one per line, and `f` again or `Esc`
  closes it (ADR 185); `1|2|3` chooses the panes; `d` opens telemetry; `?`
  lists the keys.
- Paste the path of a saved picture into `s`/`r` to stage it for that row;
  the draft says how many are attached, and `␛` drops them with the words.
  A model without image input refuses the picture. When a row says it needs a
  picture, `s` and a pasted path are the answer — words are optional. The
  model can ask for a picture but PEARL never captures one on its own (ADR 107).
- Your paste key now reaches the system clipboard whatever your keyboard.
  In plain, `C-v` (the terminal's paste) puts copied words in the draft, as
  before; in vim, `p` and `P` in normal and visual modes paste both words and a
  screenshot; in emacs, `C-y` does the same. Words go through the style's own
  register, so `yy`/`p`, `C-w`/`M-w`/`C-y` and `M-y` still mean what they
  always did, and a yank or an emacs copy inside PEARL is mirrored out to the
  system clipboard for the next paste anywhere (ADR 110, 111, 112). A picture
  off the clipboard can be PNG, JPEG, WebP or GIF. A picture is staged like a
  pasted path: same vision check, four-picture and ten-megabyte limits, and
  `␛` drop.
- `C-M-i` still takes a picture straight off the clipboard when you want to
  name the act, and `C-M-k` takes the last attached picture back off the draft
  — the one just added — leaving the words alone; press it again for the one
  before. While a picture is staged the prompt shows `C-M-i add · C-M-k drop`.
  `␛` still drops the whole draft including its words (ADR 108, 109). A
  clipboard holding no picture, or a machine without the clipboard tool, says
  so in the notice; the path paste still works.
- `B` asks the selected row's house for its balance again, ignoring the
  five-minute interval. A house with no balance endpoint stays silent; the
  known value is kept with a `~` if the ask fails.

The wheel scrolls the window it is over: over the queue it moves the focused
row, over the report it reads back and returns to the newest. With `1` (queue
only) or `2` (report only) the whole body is that window; `3` splits them again.
A wheel needs no startup flag and changes no setting. To copy a whole answer,
use `y` with the keys on the queue, which sends clean text to the clipboard. A
mouse selection is the terminal's: mouse capture is on for the wheel, so hold
Option on macOS or Shift in most other terminals to drag-select, then copy the
selection with the terminal's own key — `Cmd+C` on macOS, `Ctrl+Shift+C` in most
Linux and Windows terminals. With a draft open, `y` edits the words rather than
copying the row. A plain click does nothing: focus moves only by keyboard or
wheel.

Full-width punctuation from an input method is read as the command it looks
like when no draft is focused: `！` is `!`, `？` is `?`, `：` is `:`, `／` is
`/`, and the ideographic space `　` is the space bar. Inside a focused draft
the same characters are text and stay exactly as typed, so a Chinese sentence
keeps its full-width punctuation. There is no undo key: a finished line is a
git commit, and reverting a move, a row or its files is git (`reset`,
`revert`, `restore`).

## The command line

`pearl run` is the one task you fire and forget; `pearl queue` is the same
surface as the default, kept as a hidden alias. `pearl render` prints the
current surface (`--part all|screen|report|list`). `pearl compact` rewrites the
log without legacy list snapshots and packs text from 256 bytes up; new logs
pack such entries automatically. `-C`/`--root` names the tree the tools
read and write in, and a relative `--log` lands there: `pearl -C ../other` works
on another project without the shell standing in it.

`--log` names the file both entry points write. A named file must already hold
a conversation — a name is a promise the file is there, and a typo or wrong tree
is said out loud rather than answered with a new conversation in a place you
were not looking — and only `--fresh` begins one at that path. A launch carries
on with what the directory left: unfinished tasks stay held. `!` resumes the
work that had already begun -- paused rows and questions left waiting in the
queue -- while the `⋄` rows you wrote and never started stay held until their
own `␠`.

A `--log` on a file named by a fresh start opens the run that start left behind;
the file before the mark is kept beside it, named after it, and the launch says
where by absolute path.

The queue is kept beside the log, not inside it: `pearl-state.jsonl` (or
`<log>.state` for a log with another name) holds one checkpoint and one small
delta per change, compacted when the deltas outgrow the base. A large
conversation log keeps its index in `<log>.idx`. Both are runtime files and are
ignored by git.

## The network flag

`--allow-network` opens the network for one launch: the shell the agent runs may
reach past this machine, and nothing else about the boundary moves — writes
still land only under the workspace and the scratch roots. It is not a setting,
nothing remembers it, and no task can ask for it. A launch that carries it says
so where you read: `net:on` in the header beside the write boundary, a sentence
in the ground the model is born with, and the launch mark in the log.

Without it the sandbox keeps what it always kept: on macOS the loopback, on
Linux and Windows nothing at all, which is the price of primitives that cannot
name an address (ADR 87).

## Endpoints and diagnostics

The launch endpoint is chosen on the surface: the address list offers what
config names, every machine `~/.authinfo` holds a key for, and the bases the
houses publish. A house's own key in the environment (`DEEPSEEK_API_KEY`,
`OPENAI_API_KEY`, its name in capitals) counts too, and wins over the file for
that run. A typed address may be the whole request URL or only the base, with or
without `https://`; a public house is only spoken to over https, and another
API's path is read as chat with a notice. `PEARL_BASE_URL` overrides the choice
for a local model or scripted start.

`PEARL_EVENT_LOG=/tmp/keys.log` writes one line per event the surface read
(`key Char('q') NONE`, `paste 11 chars`), for reports a code read cannot answer
— a terminal, an input method, and a keymap disagree about who saw a keystroke,
and this says which.
