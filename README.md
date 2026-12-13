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
`a` appends, `␠` starts or pauses, `!` releases the focused row and the rows
after it, `z` takes the last writes back. The full key list and every launch
flag live in [docs/keys.md](docs/keys.md).

## What it promises

- A visible task queue that is a tree in data and a single-focus flat list in
  view, editable while the runner works.
- Every operation class — edit, write, shell — confined by the host OS and
  revertible as one undo on macOS, Linux and Windows.
- One provider interface over an OpenAI-compatible wire; DeepSeek first, any
  endpoint by URL.
- Fold as projection: the row writes the page the next request carries, with no
  second model call and nothing dropped from the log.

The guarantees, their cost and the boundaries are in
[docs/safety.md](docs/safety.md). The reason PEARL exists is in
[docs/story.md](docs/story.md).

## The family

Each crate has its own repository. The product is built from this workspace;
the editors and the story crate are separate so a host can take just one.

| Crate | Role | Repository |
|-------|------|------------|
| `pearl-agent` | product: queue, surface, runner | [repo](https://github.com/OverbearingPearl/pearl-agent) |
| `pearl-core` | the task queue | this workspace |
| `pearl-log` | append-only log, fold as projection | this workspace |
| `pearl-money` | balances and rate cards | this workspace |
| `pearl-provider` | one OpenAI-compatible interface | this workspace |
| `pearl-runner` | the loop that drains the queue | this workspace |
| `pearl-tools` | read, edit, write, confined shell | this workspace |
| `pearl-tui` | the single-focus surface | this workspace |
| [`pearl-text`](https://github.com/OverbearingPearl/pearl-text) | characters, caret, edit vocabulary | text ground |
| [`pearl-vim`](https://github.com/OverbearingPearl/pearl-vim) | vim keys as a state machine | editor |
| [`pearl-emacs`](https://github.com/OverbearingPearl/pearl-emacs) | emacs keys as a state machine | editor |
| [`pearl-gwt`](https://github.com/OverbearingPearl/pearl-gwt) | Given-When-Then stories | tests |
| [`pearl-keys-playground`](https://github.com/OverbearingPearl/pearl-keys-playground) | try the three key styles | demo |

The editor crates build on `pearl-text`; the product builds on all three.
Nothing in the family reaches back into the product.

### What depends on what

An arrow points from the crate that **uses** to the crate it is used by. Blue
boxes are this workspace: their inside is drawn. Grey boxes are the family's
separate repositories: a crate boundary is all a consumer is allowed to know.
Dashed arrows are dev dependencies, present when the stories run and absent
from the shipped binary.

```mermaid
flowchart TB
    classDef internal fill:#e8f1fb,stroke:#2d6ca2,color:#17324d;
    classDef external fill:#efefef,stroke:#7a7a7a,color:#333333;

    subgraph product["product · the shipped program"]
        direction TB
        agent["pearl-agent<br/>lib.rs · main.rs"]
        runner["pearl-runner<br/>facts · ground · lane · runner · spawn · tools"]
        tui["pearl-tui<br/>app · aside · clipboard · completion · draft · fit · marks · style · view"]
    end

    subgraph adapters["adapters · edges to the world"]
        direction TB
        money["pearl-money<br/>balance · price · refresh"]
        provider["pearl-provider<br/>auth · houses · openai · provider · types · wire"]
        tools["pearl-tools<br/>baseline · footprint · fs · images · linux · ops · place · sandbox · scope · search · tool · windows · worktree"]
    end

    subgraph loglayer["log · append-only history"]
        log["pearl-log<br/>entry · fold · store · tokens"]
    end

    subgraph corelayer["core · the queue and its vocabulary"]
        core["pearl-core<br/>catalog · cost · dialect · event · gauge · id · next · node · plan · queue · scheduler · settings · verb"]
    end

    subgraph family["external · separate repositories"]
        direction LR
        text["pearl-text"]
        vim["pearl-vim"]
        emacs["pearl-emacs"]
        gwt["pearl-gwt"]
    end

    agent --> runner
    agent --> tui
    agent --> money
    agent --> provider
    agent --> tools
    agent --> log
    agent --> core
    runner --> provider
    runner --> tools
    runner --> log
    runner --> core
    tui --> money
    tui --> tools
    tui --> core
    money --> core
    provider --> core
    tui --> text
    tui --> vim
    tui --> emacs
    vim --> text
    emacs --> text

    agent -.->|stories| gwt
    runner -.->|stories| gwt
    core -.->|stories| gwt
```

The arrows never point upwards: `core` depends on nothing in this family, and
`pearl-money` sits beside `pearl-provider` because a balance or a rate card is
a fact about a house, not about the queue. `config/ci.toml` declares these
layers, and `make lint` refuses a dependency that crosses against them. The
diagram omits third-party crates; they are leaves and carry no PEARL rule.

## Details

| Document | What it holds |
|----------|---------------|
| [docs/architecture.md](docs/architecture.md) | Units, layers, mechanisms |
| [docs/keys.md](docs/keys.md) | Surface keys, CLI flags, network, endpoints |
| [docs/safety.md](docs/safety.md) | Confinement, undo, fan-out, their cost |
| [docs/story.md](docs/story.md) | Why this shape, and what it is not |
| [docs/glossary.md](docs/glossary.md) | The words this design uses |
| [docs/roadmap.md](docs/roadmap.md) | Promises and the acceptance that proves them |
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | Settled decisions |
| [AGENTS.md](AGENTS.md) | How work lands here |

## License

MIT.
