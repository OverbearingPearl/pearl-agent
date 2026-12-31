<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-header-dark.svg">
    <img src="docs/assets/readme-header-light.svg" alt="PEARL：以队列为中心的智能体开发环境" width="640">
  </picture>
</p>

<p align="center">
  <a href="https://crates.io/crates/pearl-agent"><img alt="crates.io" src="https://img.shields.io/crates/v/pearl-agent?style=for-the-badge&logo=rust&labelColor=0B0B0C&color=0E9FD8"></a>
  <a href="https://github.com/OverbearingPearl/pearl-agent/releases"><img alt="release" src="https://img.shields.io/github/v/release/OverbearingPearl/pearl-agent?style=for-the-badge&label=release&labelColor=0B0B0C&color=FF8A2A"></a>
  <a href="docs/architecture.md"><img alt="architecture" src="https://img.shields.io/badge/docs-architecture-FF8A2A?style=for-the-badge&labelColor=0B0B0C"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-3A78FF?style=for-the-badge&labelColor=0B0B0C"></a>
  <a href="Cargo.toml"><img alt="Rust 1.101+" src="https://img.shields.io/badge/rust-1.101%2B-D43DD0?style=for-the-badge&logo=rust&logoColor=white&labelColor=0B0B0C"></a>
</p>

<p align="center"><a href="README.md">English</a> · <b>简体中文</b></p>

<p align="center"><sub>本文为译文；如与英文版 README 不一致，以英文版为准。</sub></p>

# PEARL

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

每一条**线**有 2 个必备元数据——git 仓库根目录和分支——以及 1 个可选的 linked worktree：没有 worktree 的叫 **baseline**，行在该仓库自己的 checkout 中运行并直接提交到它的分支，不会请求合并；有 worktree 的叫 **workline**，行在那个 linked worktree 中运行，提交的工作会合并回同一仓库的 baseline。仓库根目录等于 Pearl 启动目录的线是 **default line**（没有 worktree 时为 default baseline，从它 fork 出的 workline 为 default workline）；superproject 中其他线都是 **submodule line**，无论嵌套多深、目录是否在 superproject 内。同一线上的行按顺序执行，多条线并行执行（默认同时两条，用 `N` 或 `: lanes <n>` 调节实时上限）。
一行结束时只提交这一行实际改过的路径：不会带走你 checkout 里原有的
未提交改动，也不会提交 submodule 指针；合并、变基和清理 worktree 交给 git。
命名严格区分：`line:rust` 是线名（默认线取启动仓库目录名），`branch:main` 是分支，`wt:/path` 是 linked worktree。启动时用 git 自己的 `.gitmodules` 递归发现 submodule（含嵌套和目录在 superproject 外的 submodule），并为每个 submodule 登记一条无 worktree 的 baseline，分支取它当前 checkout 的分支；派发沿仓库层级进行：一条线只会派发到自己仓库的 submodule baseline（superproject baseline 或 workline 可派发到它的 submodule baseline，submodule baseline 只能派发到自己的嵌套 submodule baseline），兄弟 submodule baseline 之间不互相派发，目标永远是 baseline；界面上有人时先问再派发——行会停下来并列出它将去往的每一条线，问题还挂着时这条线上不会有别的行开跑，只有 `y` 才搬动或扇出；按草稿自身形状读出的拆行会先开一张卡片列出要拆成的行，只有 `Enter` 才落地（ADR 236、244）；扇出到其他线的子行拿到的是整份草稿，所以它在自己的原话之前会先读到一条注记，说明自己属于哪条线（ADR 238）；这些 submodule 行都结束后，发起派发的那条线会自动开一行 continuation 汇总它们的答案；该 continuation 是一次性的，不会按标题再次自动路由。光标可以在线头与任务行之间自由移动，`a` 永远落在光标所在的线上——不管这条线是否正在跑；`l` 只是快速把光标跳到某条线的行首。在主界面按 `Tab` 在全部线、非空线和有任务在工作的线（正在运行，或在等人类回答问题）之间循环，默认线与光标所在线始终常驻。

