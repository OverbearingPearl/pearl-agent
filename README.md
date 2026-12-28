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
  <a href="Cargo.toml"><img alt="Rust 1.89+" src="https://img.shields.io/badge/rust-1.89%2B-D43DD0?style=for-the-badge&logo=rust&logoColor=white&labelColor=0B0B0C"></a>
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
`a` appends, `␠` starts or pauses, `!` resumes every stopped row (paused rows
and waiting questions), `c` cancels a live row or drops a finished one.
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
  non-empty lines and lines with a running row, pinning the default line and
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
  a baseline. When those rows settle the line that dispatched
  opens a continuation that reviews their answers; if it ends with a `next`
  move naming submodules, that line dispatches another round, so a task can
  ping-pong over several rounds on that line (default baseline, submodule
  baseline or workline) until the chain reaches `DISPATCH_ROUNDS` rounds or
  its uplink token budget (ADR 194). Cautious flow (the default) keeps the
  rows it was given: the row's moves stay offers that wait for a human, the
  round budget halves to 8 soft and 16 hard, and no line is routed or forked
  on its own. Aggressive flow (`A` switches to it) runs without a human: the
  row answers its own `ask` and `request_image` calls, asks for a conclusion
  from round 16, and takes the first `next` move of an ordinary answer into
  the next row on the same line for as long as the chain it opens has budget
  left — 32 rounds or 400,000 uplink tokens — past which the move is an offer
  again (ADR 188); a dispatch batch member's own move is left to the default
  baseline's continuation (ADR 189). A oneshot row (`o`) instead
  settles inside itself, bounded only by its typed round, fresh-token and --
  when a cost unit is known -- spend ceilings, all defaulting to `∞`. `a`
  always lands on the line under the cursor, running or not. Multiple lines
  show a coloured overview strip with
  `●running ▶runnable ○held` counts per line, and the runner creates each
  workline's worktree on first use. A superproject line refuses writes inside a
  submodule and commits only its own paths, never unrelated dirty files or
  submodule gitlinks.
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
- Fold as projection: the row writes the page the next request carries, with no
  second model call and nothing dropped from the log.

The guarantees, their cost and the boundaries are in
[docs/safety.md](docs/safety.md). The reason PEARL exists is in
[docs/story.md](docs/story.md).

## Cost and speed

The bill is the sum of what every round re-sends, not the size of the window
alone. PEARL keeps that sum down with deterministic rules rather than a
model-written compressor:

- **A stable prefix is cheaper than a rewritten one.** History folds at three
  eighths of the window (`128k` folds at `48k`; a larger window re-sends more
  on every round, so it is not a cost saving by itself). Folding is a projection
  over the append-only log: the row writes one carry page, older entries become
  stubs, and the new head is paid once. A stub keeps its `[seq N]`, so
  `read {"seq": N}` restores the original output. There is no second model call,
  and no compressor that would add fresh bytes and break the cache.
- **A repeated read, shell range or search points at its first answer.** The
  runner remembers which log entry answered each file range and search
  pattern, including ranges printed by read-only shell readers such as
  `sed -n` (piped or not), `cat`, `head` and `nl`. A complete repeat becomes
  `[the loop: ... already in this conversation at seq N ...]`, and
  `read {"seq": N}` recalls the original bytes. `edit`, `write` and a shell
  command that may write invalidate the affected entries; a shell command
  that only looks keeps them, and the log still keeps every original result.
- **A finished row hands on what it established.** Its one-line handover names
  the paths it changed (the first three, with the rest counted), the commits it
  landed, promised versus spent, and the last line it established with any
  `next` gap and first move. The next row sees that line where the rounds were
  folded, so a short follow-up does not re-investigate the same tree.
- **Each row pays only for its own tree's contract.** The launch statement
  carries the launch tree's `AGENTS.md` files and stops at a nested git
  checkout, so a superproject row does not re-send a sibling repository's
  instructions on every round. A row working in another tree (a submodule
  line) receives that tree's own instructions and skill names once, in a note
  after its request that folds away with the row.
- **Tool results are bounded when they enter the view.** One result is capped
  at 8,000 characters, search returns at most 100 matches and about 6 KiB of
  lines, and the tail keeps the original log entry addressable by `seq`. Old
  results are never rewritten afterwards, so bytes before the new tail stay
  where the provider cached them.
- **The wire carries mappings, not raw history metadata.** Long provider call
  ids are shortened deterministically (`c1`, `c2`, ...) for the request while
  the log keeps the original ids. Repeated instructions and redundant round
  facts are not re-injected, and stored chain of thought is not replayed
  upstream.
- **Concurrency is a live knob, not a machine guess.** Two work lines run by
  default and up to eight can be allowed with `N` or `: lanes <n>`, while the
  launch keeps a capped worker fleet ready. Lines share the endpoint's prefix
  cache and GPU batch, so an unbounded default mostly adds queueing delay and
  cache eviction (Little's law; vLLM Automatic Prefix Caching, SGLang
  RadixAttention, PagedAttention). Rows on one line stay serial; `N` and
  `: lanes` take effect on the next poll without a restart.
- **The tool-result ttl is already live.** `t` or `: ttl <n>` sets how many
  newest tool outputs ride whole when history folds (1 to 64, default 4). It is
  a fold-time retention count, not a wall-clock expiry: a wall-clock timer
  would rewrite the prefix between rounds and throw the cache away.

## The family

The product is built from this workspace; the provider crates, the money and
clipboard workspaces, the `pearl-chat` and `pearl-keys-playground` CLIs, the
`pearl-jira` scenario host, the editor crates, the terminal and generic TUI
crates and the story crate live in repositories of their own so a host can take only what it
needs.

| Crate | Role | Repository |
|-------|------|------------|
| `pearl-agent` | product: queue, surface, runner | [repo](https://github.com/OverbearingPearl/pearl-agent) |
| `pearl-core` | the flat task queue, fixed work lines and state machine | this workspace |
| `pearl-cost` | per-round bills and running cost | this workspace |
| `pearl-gauge` | prompt fill, folds and spend read by the surface | this workspace |
| `pearl-settings` | knobs, candidate catalog and dialect ladder | this workspace |
| `pearl-context` | context compression and prefix-cache policy | this workspace |
| `pearl-runtime` | shared handles, lane coordination, worker lifecycle | this workspace |
| `pearl-image` | image evidence and wire-ready picture parts | this workspace |
| `pearl-instructions` | `AGENTS.md` instructions a tree carries for the work in it | this workspace |
| `pearl-skills` | `SKILL.md` skills a tree and pearl's home offer | this workspace |
| `pearl-log` | append-only log, fold as projection | this workspace |
| `pearl-runner` | the loop that drains the queue | this workspace |
| `pearl-host` | embedding face for scenario hosts: one run, structured outcome | this workspace |
| `pearl-tools` | read, edit, write, confined shell | this workspace |
| `pearl-sandbox` | OS confinement for the shell | this workspace |
| `pearl-git` | worktrees, places, ignore rules and row commits | this workspace |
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
    gauge --> core
    gauge --> cost
    gauge --> runtime
    gemini_generate_content --> provider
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
    runner --> provider
    runner --> runtime_layer
    settings --> provider
    settings --> runtime
    skills --> instructions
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
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | Settled decisions |
| [AGENTS.md](AGENTS.md) | Project facts and constraints |

## License

MIT.
