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

## PEARL 保证什么

- 一个看得见的任务队列：数据上是一棵树，视图上却是单焦点的扁平列表，
  并且能在 runner 干活的同时随时编辑。
- 编辑、写入、shell 这三类操作，统统被宿主操作系统的沙箱限制在允许的范围内，
  并且在 macOS、Linux 和 Windows 上都能整批撤销。
- 在 OpenAI 兼容协议之上只暴露一套 provider 接口：默认接 DeepSeek，
  任何兼容的端点填上 URL 就能接入。
- 折叠（fold）即投影：这一行自己写出下一轮请求要携带的那一页，
  既不用再调一次模型，日志里也没有任何东西被丢掉。

这些保证的边界、以及维持它们要付出什么代价，见
[docs/safety.md](docs/safety.md)。PEARL 为什么长成这个形状，见
[docs/story.md](docs/story.md)。

## 家族

每个 crate 都有独立的仓库。最终产品由本工作区构建；两个编辑器 crate 和
story crate 单独成库，这样宿主可以只取用其中一部分。

| Crate | 角色 | 仓库 |
|-------|------|------|
| `pearl-agent` | 产品：队列、界面、runner | [仓库](https://github.com/OverbearingPearl/pearl-agent) |
| `pearl-core` | 任务队列 | 本工作区 |
| `pearl-log` | 只追加日志，折叠即投影 | 本工作区 |
| `pearl-money` | 余额与价目表 | 本工作区 |
| `pearl-provider` | 统一的 OpenAI 兼容接口 | 本工作区 |
| `pearl-runner` | 把队列干空的循环 | 本工作区 |
| `pearl-tools` | 读、编辑、写、受限 shell | 本工作区 |
| `pearl-tui` | 单焦点界面 | 本工作区 |
| [`pearl-text`](https://github.com/OverbearingPearl/pearl-text) | 字符、光标、编辑词汇 | 文本基础 |
| [`pearl-vim`](https://github.com/OverbearingPearl/pearl-vim) | vim 按键的状态机 | 编辑器 |
| [`pearl-emacs`](https://github.com/OverbearingPearl/pearl-emacs) | emacs 按键的状态机 | 编辑器 |
| [`pearl-gwt`](https://github.com/OverbearingPearl/pearl-gwt) | Given-When-Then 故事 | 测试 |
| [`pearl-keys-playground`](https://github.com/OverbearingPearl/pearl-keys-playground) | 试用三种按键风格 | 演示 |

两个编辑器 crate 都建立在 `pearl-text` 之上，产品则把三者都用上。
家族里没有任何东西反过来依赖产品。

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

依赖永远不朝上指：`core` 不依赖本家族里的任何东西；`pearl-money` 与
`pearl-provider` 并列，是因为余额和价目表描述的是某个服务商（house），
而不是队列。这些层次在 `config/ci.toml` 里声明，`make lint` 会拒绝
违反分层的依赖。第三方 crate 没有画进图里：它们都是叶子，不带任何 PEARL 的规则。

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
