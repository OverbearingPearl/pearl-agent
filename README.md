<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-header-dark.svg">
    <img src="docs/assets/readme-header-light.svg" alt="PEARL — queue-centric agent development environment" width="640">
  </picture>
</p>

<p align="center">
  <a href="https://crates.io/crates/pearl-agent"><img alt="crates.io" src="https://img.shields.io/crates/v/pearl-agent?style=for-the-badge&logo=rust&labelColor=0B0B0C&color=0E9FD8"></a>
  <a href="https://github.com/OverbearingPearl/pearl-agent/releases"><img alt="release" src="https://img.shields.io/github/v/release/OverbearingPearl/pearl-agent?style=for-the-badge&label=release&labelColor=0B0B0C&color=FF8A2A"></a>
  <a href="docs/architecture.md"><img alt="architecture" src="https://img.shields.io/badge/docs-architecture-FF8A2A?style=for-the-badge&labelColor=0B0B0C"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-3A78FF?style=for-the-badge&labelColor=0B0B0C"></a>
  <a href="Cargo.toml"><img alt="Rust 1.101+" src="https://img.shields.io/badge/rust-1.101%2B-D43DD0?style=for-the-badge&logo=rust&logoColor=white&labelColor=0B0B0C"></a>
</p>

<p align="center"><b>English</b> · <a href="README.zh-CN.md">简体中文</a></p>

# PEARL

**P**ause, **e**dit, **a**sk, **r**esume — **l**ive.

A queue-centric agent development environment in Rust. You shape a visible,
editable task queue while the agent works; your attention stays single-thread
while execution runs in parallel underneath. The code is the agent's to write
and take back; the queue is yours to edit.

## Start

Install from crates.io:

```sh
cargo install pearl-agent
```

