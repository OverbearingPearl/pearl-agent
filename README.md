# PEARL

[English](README.md) | [中文](README_zh.md)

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

An arrow points from the crate that **uses** to the one it uses. When one
crate uses every crate inside a layer, the arrow ends on the layer box instead
of fanning out to its members; a partial dependency still names its crate.
Colour marks the layer; only internal crates show their modules, and no arrow
ends on a module. Grey dashed boxes are separate repositories: a crate
boundary is all a consumer is allowed to know. Dashed arrows are dev
dependencies, present when the stories run and absent from the shipped binary.

```mermaid
%%{init: {"flowchart": {"curve": "basis", "nodeSpacing": 34, "rankSpacing": 58}, "themeVariables": {"fontSize": "13px"}}}%%
flowchart TB
    classDef product fill:#eef4ff,stroke:#5b7fbd,color:#17324d,stroke-width:1.4px;
    classDef adapter fill:#eaf7f2,stroke:#3f8f75,color:#1e473b,stroke-width:1.4px;
    classDef baselayer fill:#fff4e3,stroke:#b7791f,color:#5b3b0b,stroke-width:1.4px;
    classDef external fill:#f4f5f7,stroke:#9aa0a6,color:#42474d,stroke-width:1.2px,stroke-dasharray:4 3;
    classDef dev fill:#f7f1ff,stroke:#8b5cf6,color:#4c1d95,stroke-width:1.2px,stroke-dasharray:4 3;

    subgraph product_layer["product · shipped program"]
        direction LR
        agent["<b>pearl-agent</b><br/><small>lib.rs · main.rs</small>"]
        runner["<b>pearl-runner</b><br/><small>facts · ground · lane<br/>runner · spawn · tools</small>"]
        tui["<b>pearl-tui</b><br/><small>app · aside · clipboard<br/>completion · draft · fit<br/>marks · style · view</small>"]
    end

    subgraph adapter_layer["adapters · edges to the world"]
        direction LR
        money["<b>pearl-money</b><br/><small>balance · price · refresh</small>"]
        provider["<b>pearl-provider</b><br/><small>auth · houses · openai<br/>provider · types · wire</small>"]
        tools["<b>pearl-tools</b><br/><small>baseline · footprint · fs<br/>images · linux · ops · place<br/>sandbox · scope · search<br/>tool · windows · worktree</small>"]
    end

    subgraph history_layer["log · append-only history"]
        log["<b>pearl-log</b><br/><small>entry · fold<br/>store · tokens</small>"]
    end

    subgraph core_layer["core · queue and vocabulary"]
        core["<b>pearl-core</b><br/><small>catalog · cost · dialect · event<br/>gauge · id · next · node · plan<br/>queue · scheduler · settings · verb</small>"]
    end

    subgraph family_layer["external · editor family"]
        direction LR
        text["pearl-text"]
        vim["pearl-vim"]
        emacs["pearl-emacs"]
    end

    gwt["pearl-gwt"]

    style product_layer fill:#f8fbff,stroke:#cbd9eb,color:#36526e
    style adapter_layer fill:#f4fbf8,stroke:#c9e6d9,color:#275447
    style history_layer fill:#fffaf1,stroke:#ecd7b4,color:#5b3b0b
    style core_layer fill:#fffaf1,stroke:#ecd7b4,color:#5b3b0b
    style family_layer fill:#fafafa,stroke:#d9d9d9,color:#42474d,stroke-dasharray:3 3

    class agent,runner,tui product;
    class money,provider,tools adapter;
    class log,core baselayer;
    class text,vim,emacs external;
    class gwt dev;

    agent --> runner
    agent --> tui
    agent --> adapter_layer
    agent --> log
    agent --> core

    runner --> provider
    runner --> tools
    runner --> log
    runner --> core

    tui --> money
    tui --> tools
    tui --> core
    tui --> family_layer

    money --> core
    provider --> core
    vim --> text
    emacs --> text

    agent -. stories .-> gwt
    runner -. stories .-> gwt
    core -. stories .-> gwt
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
| [docs/testing.md](docs/testing.md) | Story requirements and test levels |
| [docs/glossary.md](docs/glossary.md) | The words this design uses |
| [docs/roadmap.md](docs/roadmap.md) | Promises and the acceptance that proves them |
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | Settled decisions |
| [AGENTS.md](AGENTS.md) | Project facts and constraints |

## License

MIT.
