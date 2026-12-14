# PEARL

[English](README.md) | [中文](README_zh.md)

**P**ause, **e**dit, **a**sk, **r**esume — **l**ive.

一个用 Rust 写的、以队列为中心的 agent 开发环境。在 agent 工作的同时，你塑造一个可见、可编辑的任务队列；执行在下面并行进行，而你的注意力始终是单线程的。代码归 agent 编写与收回，队列归你编辑。

## 开始

从 crates.io 安装：

```sh
cargo install pearl-agent
```

每个发布标签都会在[发布页](https://github.com/OverbearingPearl/pearl-agent/releases)为每个平台提供一个原始可执行文件。下载它，如果你的系统需要就赋予可执行权限，然后运行。

从源码：

```sh
cargo run -p pearl-agent
DEEPSEEK_API_KEY=... cargo run -p pearl-agent -- run "summarize this repo"
```

不带参数的 `pearl` 会打开界面：一个用键盘编辑的平铺列表。`a` 追加，`␠` 开始或暂停，`!` 释放聚焦的行以及它后面的所有行，`z` 撤回最近一次写入。完整的按键表和所有启动参数见 [docs/keys.md](docs/keys.md)。

## 它承诺什么

- 一个可见的任务队列：在数据上是一棵树，在视图上是一个单一焦点的平铺列表，并且可以在 runner 工作时编辑。
- 每一类操作——编辑、写入、shell——都被宿主操作系统限制在界内，并在 macOS、Linux 和 Windows 上可以整体撤回。
- 一个建立在 OpenAI 兼容协议之上的 provider 接口；首先支持 DeepSeek，任何端点都可以按 URL 接入。
- Fold 即投影：该行写出下一次请求所携带的页面，没有第二次模型调用，日志里也没有任何东西被丢弃。

这些保证、它们的代价以及边界见 [docs/safety.md](docs/safety.md)。PEARL 存在的原因见 [docs/story.md](docs/story.md)。

## 家族

每个 crate 都有自己的仓库。产品由本工作区构建；编辑器与 story crate 各自独立，好让宿主只取其中一个。

| Crate | 角色 | 仓库 |
|-------|------|------|
| `pearl-agent` | 产品：队列、界面、runner | [仓库](https://github.com/OverbearingPearl/pearl-agent) |
| `pearl-core` | 任务队列 | 本工作区 |
| `pearl-log` | 只追加日志，fold 即投影 | 本工作区 |
| `pearl-money` | 余额与价目表 | 本工作区 |
| `pearl-provider` | 一个 OpenAI 兼容接口 | 本工作区 |
| `pearl-runner` | 排空队列的循环 | 本工作区 |
| `pearl-tools` | 读、编辑、写、受限 shell | 本工作区 |
| `pearl-tui` | 单一焦点的界面 | 本工作区 |
| [`pearl-text`](https://github.com/OverbearingPearl/pearl-text) | 字符、光标、编辑词汇 | 文本地基 |
| [`pearl-vim`](https://github.com/OverbearingPearl/pearl-vim) | 把 vim 按键做成状态机 | 编辑器 |
| [`pearl-emacs`](https://github.com/OverbearingPearl/pearl-emacs) | 把 emacs 按键做成状态机 | 编辑器 |
| [`pearl-gwt`](https://github.com/OverbearingPearl/pearl-gwt) | Given-When-Then 故事 | 测试 |
| [`pearl-keys-playground`](https://github.com/OverbearingPearl/pearl-keys-playground) | 试用三种按键风格 | 演示 |

编辑器 crate 建立在 `pearl-text` 之上；产品建立在三者之上。家族里没有任何东西反向依赖产品。

### 谁依赖谁

箭头从**使用**的一方指向被使用的一方。当某个 crate 使用了某一层里的每一个 crate 时，箭头落在层框上，而不是散开指向各个成员；只依赖一部分时仍然点名到具体 crate。颜色标记层；只有内部 crate 显示其模块，且没有箭头落在模块上。灰色的虚线框是独立仓库：crate 边界是使用者被允许知道的全部。虚线箭头表示 dev 依赖，它们在跑故事时存在，在发布的可执行文件里不存在。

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

箭头从不指向上方：`core` 不依赖本家族中的任何东西，`pearl-money` 与 `pearl-provider` 并列，因为余额或价目表是关于某个 house 的事实，而不是关于队列的。`config/ci.toml` 声明了这些层，`make lint` 会拒绝逆着它们方向的依赖。图中省略了第三方 crate；它们是叶子，不携带任何 PEARL 的规则。

## 详情

| 文档 | 内容 |
|------|------|
| [docs/architecture.md](docs/architecture.md) | 单元、层、机制 |
| [docs/keys.md](docs/keys.md) | 界面按键、CLI 参数、网络、端点 |
| [docs/safety.md](docs/safety.md) | 限制、撤回、扇出，以及它们的代价 |
| [docs/story.md](docs/story.md) | 为什么是这个形状，以及它不是什么 |
| [docs/glossary.md](docs/glossary.md) | 本设计使用的词汇 |
| [docs/roadmap.md](docs/roadmap.md) | 承诺，以及证明它们的验收 |
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | 已定下的决策 |
| [AGENTS.md](AGENTS.md) | 工作在这里如何落地 |

除本文件和 [README.md](README.md) 之外，本文档树中的其它文档（包括 `docs/` 与 `AGENTS.md`）只有英文版本。

## 许可证

MIT。
