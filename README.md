# PEARL

**P**ause, **e**dit, **a**sk, **r**esume — **l**ive.

A queue-centric agent development environment in Rust. You shape a visible,
editable task queue while the agent works; your attention stays single-thread
while execution runs in parallel underneath. The code is the agent's to write
and take back; the queue is yours to edit.

## The promise

- A task queue that is a tree in data and a single-focus flat list in view, with
  the focused task's report beside it — you read what the agent produced while
  you shape the next task, and while it works the pane names what it is doing
  and counts the round in hand in the column where its bill will land.
- Take a node into the hand, edit it, place it back: steering, follow-up,
  preempt, hold, and nesting as queue operations the system guarantees, persisted
  outside the model context so fold cannot drop them.
- Every operation class — edit, write, shell — runs confined and can be
  taken back, on macOS, Linux, and Windows alike
  ([below](#every-write-can-be-taken-back)).
- One provider interface; DeepSeek first, any OpenAI-compatible endpoint by URL.
  `:` switches the model, the thinking effort and the fold window while the work
  runs — the next request carries them, and a status line says what is in force.
- A log that outgrows its window is folded by the row itself: it writes one
  page -- what it established, what it tried, what is left -- and the page is
  what the next request carries. No second model call, and nothing folded
  away that the log does not still hold.
- A side question (`b`, the `/btw` move) answered beside the work, entering
  neither the queue nor the log.
- Work lines run in parallel: a topic is a line of its own, and the bare rows
  under the root share one more. Rows inside a line stay in order. One line
  writes the tree at a time; a line that needs to write says it is waiting for
  the write lane and goes on with the same round when it gets it (ADR 89).
- A topic in a git repository can stand in its own worktree with `o`; `O`
  queues one row that lands it. The tree is marked `✚⌁`, keeps its own undo,
  and only a machine-checked landing crosses back into the main tree (ADR 95).

## Every write can be taken back

An agent that can edit your files can also run a shell, and the shell is where
the undo promise usually ends: an edit can be hooked, but a command is arbitrary
code. Most tools pick one — confine the shell, or snapshot the edits — and the
guarantee stops at the boundary of whichever they picked.

PEARL keeps both guarantees for every operation class, on all three operating
systems, with nothing for you to install:

- **Confinement** is the OS's own primitive: Seatbelt on macOS, Landlock on
  Linux, an AppContainer inside a kill-on-close Job Object on Windows. No VM,
  no FUSE, no kernel extension.
- **Revert** is a before-image: edits keep a per-file snapshot; every shell op
  captures the tree on both sides and keeps the paths it changed; a child's
  files land as one op. `z` takes the focused row's writes back together,
  newest first — changed files go back, created files are removed, deleted files
  return. A path changed since the row wrote it refuses the whole undo and names
  the path, whether a write or a command made it. The bytes wait on disk under
  content-derived names, so a long run keeps one copy of each unchanged file
  instead of one per command, and pearl's own log is never part of an undo.
- **Fan-out**: the model splits a task with `subagent`; the children run at the
  same time in their own copies and their answers come back in the same round.
- **One writer of the tree**: a line that is not writing works in its own
  scratch, where the operating system lets it build and test but not touch the
  tree. A call that needs the tree takes the write lane inside its round; the
  row says it is waiting, then carries on without being re-asked (ADR 90).
  Fan-out children are outside this lane: they write copies and land by
  fingerprint.
- **Visibility**: the status row shows the window's fill and its fold count
  while work runs, so a fold is never a silent forgetting.
- **Reach**: `z` takes the focused row's writes back from the keyboard and says
  how many paths came back; the model has the same move through `revert`, with
  no op to name. Neither waits for a round to finish.
- **Independence**: a row owns its before-images, so taking one row back never
  touches another's, and a path written after that row refuses the undo.
  Subagents run at the same time, each in its own workspace copy, so one child's
  revert cannot reach another's tree (ADR 15).

**Nothing is approved.** There is no diff to sign and no confirm step to
dismiss: the work lands as it happens and `z` takes it back. Approval asks for
attention at the moment it is cheapest to give and least useful; a revert asks
for it only when something went wrong. The automatic check is the tests, what
the human reads is the report, and the gate is the undo (ADR 48).

The price is stated, not hidden: a command pays for a second tree walk to learn
which paths it touched, a row's writes come back newest-first, and a path
changed after the row wrote it refuses the undo. Effects outside the workspace
— a network call, a system setting — are confined, not rewound.

## The story

<!-- STORY SLOT: a vivid, universal scene goes here; comic panels later. -->

The IDE grew big, and then the agent grew big, and the IDE was left hollow. Two
giants now share one desk and fight for one pair of eyes. You used to hold the
whole program in your head; now you hold a prompt, and wait, and the waiting is
where the flow breaks. You tab between runs to feel busy, and the busyness
is the opposite of flow. What you wanted was never two windows. It was one
thing, small, that holds the loop while you keep your hands on it: a queue you
can edit while the agents run, one cursor for your attention, many hands for the
work, and every write something you can take back. PEARL is that small thing.

## What it is not

- Not an editor view: the agent generates the code; you shape the queue.
- No LSP: the compiler is the feedback channel, not a language server you install.
- No parallel attention: subagents are many hands under one queue, but you tend
  one focus.
- Not a container: the boundary is a copy, a confinement you can see and kill.

## Install

A release tag publishes one raw binary per platform on the [releases
page][releases] — `pearl-vX.Y.Z-aarch64-apple-darwin`,
`-x86_64-unknown-linux-gnu`, `-x86_64-pc-windows-msvc.exe`. Download it, make it
executable if your system cares, and run it. Nothing else to install.

[releases]: https://github.com/OverbearingPearl/pearl/releases

To build from source, PEARL's CI is the shared `ci-rust` suite, pulled as a
subtree and bootstrapped:

```sh
git subtree add --prefix=ci https://github.com/OverbearingPearl/ci-rust main --squash
ci/bootstrap.sh
make lint
make test
```

```sh
cargo build --workspace
cargo run -p pearl-agent                # the surface
DEEPSEEK_API_KEY=... cargo run -p pearl-agent -- run "summarize this repo"
```

`pearl` with no argument opens the surface, because the surface is the program:
a flat list you edit by keyboard: `a` appends a task, `t` takes one into the
hand keeping whatever it is doing, `a`/`i` places it after this row or at the
front of its level, `r` rewrites a live
task's objective in place, `s` steers the running one, `n` nests a part, `␠`
pauses or starts it -- a row you have just written is one of those, and on a
topic it starts or stops the parts inside it without touching what is already
running -- `!` starts
from the focused row on, whether that is a resumed list or the batch you have
just written, `c` cancels it, `/` asks beside the work, and `q` leaves.
A prompt holds a paragraph: `⇧⏎` breaks the line (or `M-⏎`, `C-j` in emacs),
`Tab` gives the keys back to the queue while the words wait, and `Esc` puts a
draft down. `y` copies the focused task -- its words, its notices, its answer
-- to the clipboard.
Keys are ASCII. With an input method in full-width punctuation `:` arrives as
`：` and is not a key: make it half-width, as for every terminal program.
PEARL does not guess an input method's state, and adds no full-width aliases.

`pearl run` is the one task you fire and forget; `pearl queue` is the same
surface as the default, kept as a name. `-C`/`--root` names the tree the tools
read and write in, and a relative `--log` lands in it: `pearl -C ../other`
works on another project without the shell standing in it, which is what a
script driving two directories needs. `--log` names the file either entry point
writes: the surface keeps the conversation it carries in
`pearl-log.jsonl` in the root unless it is told otherwise. A file named with
`--log` must already hold a conversation -- a name is a promise the file is
there, and a typo or the wrong tree is said out loud rather than answered with
a new conversation in a place you were not looking -- and only `--fresh` begins
one at that path. That file is every run in that directory replayed on the next
request -- so a second window, a driven test, or a human starting clean passes
one of its own rather than shares the human's. A launch carries on with what
the directory left: the list and the conversation come back, with every
unfinished task held so nothing starts itself. Put the cursor on the row where you want to pick up
and press `!`: that row and the rows after it go on, the earlier ones stay held,
and the surface says how many rows it let go. `--fresh` begins again on purpose
and writes the mark that puts the older runs out of the request's view. The file
before the mark is kept beside it, named after it, and the launch says where, by
its absolute path: a `--log` on that file is the run the fresh start left behind.

`--allow-network` opens the network for one launch: the shell the agent runs
may reach past this machine, and nothing else about the boundary moves -- writes
still land only under the workspace and the scratch roots. It is not a setting,
nothing remembers it, and no task can ask for it; the flag is forgotten when
the process ends, and a launch that carries it says so where you read: `net:on`
in the header beside the write boundary, a sentence in the ground the model is
born with, and the launch mark in the log. Without it the sandbox keeps what it
always kept: on macOS the loopback, on Linux and Windows nothing at all, which
is the price of primitives that cannot name an address (ADR 87).

A task placed on the surface waits for `␠`: composing a list is the one moment
you are not ready to pay for it, so a row you write stands where you put it,
wearing `◇`, and starts when you let it go. The process runs one runner over the
same queue, so a row begins the moment it is released and the list stays
editable while it works, with a badge telling you what it is doing. `!` releases
the focused row and every row after it, which is how a list written in one
sitting starts in one keystroke. The launch endpoint is chosen on the surface: the address list offers
what the config already names, every machine `~/.authinfo` holds a key for
(completed with the path its house publishes), and the bases the houses
publish, so a deployment already paid for is one press away. A house's own key
in the environment (`DEEPSEEK_API_KEY`, `OPENAI_API_KEY`, its name in capitals)
counts too, and it wins over the file for the run that set it. A typed address
may be the whole request URL or only the base, with or without `https://`; a
public house is only spoken to over https, and another API's path is read as
chat with a notice, because PEARL speaks one protocol. `PEARL_BASE_URL`
overrides the choice for a local model or a scripted start.

`PEARL_EVENT_LOG=/tmp/keys.log` writes one line per event the surface read
(`key Char('q') NONE`, `paste 11 chars`), for the reports that cannot be
answered by reading the code -- a terminal, an input method, and a keymap
disagree about who saw a keystroke, and this says which.

## Two architectures

The layers, and the direction a `use` may point:

```mermaid
flowchart TD
    gwt[pearl-gwt: the `gwt!` story macro<br/>and the room a story runs in] --> core[pearl-core: the queue]
    core --> log[pearl-log: log + projection]
    log --> adapters[pearl-provider / pearl-tools]
    adapters --> product[pearl-runner / pearl-tui / pearl]
    editors[pearl-text / pearl-emacs / pearl-vim:<br/>the draft editors] --> product
```

The flow of intent and the flow of events:

```mermaid
flowchart TD
    human[you: edit the queue] --> queue[task queue]
    queue --> scheduler[scheduler / event loop]
    scheduler --> runner[runner]
    runner --> provider[provider]
    runner --> tools[tools, sandboxed]
    provider -. events .-> queue
    tools -. events .-> queue
    queue --> store[log store]
```

You never talk to the runner directly; you shape the queue, and the queue
drives the loop. Results flow back as queue status events.

## The family

PEARL ships as small crates, one repository each. The product is built from
the first group; the editors and the test suite are separate so a host can
take just one of them.

| Crate | What it is |
|-------|------------|
| [pearl-agent](https://crates.io/crates/pearl-agent) | the product: queue + surface + runner |
| [pearl-core](https://crates.io/crates/pearl-core) | the task queue |
| [pearl-log](https://crates.io/crates/pearl-log) | the append-only log, folding as projection |
| [pearl-provider](https://crates.io/crates/pearl-provider) | one interface over an OpenAI-compatible wire |
| [pearl-runner](https://crates.io/crates/pearl-runner) | the loop that drains the queue |
| [pearl-tools](https://crates.io/crates/pearl-tools) | read, edit, write, and a confined shell |
| [pearl-tui](https://crates.io/crates/pearl-tui) | the single-focus surface |
| [pearl-text](https://crates.io/crates/pearl-text) | characters, caret, and the edit vocabulary |
| [pearl-vim](https://crates.io/crates/pearl-vim) | vim's keys as a state machine |
| [pearl-emacs](https://crates.io/crates/pearl-emacs) | emacs's keys as a state machine |
| [pearl-gwt](https://crates.io/crates/pearl-gwt) | Given-When-Then stories |
| [pearl-keys-playground](https://crates.io/crates/pearl-keys-playground) | try the three key styles in a terminal |

The editor crates build on `pearl-text`; the product builds on all three of
them. Nothing in the family reaches back into the product, so a library stays
usable without it.

## Reading on

| Document | What it holds |
|----------|---------------|
| [AGENTS.md](AGENTS.md) | How work lands: process, commits, stories, layers |
| [docs/architecture.md](docs/architecture.md) | The units, the layers, the mechanisms |
| [docs/glossary.md](docs/glossary.md) | The words this design uses |
| [docs/roadmap.md](docs/roadmap.md) | The promises and the acceptance that proves them |
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | The settled decisions |

## Development

`make lint` is the gate; `make test` runs the stories. Every test is a
Given-When-Then story that fails without the feature. See [AGENTS.md](AGENTS.md)
for the discipline.

## License

MIT.