按 `l` 打开线选择器（显示归属、状态计数、仓库根或 worktree、分支、行数、分类标签、首个问题与 `git merge` 提示）：
`⏎` 把光标移到该线行首，新任务随之归入该线；`m` 把当前行移动到该线；`c` 复制为待发副本；`L` 从该线 fork 编号
兄弟 workline（`rust-2` / `pearl/rust-2`），不需要输入任何东西；runner
在第一次运行该线时创建独立 worktree 和分支。多线时 queue 顶部显示每条线的
`●运行 ▶排队 ○等待` 数量与独立颜色，行首 `❯ ▾ ⑂ line:名字` 同色；选择器不再保留 `*` 列。
superproject 的 workline 还会把树内 submodule 从主 checkout 的本地子仓库物化为 line 自己的 linked worktree，因此整个 pearl 家族的任务在自己的 line 里就能看到完整树；line 回收时也会一并清理这些 submodule worktree。重试已结束的行会从全新的 attempt 开始：上一次的轮次仍保留在日志里作为账单记录，但不会重放进新对话。

- `a`：在光标所在的工作线添加普通任务（光标停在任务行上时插在该行之后；停在行首时归入该线），现阶段由 FreeHand 循环运行；`i` 插到列表最前（同样是普通任务行）；`o` 打开 oneshot 选择器（模型、推理强度，以及按真实数值输入的轮数、上行 fresh token（不含 cache）与费用上限——只有知道费用单位时才显示费用上限；默认均为 `∞`），选完再写任务，现阶段由 mini-swe-agent 循环在本行内完成。oneshot 行的推理强度是它自己的读数（`auto` 不发送任何推理字段），选择器按该行端点能表达的全部档位循环，与状态栏的 `e` 互不影响。
- 普通任务行现阶段沿用 FreeHand：FreeHand 的系统提示词（写明实际工具清单与有界检索引导，运行时段落放在末尾以便复用前缀缓存）、可编辑的 `.pearl-sessions/line-<line>/transcript.json`、bash 与 PEARL 产品工具、每轮末尾的 `[harness]` 状态行，模型不调用工具即结束。oneshot 行现阶段沿用 mini-swe-agent：只暴露 `bash` 工具、JSON observation、格式错误重试与 `COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT` 哨兵；它只在本行内完成，除回 baseline 的 merge 外不派发、不开新行，只受输入的轮数、fresh token 与费用上限约束。上下文窗口是模型事实而不是设置：从模型 id 解析，配有模型家族/house 回退，并从真实 overflow 报错中学习；压缩线固定为窗口的 90% 与 `window - 20,000` 安全余量中较早者，触线即告警并用模型生成的摘要替换旧历史、保留最新工作。状态栏固定显示该窗口与当前填充，不提供任何调整入口。
- `Tab`：在主界面循环切换全部线、非空线和有任务在工作的线（正在运行，或在等人类回答问题；默认线与光标所在线常驻）；正在写草稿时按 `Tab` 把草稿放下，按 `Enter` 回到草稿，草稿放下期间 `Tab` 仍可切换队列视图。
- `l`：打开工作线选择器（`Enter` 把光标移到该线行首，`m` 移动当前行，`c` 复制为待发副本，`L` fork 新线）；`L`：一键 fork 编号兄弟线。
- `␠`（空格）：开始或暂停光标这一条任务。
- `!`：让所有停下来的行继续：暂停的行和等待回答的行恢复；你新写还没开始的
  `⋄` 行保持不动。
- `c`：取消正在跑的行；已结束的行按 `c` 从列表移除，不删除分支，也不动
  worktree，更不会替你合并——这些用 git 自己完成。
- 没有撤销键：结束的行就是一次 git commit，回退用 git 的 `reset` / `revert`。

完整的按键表和所有启动参数见 [docs/keys.md](docs/keys.md)。

