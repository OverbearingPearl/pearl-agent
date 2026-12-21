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

## The surface

`pearl` with no argument opens the surface, because the surface is the program:
a flat list you edit by keyboard. Every row belongs to a fixed **work line** —
a git worktree, a branch and a base commit. Rows on one line run one at a time;
two lines run beside each other. The default line is the launch directory on
its current branch. A row's end commits its changes on its line's branch;
merging, rebasing or removing a worktree is plain git.

- `a` adds a task just after the focused row (at the end when nothing is
  focused); `i` puts one at the front of the list; `r` rewrites a live
  objective; `s` steers a queued or running row, or answers a waiting question.
- `␠` pauses or starts a row. A just-written row waits in `⋄` until released.
- `!` lets every stopped row go on: paused rows and waiting questions resume,
  while `⋄` rows you wrote and never started stay where they are.
- `c` cancels a live row; on a finished row it withdraws it from the list. The
  line's branch and worktree are untouched: no branch is deleted and nothing is
  merged for you. `q` leaves at once when nothing is running, starts a graceful
  stop while a row is in flight, and a second `q` forces the exit.
- `⇧⏎` breaks a paragraph (`M-⏎`, `C-j` in emacs); `Tab` gives the keys back to
  the queue while the words wait; `Esc` puts a draft down.
- `y` copies the focused task — words, notices, answer — to the clipboard.
- `v` reads the focused task's whole request; `T` shows its reasoning; `f`
  shows the files git says the row touched; `1|2|3` chooses the panes; `d`
  opens telemetry; `?` lists the keys.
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
use `y`, which sends clean text to the clipboard — the terminal's drag-to-select
is a fallback on most terminals once mouse capture is on, and may need a
modifier such as Option or Shift. A plain click does nothing: focus moves only
by keyboard or wheel.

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
current surface (`--part all|screen|report|list`). `-C`/`--root` names the tree the tools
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