A release tag publishes one raw binary per platform on the [releases
page](https://github.com/OverbearingPearl/pearl-agent/releases). Download it,
make it executable if your system cares, and run it.

From source:

```sh
cargo run -p pearl-agent
DEEPSEEK_API_KEY=... cargo run -p pearl-agent -- run "summarize this repo"
```

`pearl` with no argument opens the surface: a flat list you edit by keyboard.
`a` adds a FreeHand task row, `o` opens the oneshot picker, `␠`
starts or pauses, `!` resumes every stopped row (paused rows and waiting
questions), `c` cancels a live row or drops a finished one.
Reverting is git's job: there is no undo key, because a finished line is a git
commit. The full key list and every launch flag live in
[docs/keys.md](docs/keys.md).

For a single non-interactive request,
[`pearl-chat`](https://github.com/OverbearingPearl/pearl-chat) uses the same
provider crates without opening the queue surface:

```sh
cargo install pearl-chat
pearl-chat "summarize this repo"
```

## What it promises

- A visible flat task queue editable while the runner works, with a fixed
  viewport that scrolls only when the cursor walks past an edge. Every row
  belongs to a line: two required metadata, a git repository root and a branch,
  plus one optional linked worktree. A line without a worktree is a baseline
  and runs in that repository's own checkout; a line with a worktree is a
  workline and merges back into the baseline of the same repository. The line
  whose repository root is Pearl's launch directory is the default line; every
  other line in a superproject is a submodule line, at any nesting depth and
  whether its directory sits inside or outside the superproject. Rows on one
  line run serially; lines run in parallel, two at a time by default, with `N`
  or `: lanes <n>` setting the live cap. The cursor walks line headers and task
  rows alike, and the line under the cursor is where new tasks land; `l` jumps
  straight to a line's header. `Tab` cycles the queue through all lines,
  non-empty lines and lines with a row at work (running, or waiting on a
  question for the human), pinning the default line and
  the cursor's line; a focused draft is parked with `Tab` and brought back with
  `Enter`, and while parked `Tab` still cycles the view. `l` opens the line
  picker (`Enter` moves the cursor to a line's header, `m` moves the focused
  row, `c` copies it as a held carrier, `L` forks a line), while `L` one-key
  forks a numbered sibling; names are labelled `line:` / `branch:` / `wt:`.
  Submodules are auto-discovered recursively with one worktree-free baseline
  each; dispatch follows the repository hierarchy: a line (baseline or
  workline) reaches only submodule baselines of its own repository, so a task
  naming submodules is moved or fanned out by the runner onto those baselines,
  sibling submodule baselines never dispatch to each other, and every target is
  a baseline. A launch with a surface asks first: the row stops and names every
  line it would go to, nothing on its line runs while the question stands, and
  only `y` moves or fans it out; a draft that would be split by its own shape
  opens a card listing the rows, and only `Enter` places them (ADRs 236, 244).
  Each child a fan-out puts on another line reads a note naming
  the line it owns before its words, because the whole draft is copied into
  every child (ADR 238). When those rows settle the line that dispatched opens
  one continuation that reviews their answers; a dispatch batch member never
  opens a row of its own (ADR 189). Normal task rows (`a`/`i`) currently follow FreeHand's loop: its system
  prompt (with the real tool list and bounded-inspection guidance, and the runtime
  paragraph placed last for prefix caching), an editable transcript at
  `.pearl-sessions/line-<line>/transcript.json`, bash plus Pearl's product tools, a
  `[harness]` status line after every turn, and an ending when the model replies
  with no tool calls. Oneshot rows (`o`) currently follow mini-swe-agent's loop:
  one `bash` tool, JSON observations, format-error retries and the
  `COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT` sentinel; a oneshot settles inside
  its own row, dispatching nothing and opening no rows except its merge back
  to the baseline, and is bounded by the round, fresh-token and (when a cost
  unit is known) spend ceilings the human types, all starting at `∞`. Its
  thinking effort is the row's own reading (`auto` sends no thinking field)
  and the picker steps the whole ladder the row's endpoint can say, never the
  status bar's. A
  normal row has no hidden round nudge and no automatic continuation.
  Context is a fact about the model, not a knob: the window is resolved from
  the model id -- with family and house fallbacks and provider-overflow
  learning -- and the fixed compression line is the earlier of 90% of the
  window and the window less 20,000 safety tokens. Reaching it alerts the row
  and replaces older history with a model-written summary while keeping the
  newest work; the status bar always shows the fixed window and the current
  fill, and no key or setting changes it. `a` always lands on the line under
  the cursor, running or not. Multiple lines show a coloured overview strip
  with `●running ▶runnable ○held` counts per line, and the runner creates
  each workline's worktree on first use. A superproject workline also
  materializes its in-tree submodules as local worktrees of the main checkout,
  so a family-wide task sees the complete tree inside its own line; retiring
  the line removes those submodule worktrees too. A superproject line refuses
  writes inside a submodule and commits only its own paths, never unrelated
  dirty files or submodule gitlinks. Retrying a settled row starts a fresh
  attempt: the previous attempt's rounds remain in the log as billing record
  but are not replayed into the new conversation.
- Every operation class — edit, write, shell — confined by the host OS on
  macOS, Linux and Windows; a row commits through Pearl's commit tool on its
  line's branch. The tool asks the model to write a meaningful commit message
  from the diff when one is not supplied, and the runner syncs and merges lines
  through that same tool so the repository's commit-msg hook judges every
  commit; undoing work is git's own (`reset`, `revert`, `restore`), and
  worktree cleanup stays conservative.
- Git-native runtime hygiene: on launch PEARL checks the current repository and
  every submodule against git's own ignore rules with one batched
  `git check-ignore` per repository, reads each submodule's branch from its
  `HEAD`, offers to add any missing lines to `.gitignore`, and then asks whether
  to commit that change on its own.
  Disposable scratch stays hidden under `.pearl-*`; logs and state that grow
  with use stay visible as `pearl-*`; configuration is
  not swept into `.gitignore` for you.
- A protocol-neutral provider contract with OpenAI-compatible chat completions,
  OpenAI Responses, Anthropic Messages, and native Gemini `generateContent`
  wires: DeepSeek first (default `deepseek-flash` on `https://api.deepseek.com`), any compatible endpoint by URL.
- Context is a model fact, not a setting: the one fixed policy -- 90% of the
  window or the window less 20,000 safety tokens, whichever is earlier --
  replaces older history with a model-written summary and keeps the newest
  work. Reaching the line raises an alert, the old transcript is archived
  under the row's session directory, and the append-only log keeps every turn.

The guarantees, their cost and the boundaries are in
[docs/safety.md](docs/safety.md). The reason PEARL exists is in
[docs/story.md](docs/story.md).

## Cost and speed

The bill is the sum of what every round re-sends, not the size of the window
alone. PEARL keeps that sum down with a small fixed loop and one deliberate
context rewrite:

- **A stable prefix is cheaper than a rewritten one.** Between compressions a
  normal row keeps the same descriptive system prompt and appends each turn's
  messages to the tail; an oneshot row appends tool
  observations the same way. Provider prefix caching therefore sees a stable
  head until the fixed threshold forces one summary, and the pre-summary
  transcript is archived under `.pearl-sessions/<row>/log/outputs/` rather
  than lost.
- **A finished row hands on what it established.** Its one-line handover names
  the paths it changed (the first three, with the rest counted), the commits
  it landed, promised versus spent, and the last line it established. A later row reads that handover where the settled
  row's rounds stood, so a short follow-up does not re-investigate the same
  tree.
- **Each row pays only for its own tree's contract.** The system prompt carries
  the row root's `AGENTS.md` files and skill names and stops at a nested git
  checkout, so a superproject row does not carry a sibling repository's
  instructions and a submodule row receives its own.
- **Tool results are bounded once at the wire edge.** FreeHand bash keeps full
  output in its session's `log/outputs/` and shows a middle-truncated view
  above 10,000 characters; file reads and searches have their own budgets; a
  mini-swe-agent observation above 10,000 characters keeps 5,000 from each
  end with `elided_chars`. The log still keeps the full result addressable by
  `seq`.
- **The status row reads one minute, not one noisy frame.** Context fill shows
  the minute's maximum, because the risk is crossing the compression line;
  cache share, TTFT and decode rate show the minute's average, and the decode
  rate is the minute's tokens per second weighted by how long each round ran, so
  one one-millisecond burst round cannot scale it up. The cache share alerts on
  that average below 90%, so one cold round does not redden a healthy minute;
  the decode rate alerts on the same time-weighted rate it prints, at or below
  200 tokens/s; TTFT keeps the minute's worst sample for its alert, at or above
  3 seconds, so a slow round is not averaged out of its warning. A minute with no sample keeps the last reading
  instead of dropping to zero. The cache share sits beside the launch's absolute
  prompt total (`up`), and a row's report and the telemetry dashboard name
  absolute up, average context, fresh per round, output and tool-output
  characters, so a high cache rate cannot hide a large context.
- **Concurrency is a live knob, not a machine guess.** Two work lines run by
  default and up to eight can be allowed with `N` or `: lanes <n>`, while the
  launch keeps a capped worker fleet ready. Lines share the endpoint's prefix
  cache and GPU batch, so an unbounded default mostly adds queueing delay and
  cache eviction (Little's law; vLLM Automatic Prefix Caching, SGLang
  RadixAttention, PagedAttention). Rows on one line stay serial; `N` and
  `: lanes` take effect on the next poll without a restart.

## The family

The product is built from this workspace; the provider crates, the money and
clipboard workspaces, the `pearl-chat` and `pearl-keys-playground` CLIs, the
`pearl-jira` scenario host, the editor crates, the terminal and generic TUI
crates and the story crate live in repositories of their own so a host can take only what it
needs.

| Crate | Role | Repository |
|-------|------|------------|
| `pearl-agent` | product: queue, surface, runner | [repo](https://github.com/OverbearingPearl/pearl-agent) |
| `pearl-core` | the flat task queue, the line model and state machine | this workspace |
| `pearl-cost` | per-round bills and running cost | this workspace |
| `pearl-gauge` | context fill, one-minute readings and spend read by the surface | this workspace |
| `pearl-settings` | knobs, candidate catalog and dialect ladder | this workspace |
| `pearl-context` | model context windows, compression budget and prefix-cache policy | this workspace |
| `pearl-runtime` | shared handles, lane coordination, worker lifecycle | this workspace |
| `pearl-image` | image evidence and wire-ready picture parts | this workspace |
| `pearl-instructions` | `AGENTS.md` instructions a tree carries for the work in it | this workspace |
| `pearl-skills` | `SKILL.md` skills a tree and pearl's home offer | this workspace |
| `pearl-log` | append-only log and handover projection | this workspace |
| `pearl-runner` | normal-row and oneshot-row loops (currently following FreeHand and mini-swe-agent), dispatch, worktree and line concurrency | this workspace |
| `pearl-host` | embedding face for scenario hosts: one run, structured outcome | this workspace |
| `pearl-tools` | read, edit, write, confined shell | this workspace |
| `pearl-sandbox` | OS confinement for the shell | this workspace |
| `pearl-git` | worktrees, submodule/superproject topology, places, ignore rules and row commits | this workspace |
| `pearl-ui` | the PEARL product surface: queue list, report, keys, telemetry | this workspace |
| [`pearl-price`](https://github.com/OverbearingPearl/pearl-money) | model prices, discounts, bill estimates | money workspace |
| [`pearl-balance`](https://github.com/OverbearingPearl/pearl-money) | account balances and credits | money workspace |
| [`pearl-money`](https://github.com/OverbearingPearl/pearl-money) | price and balance CLI | money workspace |
| [`pearl-terminal`](https://github.com/OverbearingPearl/pearl-terminal) | shared terminal lease: probe, guard and event loop | terminal workspace |
| [`pearl-tui`](https://github.com/OverbearingPearl/pearl-tui) | generic terminal UI toolkit: geometry, fitting, marks, style, host loop | tui workspace |
| [`pearl-input`](https://github.com/OverbearingPearl/pearl-tui) | draft layout, caret placement and path completion | tui workspace |
| [`pearl-clipboard`](https://github.com/OverbearingPearl/pearl-clipboard) | system clipboard for words and pixels | clipboard workspace |
| [`pearl-provider`](https://github.com/OverbearingPearl/pearl-provider) | protocol-neutral provider contract | provider workspace |
| [`pearl-openai-chat-completions`](https://github.com/OverbearingPearl/pearl-provider) | OpenAI-compatible chat completions wire | provider workspace |
| [`pearl-openai-responses`](https://github.com/OverbearingPearl/pearl-provider) | OpenAI Responses API wire | provider workspace |
| [`pearl-anthropic-messages`](https://github.com/OverbearingPearl/pearl-provider) | Anthropic Messages API wire | provider workspace |
| [`pearl-gemini-generate-content`](https://github.com/OverbearingPearl/pearl-provider) | native Gemini generateContent wire | provider workspace |
| [`pearl-protocols`](https://github.com/OverbearingPearl/pearl-provider) | protocol selection facade | provider workspace |
| [`pearl-chat`](https://github.com/OverbearingPearl/pearl-chat) | non-interactive model CLI | chat CLI |
| [`pearl-jira`](https://github.com/OverbearingPearl/pearl-jira) | scenario host: Jira triage with PEARL as the judgment engine | Jira host |
| [`pearl-text`](https://github.com/OverbearingPearl/pearl-text) | characters, caret, edit vocabulary | text ground |
| [`pearl-vim`](https://github.com/OverbearingPearl/pearl-vim) | vim keys as a state machine | editor |
| [`pearl-emacs`](https://github.com/OverbearingPearl/pearl-emacs) | emacs keys as a state machine | editor |
| [`pearl-gwt`](https://github.com/OverbearingPearl/pearl-gwt) | Given-When-Then stories | tests |
| [`pearl-gwt-macros`](https://github.com/OverbearingPearl/pearl-gwt) | the `gwt!` story macro | tests |
| [`pearl-keys-playground`](https://github.com/OverbearingPearl/pearl-keys-playground) | try the three key styles | demo |

The editor crates build on `pearl-text`, the protocol crate builds on the
provider contract, and executables select a wire through `pearl-protocols`.
Business crates depend only on the contract. Nothing in the family reaches back
into the product.

### What depends on what

Rounded boxes are crates; the surrounding groups are this workspace's layers.
Solid boxes are built here, dashed boxes live in separate repositories, and no
arrow ends on a module. An arrow points from the crate that **uses** to the one
it uses. When one crate uses every crate inside a layer, the arrow ends on the
layer box instead of fanning out to its members; a partial dependency still
names its crate. Dashed arrows are dev dependencies, present when the stories
run and absent from the shipped binary.

<!-- pearl-deps:start -->
```mermaid
%%{init: {"flowchart": {"curve": "linear", "htmlLabels": false, "nodeSpacing": 40, "rankSpacing": 60, "padding": 12}}}%%
flowchart TB
    classDef crate fill:transparent,stroke-width:1.2px;
    classDef external fill:transparent,stroke-width:1.2px,stroke-dasharray:5 4;

    subgraph product_layer["product"]
        direction LR
        agent("pearl-agent")
        host("pearl-host")
        runner("pearl-runner")
        ui("pearl-ui")
    end

    subgraph adapters_layer["adapters"]
        direction LR
        git("pearl-git")
        sandbox("pearl-sandbox")
        tools("pearl-tools")
    end

    subgraph log_layer["log"]
        log("pearl-log")
    end

    subgraph core_layer["core"]
        direction LR
        core("pearl-core")
        cost("pearl-cost")
        gauge("pearl-gauge")
        image("pearl-image")
        instructions("pearl-instructions")
        settings("pearl-settings")
        skills("pearl-skills")
    end

    subgraph runtime_layer["runtime"]
        direction LR
        context("pearl-context")
        runtime("pearl-runtime")
    end

    anthropic_messages("pearl-anthropic-messages")
    balance("pearl-balance")
    chat("pearl-chat")
    clipboard("pearl-clipboard")
    emacs("pearl-emacs")
    gemini_generate_content("pearl-gemini-generate-content")
    gwt("pearl-gwt")
    gwt_macros("pearl-gwt-macros")
    input("pearl-input")
    jira("pearl-jira")
    keys_playground("pearl-keys-playground")
    money("pearl-money")
    openai_chat_completions("pearl-openai-chat-completions")
    openai_responses("pearl-openai-responses")
    price("pearl-price")
    protocols("pearl-protocols")
    provider("pearl-provider")
    terminal("pearl-terminal")
    text("pearl-text")
    tui("pearl-tui")
    vim("pearl-vim")

    style product_layer fill:transparent,stroke-width:1.2px
    style adapters_layer fill:transparent,stroke-width:1.2px
    style log_layer fill:transparent,stroke-width:1.2px
    style core_layer fill:transparent,stroke-width:1.2px
    style runtime_layer fill:transparent,stroke-width:1.2px

    class agent,context,core,cost,gauge,git,host,image,instructions,log,runner,runtime,sandbox,settings,skills,tools,ui crate;
    class anthropic_messages,balance,chat,clipboard,emacs,gemini_generate_content,gwt,gwt_macros,input,jira,keys_playground,money,openai_chat_completions,openai_responses,price,protocols,provider,terminal,text,tui,vim external;

    agent --> adapters_layer
    agent --> balance
    agent --> clipboard
    agent --> core
    agent --> cost
    agent --> gauge
    agent --> host
    agent --> instructions
    agent --> log_layer
    agent --> price
    agent --> protocols
    agent --> provider
    agent --> runner
    agent --> runtime
    agent --> settings
    agent --> ui
    anthropic_messages --> provider
    chat --> price
    chat --> protocols
    chat --> provider
    core --> cost
    core --> image
    core --> runtime
    emacs --> text
    gauge --> cost
    gauge --> runtime
    gemini_generate_content --> provider
    git --> core
    git --> sandbox
    gwt --> gwt_macros
    host --> core
    host --> cost
    host --> log_layer
    host --> provider
    host --> runner
    host --> settings
    input --> text
    input --> tui
    input --> vim
    jira --> host
    jira --> protocols
    jira --> provider
    keys_playground --> clipboard
    keys_playground --> emacs
    keys_playground --> terminal
    keys_playground --> text
    keys_playground --> tui
    keys_playground --> vim
    log --> context
    log --> core
    log --> image
    money --> balance
    money --> price
    money --> provider
    openai_chat_completions --> provider
    openai_responses --> provider
    protocols --> anthropic_messages
    protocols --> gemini_generate_content
    protocols --> openai_chat_completions
    protocols --> openai_responses
    protocols --> provider
    runner --> adapters_layer
    runner --> core_layer
    runner --> log_layer
    runner --> price
    runner --> provider
    runner --> runtime_layer
    sandbox --> core
    settings --> provider
    settings --> runtime_layer
    skills --> instructions
    tools --> core
    tools --> git
    tui --> terminal
    ui --> adapters_layer
    ui --> balance
    ui --> clipboard
    ui --> core
    ui --> cost
    ui --> emacs
    ui --> gauge
    ui --> image
    ui --> input
    ui --> price
    ui --> settings
    ui --> terminal
    ui --> text
    ui --> tui
    ui --> vim
    vim --> text
    agent -. stories .-> gwt
    core -. stories .-> gwt
    git -. stories .-> gwt
    keys_playground -. stories .-> gwt
    log -. stories .-> gwt
    runner -. stories .-> gwt
    text -. stories .-> gwt
    ui -. stories .-> gwt
    linkStyle default stroke-width:1.2px;
```
<!-- pearl-deps:end -->

Dependencies inside the workspace follow the layer order: `pearl-context`
and `pearl-runtime` sit below the core layer, `pearl-image` sits at the bottom
of the core layer, and `pearl-provider` sits beneath the core as the protocol
contract. `pearl-instructions` reads the `AGENTS.md` files a tree carries and
`pearl-skills` reads the `SKILL.md` skills the tree and pearl's home offer,
standing on `pearl-instructions` so one tree's instructions and its skills
speak the same precedence. `pearl-price` and `pearl-balance` live in the money
workspace: prices are model facts, balances are house/account facts, and
neither belongs to the queue. `config/ci.toml` declares the workspace layers,
and `make lint` refuses a dependency that crosses against them. The diagram
omits third-party crates; they are leaves and carry no PEARL rule. Business
crates depend only on `pearl-provider`; executables select a wire through
`pearl-protocols`. `pearl-clipboard` is a separate adapter over the
OS clipboard and terminal copy mechanics; `pearl-chat` is a separate binary
over the provider crates and `pearl-price`; `pearl-keys-playground` is a
separate demo over the editor, clipboard and generic TUI crates, and none is
part of this workspace. The product surface crate `pearl-ui` is in this
workspace and builds on the generic `pearl-tui` and `pearl-input` crates.
`pearl-git` owns the git facts — worktrees, places, ignore rules and the
row-path commits — so the tools layer and the product share one git command
wrapper.

## Details

| Document | What it holds |
|----------|---------------|
| [docs/architecture.md](docs/architecture.md) | Units, layers, mechanisms |
| [docs/keys.md](docs/keys.md) | Surface keys, CLI flags, network, endpoints |
| [docs/safety.md](docs/safety.md) | Confinement, undo, concurrency, their cost |
| [docs/story.md](docs/story.md) | Why this shape, and what it is not |
| [docs/testing.md](docs/testing.md) | Story requirements and test levels |
| [docs/glossary.md](docs/glossary.md) | The words this design uses |
| [docs/roadmap.md](docs/roadmap.md) | Promises and the acceptance that proves them |
| [docs/perf.md](docs/perf.md) | Measurements, commands and halve targets |
| [docs/ci-upstream.md](docs/ci-upstream.md) | Defects in the shared `ci/` suite this tree works around |
| [docs/known-issues.md](docs/known-issues.md) | Verified pointers: Windows support gaps and auto-dispatch |
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | Settled decisions |
| [AGENTS.md](AGENTS.md) | Project facts and constraints |

## License

MIT.
