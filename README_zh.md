# PEARL

[English](README.md) | [中文](README_zh.md)

**P**ause（暂停）、**e**dit（编辑）、**a**sk（提问）、**r**esume（继续）——**l**ive（实时）。

PEARL 是一个用 Rust 编写的、以队列为中心的 agent 开发环境。agent 干活的
同时，你可以在眼前这个任务队列上随意增删改；执行在底层并行推进，而你
的注意力只需要盯着一条线。代码由 agent 写、也由 agent 收回；队列归你编辑。

## 快速开始

用 crates.io 安装：

```sh
cargo install pearl-agent
```

每次发版时，[发布页](https://github.com/OverbearingPearl/pearl-agent/releases)
都会为每个平台提供一个免安装的单文件程序。下载后按需赋予可执行权限，
直接运行就行，不用再装别的。

从源码运行：

```sh
cargo run -p pearl-agent
DEEPSEEK_API_KEY=... cargo run -p pearl-agent -- run "summarize this repo"
```

直接输入 `pearl`（不带参数）就会打开操作界面：一列任务，按住键盘就能改。

- `a`：在光标这一行后面加一条新任务。
- `␠`（空格）：开始或暂停光标这一条任务。
- `!`：把光标这一条以及它下面的所有任务一起放出去执行。新写好的任务默认
  停着不动，等这一下才开始跑。
- `z`：撤销最近一次改动。

完整的按键表和所有启动参数见 [docs/keys.md](docs/keys.md)。

如果只需要一次非交互式请求，[`pearl-chat`](https://github.com/OverbearingPearl/pearl-chat)
复用同一套 provider crate，不打开队列界面：

```sh
cargo install pearl-chat
pearl-chat "summarize this repo"
```

## PEARL 保证什么

- 一个看得见的任务队列：数据上是一棵树，视图上却是单焦点的扁平列表，
  并且能在 runner 干活的同时随时编辑。
- 编辑、写入、shell 这三类操作，统统被宿主操作系统的沙箱限制在允许的范围内，
  并且在 macOS、Linux 和 Windows 上都能整批撤销。
- 一套协议无关的 provider 契约，加上 OpenAI 兼容的 chat completions 协议实现：
  默认接 DeepSeek，任何兼容的端点填上 URL 就能接入，后续协议也能并排扩展。
- 折叠（fold）即投影：这一行自己写出下一轮请求要携带的那一页，
  既不用再调一次模型，日志里也没有任何东西被丢掉。

这些保证的边界、以及维持它们要付出什么代价，见
[docs/safety.md](docs/safety.md)。PEARL 为什么长成这个形状，见
[docs/story.md](docs/story.md)。

## 家族

产品由本工作区构建；provider crate、非交互式 `pearl-chat` 与
`pearl-keys-playground` CLI、编辑器 crate 和 story crate 各自独立成库，
这样宿主可以只取用自己需要的部分。

| Crate | 角色 | 仓库 |
|-------|------|------|
| `pearl-agent` | 产品：队列、界面、runner | [仓库](https://github.com/OverbearingPearl/pearl-agent) |
| `pearl-core` | 任务队列 | 本工作区 |
| `pearl-image` | 图片证据与请求用的图片部件 | 本工作区 |
| `pearl-log` | 只追加日志，折叠即投影 | 本工作区 |
| `pearl-clipboard` | 系统剪贴板的文字与图片 | 本工作区 |
| `pearl-money` | 余额与价目表 | 本工作区 |
| `pearl-runner` | 把队列干空的循环 | 本工作区 |
| `pearl-tools` | 读、编辑、写、受限 shell | 本工作区 |
| `pearl-tui` | 单焦点界面 | 本工作区 |
| [`pearl-provider`](https://github.com/OverbearingPearl/pearl-provider) | 协议无关的 provider 契约 | provider 工作区 |
| [`pearl-openai-chat-completions`](https://github.com/OverbearingPearl/pearl-provider) | OpenAI 兼容 chat completions 协议 | provider 工作区 |
| [`pearl-chat`](https://github.com/OverbearingPearl/pearl-chat) | 非交互式模型 CLI | chat CLI |
| [`pearl-text`](https://github.com/OverbearingPearl/pearl-text) | 字符、光标、编辑词汇 | 文本基础 |
| [`pearl-vim`](https://github.com/OverbearingPearl/pearl-vim) | vim 按键的状态机 | 编辑器 |
| [`pearl-emacs`](https://github.com/OverbearingPearl/pearl-emacs) | emacs 按键的状态机 | 编辑器 |
| [`pearl-gwt`](https://github.com/OverbearingPearl/pearl-gwt) | Given-When-Then 故事 | 测试 |
| [`pearl-keys-playground`](https://github.com/OverbearingPearl/pearl-keys-playground) | 试用三种按键风格 | 演示 |

两个编辑器 crate 都建立在 `pearl-text` 之上，协议 crate 建立在 provider 契约之上，
产品和 `pearl-chat` 都使用 provider crate。家族里没有任何东西反过来依赖产品。

### 谁依赖谁

箭头由使用方指向被使用方。如果某个 crate 用到了某一层里的每一个 crate，
箭头就落在层框上，而不逐条指向各成员；只用到其中一部分时，仍然点名到
具体 crate。颜色区分层次；只有本工作区内的 crate 才展开模块，箭头也不会
指向模块。灰色虚线框表示独立仓库——使用者被允许知道的就到 crate 边界为止。
虚线箭头是 dev 依赖：跑故事时存在，发布的可执行文件里没有。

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
        clipboard["<b>pearl-clipboard</b><br/><small>lib</small>"]
        money["<b>pearl-money</b><br/><small>balance · price · refresh</small>"]
        tools["<b>pearl-tools</b><br/><small>baseline · footprint · fs<br/>images · linux · ops · place<br/>sandbox · scope · search<br/>tool · windows · worktree</small>"]
    end

    subgraph history_layer["log · append-only history"]
        log["<b>pearl-log</b><br/><small>entry · fold<br/>store · tokens</small>"]
    end

    subgraph core_layer["core · queue and vocabulary"]
        direction LR
        core["<b>pearl-core</b><br/><small>catalog · cost · event<br/>gauge · id · next · node · plan<br/>queue · scheduler · settings · verb</small>"]
        image["<b>pearl-image</b><br/><small>lib</small>"]
    end

    subgraph provider_layer["external · pearl-provider"]
        direction LR
        provider["<b>pearl-provider</b><br/><small>auth · dialect · effort<br/>houses · provider · types</small>"]
        openai["<b>pearl-openai-chat-completions</b><br/><small>openai · wire</small>"]
    end

    subgraph family_layer["external · editor family"]
        direction LR
        text["pearl-text"]
        vim["pearl-vim"]
        emacs["pearl-emacs"]
    end

    subgraph sibling_layer["external · sibling programs"]
        direction LR
        chat["<b>pearl-chat</b><br/><small>main.rs</small>"]
        keys["<b>pearl-keys-playground</b><br/><small>main.rs</small>"]
    end

    gwt["pearl-gwt"]

    style product_layer fill:#f8fbff,stroke:#cbd9eb,color:#36526e
    style adapter_layer fill:#f4fbf8,stroke:#c9e6d9,color:#275447
    style history_layer fill:#fffaf1,stroke:#ecd7b4,color:#5b3b0b
    style core_layer fill:#fffaf1,stroke:#ecd7b4,color:#5b3b0b
    style provider_layer fill:#fafafa,stroke:#d9d9d9,color:#42474d,stroke-dasharray:3 3
    style family_layer fill:#fafafa,stroke:#d9d9d9,color:#42474d,stroke-dasharray:3 3
    style sibling_layer fill:#fafafa,stroke:#d9d9d9,color:#42474d,stroke-dasharray:3 3

    class agent,runner,tui product;
    class clipboard,money,tools adapter;
    class log,core,image baselayer;
    class provider,openai,text,vim,emacs,chat,keys external;
    class gwt dev;

    agent --> runner
    agent --> tui
    agent --> adapter_layer
    agent --> log
    agent --> core
    agent --> provider_layer

    runner --> provider_layer
    runner --> tools
    runner --> log
    runner --> core_layer

    tui --> adapter_layer
    tui --> core_layer
    tui --> family_layer

    clipboard --> image
    money --> core
    log --> image
    core --> image
    core --> provider
    openai --> provider
    vim --> text
    emacs --> text

    chat --> provider_layer
    keys --> clipboard
    keys --> family_layer

    agent -. stories .-> gwt
    runner -. stories .-> gwt
    core -. stories .-> gwt
    keys -. stories .-> gwt
```

工作区内部的依赖遵守分层顺序：`pearl-image` 位于 core 层最底部，
`pearl-provider` 作为协议契约定在 core 之下。`pearl-money` 与 `pearl-tools`
并列，是因为余额和价目表描述的是某个服务商（house），而不是队列。
这些层次在 `config/ci.toml` 里声明，`make lint` 会拒绝违反分层的依赖。
第三方 crate 没有画进图里：它们都是叶子，不带任何 PEARL 的规则。
`pearl-chat` 是建立在 provider crate 之上的独立程序，
`pearl-keys-playground` 是建立在编辑器与剪贴板 crate 之上的独立演示程序，
两者都不属于本工作区。

## 文档索引

| 文档 | 内容 |
|------|------|
| [docs/architecture.md](docs/architecture.md) | 单元、分层与机制 |
| [docs/keys.md](docs/keys.md) | 界面按键、命令行参数、网络与端点 |
| [docs/safety.md](docs/safety.md) | 沙箱限制、撤销、fan-out，以及它们的代价 |
| [docs/story.md](docs/story.md) | 为什么是这个形状，以及它不是什么 |
| [docs/testing.md](docs/testing.md) | 故事要求与测试层次 |
| [docs/glossary.md](docs/glossary.md) | 本设计使用的词汇 |
| [docs/roadmap.md](docs/roadmap.md) | 承诺，以及用来证明承诺的验收 |
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | 已定下的决策 |
| [AGENTS.md](AGENTS.md) | 项目事实与必须遵守的约束 |

本文是 [README.md](README.md) 的中文版本。crate 名、命令、按键和术语保持
英文原文，方便与代码和 `docs/` 对照；除这两个 README 之外，其余文档
（`docs/` 下的各篇以及 `AGENTS.md`）只有英文版本。

## 许可证

MIT。