如果只需要一次非交互式请求，[`pearl-chat`](https://github.com/OverbearingPearl/pearl-chat)
复用同一套 provider crate，不打开队列界面：

```sh
cargo install pearl-chat
pearl-chat "summarize this repo"
```

## PEARL 保证什么

- 一个看得见的扁平任务队列，能在 runner 干活的同时随时编辑；固定视口只在
  光标越过边缘时滚动。每行属于一条线：必备的 git 仓库根目录和分支，加上可选的
  linked worktree。没有 worktree 的 baseline 在仓库自己的 checkout 里运行且从不
  合并；有 worktree 的 workline 合并回同一仓库的 baseline。同线串行、跨线并行。
- 编辑、写入、shell 这三类操作，统统被宿主操作系统的沙箱限制在允许的范围内；
  在 macOS、Linux 和 Windows 上，结束的行都会通过 PEARL 内置 commit 工具落成 git commit；
  工具在未提供提交说明时会请模型根据 diff 生成有意义的提交说明，
  历史回退统一交给 git，不再维护第二套撤销账本。
- Git 原生的运行文件卫生：启动时 PEARL 对每个仓库只批量调用一次 `git check-ignore`，
  再用 git 自己的忽略规则核对当前仓库与每个 submodule，并从各 submodule 的 `HEAD`
  读取当前分支；发现缺少规则时交互式地补写 `.gitignore`，再询问是否单独提交这次修改。
  一次性临时文件留在隐藏的 `.pearl-*` 下；随使用增长的日志与状态保持可见，
  命名为 `pearl-*`；配置路径不会被自动加入 `.gitignore`。
- 一套协议无关的 provider 契约，加上 OpenAI 兼容 chat completions、OpenAI
  Responses、Anthropic Messages 和原生 Gemini `generateContent` 协议实现：
  默认接 DeepSeek 官方端点 `https://api.deepseek.com` 与 `deepseek-flash`，任何兼容的端点填上 URL 就能接入。
- 上下文是模型事实而不是设置：唯一的固定策略——窗口的 90% 或 `window - 20,000` 安全余量中较早者——会把旧历史替换为模型写的摘要并保留最新工作。触线会告警，旧 transcript 归档在该行的 session 目录，只追加日志仍保存每一轮。

这些保证的边界、以及维持它们要付出什么代价，见
[docs/safety.md](docs/safety.md)。PEARL 为什么长成这个形状，见
[docs/story.md](docs/story.md)。

## 成本与速度

账单是每一轮重发内容之和，不只是窗口大小。PEARL 用一个小而固定的循环和一次明确的上下文重写压低它：

- **稳定前缀比重写前缀便宜。** 两次压缩之间，FreeHand 行保持同一段描述性系统提示词，把每轮消息追加到尾部；mini-swe-agent oneshot 行同样追加工具 observation。因此 provider 的前缀缓存能看到稳定头部，直到固定阈值触发唯一一次摘要重写；压缩前的 transcript 归档在 `.pearl-sessions/<row>/log/outputs/`，不会丢失。
- **完成的行交接它确立的事实。** 单行 handover 列出改动路径（最多三个名字，其余计数）、落地提交、承诺与实际花费，以及最后确立的结论。后面的行在已结束行原本的轮次位置读到这行，因此短追问不必重新调查同一棵树。
- **每一行只为自己树的约定付费。** 系统提示词只携带该行工作根的 `AGENTS.md` 与技能名，并在嵌套 git checkout 处停止；superproject 行不带兄弟仓库的指示，submodule 行收到自己树的指示。
- **工具结果只在进入线上时截断一次。** FreeHand bash 把完整输出保存在该行 session 的 `log/outputs/`，展示时在 10,000 字符以上做中段截断；read/search 有自己的预算；mini-swe-agent 的 observation 超过 10,000 字符时保留首尾各 5,000 并写 `elided_chars`。完整结果仍可按 `seq` 从日志读取。
- **状态栏读一分钟，而不是一帧噪声。** 上下文填充显示一分钟内的最大值，因为风险在于越过压缩线；缓存命中率、TTFT 与解码速率显示一分钟平均值，其中解码速率是按各轮运行时长加权的每分钟 token 速率，因此一次一两毫秒的突发轮不会把它放大。缓存命中率就在该平均值低于 90% 时告警，一次冷轮不会让健康的一分钟变红；解码速率就在它所显示的那个时间加权速率小于等于 200 token/s 时告警；TTFT 仍保留一分钟内最差样本用于告警——TTFT 大于等于 3 秒——这样一次慢轮不会被平均掉。一分钟内没有样本时保持最后一次读数，而不是掉回零。缓存命中率旁边同时显示本次启动的绝对上行 `up`；行报告和 telemetry 面板还会同时列出绝对 up、平均上下文、每轮 fresh、输出与工具输出字符数，避免高缓存命中率掩盖巨大上下文。
- **并发是实时旋钮，不是机器猜测。** 默认同时运行两条工作线，最多可用 `N` 或 `: lanes <n>` 放开到八条，同时启动时保留一个上限 worker 池待命。多条工作线共享端点的前缀缓存与 GPU batch，因此无上限默认值主要增加排队延迟和缓存驱逐（Little 定律；vLLM Automatic Prefix Caching、SGLang RadixAttention、PagedAttention）。同一工作线上的行仍然串行；`N` 与 `: lanes` 在下一次轮询生效，无需重启。

## 家族

产品由本工作区构建；provider crate、money 与 clipboard 工作区、
非交互式 `pearl-chat` 与 `pearl-keys-playground` CLI、`pearl-jira` 场景宿主、
编辑器 crate、终端与通用 TUI crate 与 story crate 各自独立成库，这样宿主可以只取用
自己需要的部分。

| Crate | 角色 | 仓库 |
|-------|------|------|
| `pearl-agent` | 产品：队列、界面、runner | [仓库](https://github.com/OverbearingPearl/pearl-agent) |
| `pearl-core` | 扁平任务队列、line 模型与状态机 | 本工作区 |
| `pearl-cost` | 每轮账单与累计花费 | 本工作区 |
| `pearl-gauge` | 界面读取的上下文填充、一分钟读数与花费 | 本工作区 |
| `pearl-settings` | 设置项、候选目录与 dialect 阶梯 | 本工作区 |
| `pearl-context` | 模型上下文窗口、压缩预算与前缀缓存策略 | 本工作区 |
| `pearl-runtime` | 共享句柄、工作线协调与 worker 生命周期 | 本工作区 |
| `pearl-image` | 图片证据与请求用的图片部件 | 本工作区 |
| `pearl-instructions` | 树为其中的工作携带的 `AGENTS.md` 指示 | 本工作区 |
| `pearl-skills` | 树与 pearl 的 home 提供的 `SKILL.md` 技能 | 本工作区 |
| `pearl-log` | 只追加日志与 handover 投影 | 本工作区 |
| `pearl-runner` | 普通行与 oneshot 行循环（现阶段分别沿用 FreeHand 与 mini-swe-agent）、派发、worktree 与 line 并发 | 本工作区 |
| `pearl-host` | 场景宿主的嵌入门面：一次运行与结构化结果 | 本工作区 |
| `pearl-tools` | 读、编辑、写、受限 shell | 本工作区 |
| `pearl-sandbox` | shell 的 OS 沙箱隔离 | 本工作区 |
| `pearl-git` | worktree、submodule/superproject 拓扑、工作位置、忽略规则与行提交 | 本工作区 |
| `pearl-ui` | PEARL 产品界面：队列列表、报告、按键与遥测 | 本工作区 |
| [`pearl-price`](https://github.com/OverbearingPearl/pearl-money) | 模型定价、折扣与花费估算 | money 工作区 |
| [`pearl-balance`](https://github.com/OverbearingPearl/pearl-money) | 账户余额与积分查询 | money 工作区 |
| [`pearl-money`](https://github.com/OverbearingPearl/pearl-money) | 定价与余额查询 CLI | money 工作区 |
| [`pearl-terminal`](https://github.com/OverbearingPearl/pearl-terminal) | 共享终端租约：探测、守护与事件循环 | terminal 工作区 |
| [`pearl-tui`](https://github.com/OverbearingPearl/pearl-tui) | 通用终端 UI 工具库：几何、适配、markdown 渲染、样式、宿主循环 | tui 工作区 |
| [`pearl-input`](https://github.com/OverbearingPearl/pearl-tui) | 草稿排版、光标定位与路径补全 | tui 工作区 |
| [`pearl-clipboard`](https://github.com/OverbearingPearl/pearl-clipboard) | 系统剪贴板的文字与图片 | clipboard 工作区 |
| [`pearl-provider`](https://github.com/OverbearingPearl/pearl-provider) | 协议无关的 provider 契约 | provider 工作区 |
| [`pearl-openai-chat-completions`](https://github.com/OverbearingPearl/pearl-provider) | OpenAI 兼容 chat completions 协议 | provider 工作区 |
| [`pearl-openai-responses`](https://github.com/OverbearingPearl/pearl-provider) | OpenAI Responses API 协议 | provider 工作区 |
| [`pearl-anthropic-messages`](https://github.com/OverbearingPearl/pearl-provider) | Anthropic Messages API 协议 | provider 工作区 |
| [`pearl-gemini-generate-content`](https://github.com/OverbearingPearl/pearl-provider) | 原生 Gemini generateContent 协议 | provider 工作区 |
| [`pearl-protocols`](https://github.com/OverbearingPearl/pearl-provider) | 协议选择 facade | provider 工作区 |
| [`pearl-chat`](https://github.com/OverbearingPearl/pearl-chat) | 非交互式模型 CLI | chat CLI |
| [`pearl-jira`](https://github.com/OverbearingPearl/pearl-jira) | 场景宿主：用 PEARL 做 Jira 分诊 | Jira 宿主 |
| [`pearl-text`](https://github.com/OverbearingPearl/pearl-text) | 字符、光标、编辑词汇 | 文本基础 |
| [`pearl-vim`](https://github.com/OverbearingPearl/pearl-vim) | vim 按键的状态机 | 编辑器 |
| [`pearl-emacs`](https://github.com/OverbearingPearl/pearl-emacs) | emacs 按键的状态机 | 编辑器 |
| [`pearl-gwt`](https://github.com/OverbearingPearl/pearl-gwt) | Given-When-Then 故事 | 测试 |
| [`pearl-gwt-macros`](https://github.com/OverbearingPearl/pearl-gwt) | `gwt!` 故事宏 | 测试 |
| [`pearl-keys-playground`](https://github.com/OverbearingPearl/pearl-keys-playground) | 试用三种按键风格 | 演示 |

两个编辑器 crate 都建立在 `pearl-text` 之上，协议 crate 建立在 provider 契约之上，
可执行程序通过 `pearl-protocols` 选择协议。业务 crate 只依赖契约。
家族里没有任何东西反过来依赖产品。

### 谁依赖谁

圆角框表示 crate，外层的分组是本工作区的分层。实线框由本工作区构建，
虚线框位于独立仓库，箭头不会指向模块。箭头由使用方指向被使用方。
如果某个 crate 用到了某一层里的每一个 crate，箭头就落在层框上，
而不逐条指向各成员；只用到其中一部分时，仍然点名到具体 crate。
虚线箭头是 dev 依赖：跑故事时存在，发布的可执行文件里没有。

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

工作区内部的依赖遵守分层顺序：`pearl-context` 与 `pearl-runtime` 位于 core 层
之下，`pearl-image` 位于 core 层最底部，`pearl-provider` 作为协议契约定在
core 之下。`pearl-instructions` 读取树为其中的工作携带的 `AGENTS.md`，
`pearl-skills` 读取树与 pearl 的 home 提供的 `SKILL.md` 技能，它站在
`pearl-instructions` 之上，好让同一棵树的指示与技能遵守同一套优先级。
`pearl-price` 与 `pearl-balance`
位于 money 工作区：定价是模型事实，余额是 house/账户事实，都不属于队列。
这些层次在 `config/ci.toml` 里声明，`make lint` 会拒绝违反分层的依赖。
第三方 crate 没有画进图里：它们都是叶子，不带任何 PEARL 的规则。
业务 crate 只依赖 `pearl-provider`；可执行程序通过 `pearl-protocols` 选择协议。
`pearl-clipboard` 是封装系统剪贴板与终端复制机制的独立适配器；
`pearl-chat` 是建立在 provider crate 与 `pearl-price` 之上的独立程序，
`pearl-keys-playground` 是建立在编辑器、剪贴板与通用 TUI crate 之上的独立演示程序，
它们都不属于本工作区。产品界面 crate `pearl-ui` 就在本工作区里，
建立在通用 `pearl-tui` 与 `pearl-input` crate 之上。
`pearl-git` 负责 git 事实——worktree、工作位置、忽略规则
与按行路径提交——让工具层和产品共用同一套 git 调用封装。

## 文档索引

| 文档 | 内容 |
|------|------|
| [docs/architecture.md](docs/architecture.md) | 单元、分层与机制 |
| [docs/keys.md](docs/keys.md) | 界面按键、命令行参数、网络与端点 |
| [docs/safety.md](docs/safety.md) | 沙箱限制、撤销、并发，以及它们的代价 |
| [docs/story.md](docs/story.md) | 为什么是这个形状，以及它不是什么 |
| [docs/testing.md](docs/testing.md) | 故事要求与测试层次 |
| [docs/glossary.md](docs/glossary.md) | 本设计使用的词汇 |
| [docs/roadmap.md](docs/roadmap.md) | 承诺，以及用来证明承诺的验收 |
| [docs/perf.md](docs/perf.md) | 度量方法、命令与减半目标 |
| [docs/ci-upstream.md](docs/ci-upstream.md) | 共享 `ci/` 套件里本仓库绕过的缺陷 |
| [docs/known-issues.md](docs/known-issues.md) | 已核实的问题指针：Windows 支持缺口与自动 dispatch |
| [docs/decisions/decisions.md](docs/decisions/decisions.md) | 已定下的决策 |
| [AGENTS.md](AGENTS.md) | 项目事实与必须遵守的约束 |

本文是 [README.md](README.md) 的中文版本。crate 名、命令、按键和术语保持
英文原文，方便与代码和 `docs/` 对照；除这两个 README 之外，其余文档
（`docs/` 下的各篇以及 `AGENTS.md`）只有英文版本。

## 许可证

MIT。
