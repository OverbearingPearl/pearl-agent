//! app --- the interactive surface: a queue, a focus, and a hand.
//!
//! The surface is the queue made editable. The human moves a single focus
//! cursor through the flat view and acts on the focused line with one key. The
//! editing round trip is visible: `take` lifts an unexecuted node into the hand
//! (a request held in the footer), the human edits it, and `place` puts it back
//! at a chosen position. The hand is the loose part made visible.
//!
//! Key handling is pure: it mutates the queue and the mode and needs no
//! terminal, so the stories drive it with synthetic keys.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crate::draft;
use pearl_core::{NodeId, NodeState, Position, Queue, QueueError, Request, RowsShown};
use pearl_gauge::{Charge, Gauge};
use pearl_price::Card;
use pearl_settings::{Keys, Settings};
use pearl_terminal::{Encoding as TerminalEncoding, Support, Terminal};
use pearl_text::{Buffer, Code, Command, Key, KeyMap, Outcome, Plain};
use pearl_tools::Scope;

/// How long after the last bill a balance ask waits, so the rounds of one
/// task become one question instead of one question per round.
const SPEND_SETTLE_MS: i64 = 500;

/// How long a balance ask keeps one slow wake alive while the fetcher works
/// in another task. Long enough for a round trip, short enough that a stalled
/// ask parks the surface instead of ticking forever.
const BALANCE_ASK_WINDOW_MS: i64 = 3_000;

/// A balance below this many units of its own currency is drawn in `alert`.
/// The comparison never converts: the vendor's number and its unit stay
/// together, so the threshold means ten of whatever unit the house reports.
const LOW_BALANCE: f64 = 10.0;

fn balance_value_is_low(value: &str) -> bool {
    value
        .trim()
        .replace(',', "")
        .parse::<f64>()
        .is_ok_and(|v| v < LOW_BALANCE)
}

/// One key, one row, one sentence. The bottom row and the key screen are two
/// views of this table, so a key named in one is named in the other and a key
/// whose job changes changes it in both. `row` is `None` when a contextual
/// line (the hand) or the header already shows the key where it applies: a
/// reading is learned beside the reading, not in a list of letters.
struct Verb {
    group: &'static str,
    /// The keys as the key screen prints them.
    keys: &'static str,
    /// The words the bottom row has room for.
    row: Option<&'static str>,
    /// Kept at the row's end, so a narrow window drops readings before it
    /// drops the way out.
    tail: bool,
    en: &'static str,
    zh: &'static str,
}

fn group_names(group: &str) -> (&'static str, &'static str) {
    match group {
        "start" => ("start", "开始"),
        "look" => ("look", "浏览"),
        "work" => ("work", "操作"),
        "record" => ("record", "记录"),
        _ => ("set", "设置"),
    }
}

/// One window's rule, one motion at a time: the window it moves, the keys this
/// style spells it with, and the sentence the help screen puts after them.
///
/// The help builds its three look rows from these, and `offered_keys` reads
/// them for `pearl --usage`. A report of the keys nobody pressed has to come
/// from the table the screen prints, or it will name a key that has moved --
/// which was the whole of what the counters got right.
/// The report's page, spelled the way this terminal can send it. Shift beside
/// Ctrl is a fact about the terminal, not about this program: the enhanced
/// encoding carries it and a legacy one drops it, where the same page back is
/// the capital letter under Alt.
fn emacs_page(capable: bool) -> (&'static str, &'static str) {
    if capable {
        ("C-M-v", "C-M-S-v")
    } else {
        ("C-M-v", "M-P")
    }
}

/// The report's ends, spelled the way this terminal can send them. A control
/// byte has no room for a shift and a bracket has no control byte, so `C-M-<`
/// exists only where the encoding names the modifiers instead.
fn emacs_ends(capable: bool) -> (&'static str, &'static str) {
    if capable {
        ("C-M-<", "C-M->")
    } else {
        ("M-<", "M->")
    }
}

struct Motion {
    window: &'static str,
    keys: String,
    en: &'static str,
    zh: &'static str,
}

fn motion(
    window: &'static str,
    keys: impl Into<String>,
    en: &'static str,
    zh: &'static str,
) -> Motion {
    Motion {
        window,
        keys: keys.into(),
        en,
        zh,
    }
}

/// The two windows' rules in the style the human chose, in the order a hand
/// uses them: a line, a page, the ends. `capable` is the terminal's
/// own answer -- a legacy terminal cannot send `Ctrl+Shift+v`, so the emacs
/// report names the key it can send instead.
fn motions(style: Keys, capable: bool) -> Vec<Motion> {
    let (page_down, page_up) = emacs_page(capable);
    let (oldest, newest) = emacs_ends(capable);
    match style {
        Keys::Plain => vec![
            motion("queue", "⇧⇩", "one task", "上/下一个任务"),
            motion("queue", "PgUp|PgDn", "one screen of them", "向上/下翻一屏"),
            motion(
                "queue",
                "Home|End",
                "the first task and the last",
                "第一个任务 / 最后一个任务",
            ),
            motion(
                "queue",
                "]|[",
                "the next and previous running row",
                "下一个和上一个运行行",
            ),
            motion("report", "Alt+⇧⇩", "one line", "上/下滚动一行"),
            motion("report", "Alt+PgUp|PgDn", "one screen", "向上/下翻一屏"),
            motion(
                "report",
                "Alt+Home|End",
                "the oldest line and back to the newest",
                "最旧的一行 / 回到最新一行",
            ),
        ],
        Keys::Vim => vec![
            motion("queue", "j|k", "one task", "上/下一个任务"),
            motion("queue", "f|b", "one screen of them", "向上/下翻一屏"),
            motion("queue", "C-d|C-u", "half a screen", "向上/下翻半屏"),
            motion(
                "queue",
                "gg|G",
                "the first task and the last",
                "第一个任务 / 最后一个任务",
            ),
            motion(
                "queue",
                "]|[",
                "the next and previous running row",
                "下一个和上一个运行行",
            ),
            motion("report", "M-j|M-k", "one line", "上/下滚动一行"),
            motion("report", "M-f|M-b", "one screen", "向上/下翻一屏"),
            motion("report", "M-C-d|M-C-u", "half a screen", "向上/下翻半屏"),
            motion(
                "report",
                "M-gg|M-G",
                "the oldest line and back to the newest",
                "最旧的一行 / 回到最新一行",
            ),
        ],
        Keys::Emacs => vec![
            motion("queue", "C-n|C-p", "one task", "上/下一个任务"),
            motion("queue", "C-v|M-v", "one screen of them", "向上/下翻一屏"),
            motion(
                "queue",
                "M-/|M-\\",
                "the first task and the last",
                "第一个任务 / 最后一个任务",
            ),
            motion(
                "queue",
                "M-}|M-{",
                "the next and previous running row",
                "下一个和上一个运行行",
            ),
            motion("report", "M-n|M-p", "one line", "上/下滚动一行"),
            motion(
                "report",
                format!("{page_down}|{page_up}"),
                "one screen",
                "向上/下翻一屏",
            ),
            motion(
                "report",
                format!("{oldest}|{newest}"),
                "the oldest line and back to the newest",
                "最旧的一行 / 回到最新一行",
            ),
            motion(
                "report",
                "C-l",
                "in a report, jump back to the newest",
                "在报告中直接回到最新一行",
            ),
            motion(
                "look",
                "C-l",
                "in a draft, the caret's row mid, top and bottom",
                "在草稿中把光标行移到中间、顶部或底部",
            ),
        ],
    }
}

/// One keyed row the help screen and `pearl --usage` can print.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub window: &'static str,
    pub keys: String,
    pub en: String,
    pub zh: String,
}

impl Binding {
    /// Whether any key in this row needs the enhanced keyboard encoding.
    pub fn needs_encoded_chords(&self) -> bool {
        needs_encoded_chords(&self.keys)
    }
}

/// Whether a written key needs the enhanced keyboard encoding: a letter
/// carrying Ctrl or Alt is folded into another byte on a plain terminal.
pub fn needs_encoded_chords(keys: &str) -> bool {
    keys.split(|c: char| c == '|' || c.is_whitespace())
        .filter(|token| !token.is_empty())
        .any(|token| {
            let mut rest = token;
            loop {
                if let Some(tail) = rest
                    .strip_prefix("Alt+")
                    .or_else(|| rest.strip_prefix("C-M-"))
                    .or_else(|| rest.strip_prefix("M-C-"))
                    .or_else(|| rest.strip_prefix("M-"))
                    .or_else(|| rest.strip_prefix("C-"))
                    .or_else(|| rest.strip_prefix("S-"))
                {
                    rest = tail;
                } else {
                    break;
                }
            }
            let mut chars = rest.chars();
            matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_alphabetic())
        })
}

/// Every binding this style can offer, before the terminal tier trims it.
fn full_bindings(style: Keys) -> Vec<Binding> {
    let mut all: Vec<Binding> = motions(style, true)
        .into_iter()
        .map(|m| Binding {
            window: m.window,
            keys: m.keys,
            en: String::from(m.en),
            zh: String::from(m.zh),
        })
        .collect();
    for verb in VERBS {
        all.push(Binding {
            window: verb.group,
            keys: verb_keys(verb, style),
            en: String::from(verb.en),
            zh: String::from(verb.zh),
        });
    }
    for (keys, en, zh) in editor_help(style) {
        all.push(Binding {
            window: "editor",
            keys,
            en,
            zh,
        });
    }
    all
}

/// The editor's own keys in both languages: the English table comes from the
/// editor crate, and the Chinese is translated here so a plain field is not
/// left wearing an English sentence with a Chinese suffix. A row this table
/// does not know keeps its English rather than inventing words.
pub(super) fn editor_help(style: Keys) -> Vec<(String, String, String)> {
    match style {
        Keys::Plain => pearl_text::plain_help()
            .into_iter()
            .map(|(keys, meaning)| {
                (
                    String::from(keys),
                    String::from(meaning),
                    String::from(plain_help_zh(keys, meaning)),
                )
            })
            .collect(),
        Keys::Vim => pearl_vim::help()
            .into_iter()
            .zip(pearl_vim::help_zh())
            .map(|((keys, meaning), (_, zh))| {
                (String::from(keys), String::from(meaning), String::from(zh))
            })
            .collect(),
        Keys::Emacs => pearl_emacs::help()
            .into_iter()
            .zip(pearl_emacs::help_zh())
            .map(|((keys, meaning), (_, zh))| {
                (String::from(keys), String::from(meaning), String::from(zh))
            })
            .collect(),
    }
}

fn plain_help_zh<'a>(keys: &str, meaning: &'a str) -> &'a str {
    match keys {
        "\u{21e6}|\u{21e8}" => "光标左/右移动一个字符",
        "\u{21e7}|\u{21e9}" => "光标上/下移动一行",
        "Home|End" => "跳到行首 / 行尾",
        "\u{232b}|Del" => "删除光标前 / 后的字符",
        "\u{23ce}" => "提交输入",
        "S-\u{23ce}|M-\u{23ce}" => "换行",
        "Tab|\u{241b}" => "离开输入框，并放下草稿",
        "C-z|C-y" => "撤销上一步编辑，或恢复",
        "C-a" => "全选草稿",
        "C-SPC" => "标记选区起点，或取消标记",
        "C-c|C-x|C-v" => "复制、剪切和粘贴选中的文字",
        "C-k|C-w" => "删除到行尾，或删除光标前的词",
        "C-f" => "查找：每输入一个字母缩小范围，C-f 继续查找，⏎ 确认，⎋ 或 C-g 把光标放回",
        "C-r" => "替换；未被并成退格键时 C-h 也是替换；⏎ 逐个匹配，按 y/n/!/q 处理",
        "Tab" => "在查找和替换输入框之间切换",
        "\\v" => "以 \\v 开头的查找使用共享的 lite 正则语法",
        _ => meaning,
    }
}

/// The bindings this style can honestly offer on a terminal of `support`.
pub fn bindings(style: Keys, support: Support) -> Vec<Binding> {
    let all = full_bindings(style);
    if support == Support::Full {
        return all;
    }
    all.into_iter()
        .filter(|binding| !binding.needs_encoded_chords())
        .collect()
}

/// The Chinese name a window's rule carries on the screen.
fn window_names(window: &str) -> &'static str {
    match window {
        "queue" => "队列",
        _ => "报告",
    }
}

/// Every key the row and the windows name, with the group the screen prints it
/// in.
///
/// `pearl --usage` reads this to say which keys a log never saw. The row is the
/// product's own inventory of keys, so an inventory kept anywhere else would
/// name a key that had since moved; the motions come from the same rules the
/// help screen prints.
pub fn offered_keys(style: Keys, capable: bool) -> Vec<(&'static str, String)> {
    let mut offered: Vec<(&'static str, String)> = Vec::new();
    for verb in VERBS {
        let (group, _) = group_names(verb.group);
        for name in counted(styled_key(verb, style)) {
            offered.push((group, name));
        }
    }
    for rule in motions(style, capable) {
        for name in counted(&rule.keys) {
            offered.push(("look", name));
        }
    }
    for arrow in ["⇧", "⇩", "⇦", "⇨"] {
        offered.push(("look", String::from(arrow)));
    }
    offered
}

/// A verb's keys as the chosen keyboard spells them.
///
/// An editor's hand reads `M-`; a plain keyboard has no such key written on it
/// and says `Alt`. It is one code either way, so this is only which letters the
/// screen uses -- and the row must use the same ones the report does, or the
/// help would teach a key the pane beside it spells differently.
/// The key a style actually gives this verb. Vim keeps bare `f` and `b` for
/// paging the queue, so files is reached with `F`. Every place that prints a
/// key has to print this one: a legend that still said `f` would teach a hand
/// to page the list when it asked for the files.
fn styled_key(verb: &Verb, style: Keys) -> &'static str {
    match (verb.keys, style) {
        ("f", Keys::Vim) => "F",
        ("⎋", Keys::Emacs) => "C-g",
        _ => verb.keys,
    }
}

fn verb_keys(verb: &Verb, style: Keys) -> String {
    let keys = styled_key(verb, style);
    match (style, keys.starts_with("Alt+")) {
        (Keys::Plain, _) | (_, false) => String::from(keys),
        (_, true) => counted(keys).join("|"),
    }
}

/// The names `named()` writes for the keys a rule spells the screen's way.
///
/// A rule is written for a hand, not for the counter: it says `Alt+⇧⇩` where
/// the counter says `M-⇧` and `M-⇩`, `Alt+PgUp|PgDn` where one `Alt+` covers
/// both halves, and `gg` where the log counts two presses of one key. The
/// translation is three rules long and lives here, beside `named()`, because
/// the two spellings are two halves of one key.
fn counted(keys: &str) -> Vec<String> {
    let alt = keys.starts_with("Alt+");
    let mut names = Vec::new();
    for key in keys.split('|') {
        let key = key.trim();
        let (prefix, rest) = if let Some(rest) = key.strip_prefix("Alt+") {
            ("M-", rest)
        } else if alt {
            ("M-", key)
        } else if let Some(rest) = key.strip_prefix("C-M-") {
            ("C-M-", rest)
        } else if let Some(rest) = key.strip_prefix("M-") {
            ("M-", rest)
        } else if let Some(rest) = key.strip_prefix("C-") {
            ("C-", rest)
        } else {
            ("", key)
        };
        for piece in pieces(rest) {
            let name = format!("{prefix}{piece}");
            names.push(match name.strip_prefix("M-C-") {
                Some(rest) => format!("C-M-{rest}"),
                None => name,
            });
        }
    }
    names
}

/// One written key as the presses it takes: a run of arrows is one glyph each,
/// and a chord of two like letters is that letter, pressed twice.
fn pieces(key: &str) -> Vec<String> {
    let arrows = |c: char| matches!(c, '⇧' | '⇩' | '⇦' | '⇨');
    if !key.is_empty() && key.chars().all(arrows) {
        return key.chars().map(|c| c.to_string()).collect();
    }
    let mut chars = key.chars();
    if let (Some(a), Some(b), None) = (chars.next(), chars.next(), chars.next())
        && a == b
        && a.is_ascii_alphabetic()
    {
        return vec![a.to_string()];
    }
    vec![String::from(key)]
}

const VERBS: &[Verb] = &[
    Verb {
        group: "start",
        keys: "a",
        row: Some("a add"),
        tail: false,
        en: "add a task on the line under the cursor, after the focused row when it rests on one; the row waits for ␠ to start it",
        zh: "在光标所在的线上新增任务；光标停在任务行上时插在该行之后，新行按 ␠ 才开始",
    },
    Verb {
        group: "start",
        keys: "o",
        row: Some("o oneshot"),
        tail: false,
        en: "a task that settles inside its own row and runs the oneshot row's uninterrupted loop: it opens no line and dispatches nothing but its merge back to the baseline; choose the model, effort, round ceiling, fresh-token ceiling and spend ceiling first (all ceilings start at ∞), then write the task",
        zh: "只在这一行里解决、按 oneshot 行不受干扰循环运行的任务：不开新行，除 merge 回 baseline 外不做任何 dispatch；先选模型、推理强度、round 上限、fresh token 上限与费用上限（默认均为 ∞），再写任务",
    },
    Verb {
        group: "start",
        keys: "␛",
        row: Some("␛ put back"),
        tail: false,
        en: "close whatever is open -- a prompt, a list, a screen, or the answer beside the work; on a question the line is showing, put that question down for good while the row keeps it",
        zh: "关闭当前打开的内容：输入行、选择清单、整屏，或工作旁边的回答；线上一行正在显示的问题，按 ␛ 把它从线上收走，行本身仍保留该问题",
    },
    Verb {
        group: "look",
        keys: "1|2|3",
        row: Some("1|2|3 panes"),
        tail: false,
        en: "show the queue, the report, or both on the screen",
        zh: "切换为只显示队列 / 只显示报告 / 两者都显示",
    },
    Verb {
        group: "look",
        keys: "d",
        row: Some("d telemetry"),
        tail: false,
        en: "open the telemetry dashboard: spend curves, tokens, latency, cache, memory, context window, the queue and the current house and model, on a screen of their own; Tab switches the time span and the keyboard's own motion keys scroll",
        zh: "打开遥测面板：花费曲线、token、延迟、缓存、内存、上下文窗口、队列，以及当前供应商和模型的明细，独占一屏；Tab 切换时间跨度，当前按键风格的移动键可滚动",
    },
    Verb {
        group: "look",
        keys: "?",
        row: None,
        tail: false,
        en: "open this table: every key the screen answers, grouped by what the hand is doing, with the editor's own keys below; scroll with the keyboard's own motion keys and close it with ␛",
        zh: "打开这张按键表：屏幕上的每个按键按操作分组，下面是编辑器键位；用当前按键风格的移动键滚动，␛ 关闭",
    },
    Verb {
        group: "look",
        keys: "v",
        row: None,
        tail: false,
        en: "read the focused task's request in full: a queue row shortens a long title where the screen ends",
        zh: "查看当前任务的完整原始输入：队列里的标题在屏幕边缘会被截断，这里显示全文",
    },
    Verb {
        group: "record",
        keys: "f",
        row: Some("f files"),
        tail: false,
        en: "read what the focused task touched: the writes it is on the hook for, oldest first, and the commands it ran",
        zh: "查看这条任务碰过的东西：它写过的文件（从旧到新）和运行过的命令",
    },
    Verb {
        group: "look",
        keys: "X",
        row: Some("X scope"),
        tail: false,
        en: "put a git-ignored path into discovery, or name a path with - in front to take it back: the header keeps the exceptions in sight",
        zh: "把被 git 忽略的路径加入可发现范围，或在路径前加 - 取消：顶栏会一直显示这些例外",
    },
    Verb {
        group: "work",
        keys: "Tab|⏎",
        row: None,
        tail: false,
        en: "when the queue has the keys, cycle the queue through all lines, non-empty lines and lines with a row at work (running, or waiting on a question for the human); Tab parks a focused draft and Enter brings it back to the words; Esc puts a draft down and a second Esc drops it",
        zh: "队列持有按键时，在全部线、非空线和有任务在工作的线（正在运行，或在等人类回答问题）之间循环；Tab 暂存正在编辑的草稿，Enter 把按键交还给草稿继续写；Esc 放下草稿，再按一次丢弃",
    },
    Verb {
        group: "work",
        keys: "i",
        row: Some("i first"),
        tail: false,
        en: "put a task at the front of the list on the line under the cursor; the new row waits for ␠",
        zh: "在光标所在的线把任务放到列表最前面；新行按 ␠ 才开始",
    },
    Verb {
        group: "work",
        keys: "C",
        row: Some("C carried"),
        tail: false,
        en: "jump to the newest row carried over from another line: it pins that line and puts the cursor on the copy, where `␠` sends it and `c` drops it",
        zh: "跳到最新一条从别的线复制过来的任务：固定它所在的线并把光标移到副本上，`␠` 发送，`c` 丢弃",
    },
    Verb {
        group: "work",
        keys: "l",
        row: Some("l lines"),
        tail: false,
        en: "open the line picker: Enter puts the cursor on that line's header so new tasks join it, `m` moves the focused row onto it, `c` copies it as a held carrier; shows repository, classification, state, worktree, branch, row count and merge hint",
        zh: "打开线选择器：回车把光标移到该线行首，新任务随之归入该线；`m` 把当前行移到该线，`c` 复制为待发副本；每行显示仓库、分类、状态、worktree、分支、行数和合并提示",
    },
    Verb {
        group: "work",
        keys: "L",
        row: Some("L new line"),
        tail: false,
        en: "fork a numbered sibling workline from the line under the cursor; outside `l` it opens the add draft on the new line, inside `l` it keeps the picker on the new line so `m` moves or `c` copies the focused row onto it; the runner creates its worktree on first use and never on the UI thread",
        zh: "从光标所在的线 fork 一条编号兄弟 workline；在 `l` 外直接打开新线的添加草稿，在 `l` 内则让选择器停在新线上，便于用 `m` 移动或 `c` 复制当前行；runner 在首次运行时创建 worktree，UI 线程不执行 git/IO",
    },
    Verb {
        group: "work",
        keys: "r",
        row: Some("r rewrite"),
        tail: false,
        en: "rewrite a live task where it is: a waiting or stopped one gets new words, a running one is re-planned around them, and it keeps its place and the work already done",
        zh: "就地改写当前任务：等待中或已暂停的任务换成新的说法，运行中的任务围绕新目标重新规划，位置和已经完成的工作都保留",
    },
    Verb {
        group: "work",
        keys: "s",
        row: Some("s steer"),
        tail: false,
        en: "say something to the focused task: a note while it is queued, running or paused, without stopping it, or the answer when it is waiting on you",
        zh: "对当前任务说一句话：排队、运行或暂停时作为补充提示，不打断它；它正在等你回答时，这句话就是回答",
    },
    Verb {
        group: "work",
        keys: "␠",
        row: Some("␠ pause"),
        tail: false,
        en: "one key for both ways: the row says which one this task takes -- `␠ pause` stops it where it is, `␠ run` lets a stopped one go on or starts one just written",
        zh: "一键两用，底行会按当前任务写明是哪一个：`␠ pause` 就地暂停，`␠ run` 让已暂停的任务继续，或启动刚写好的任务",
    },
    Verb {
        group: "work",
        keys: "R",
        row: Some("R retry"),
        tail: false,
        en: "run a finished task again from the start: one that failed, was cancelled, or already answered",
        zh: "把已经结束的任务从头再跑一遍：失败、取消或已经答完的都可以",
    },
    Verb {
        group: "work",
        keys: "!",
        row: Some("! resume"),
        tail: false,
        en: "resume every paused row or question left waiting -- the held `⋄` rows that have not begun stay where they are; each line of work still runs one round at a time",
        zh: "恢复所有已暂停或等待回答的行；尚未开始的 `⋄` 行保持不动；每条线仍然一次只跑一行",
    },
    Verb {
        group: "work",
        keys: "c",
        row: Some("c cancel"),
        tail: false,
        en: "the row names it for the row at hand: `c cancel` stops a live task, `c drop` takes a finished row off the list; the work stays in git",
        zh: "底行会按当前任务换词：`c cancel` 停止运行中的任务，`c drop` 把已结束的行从列表移除；工作成果都留在 git 里",
    },
    Verb {
        group: "record",
        keys: "y",
        row: Some("y copy"),
        tail: false,
        en: "copy the focused task to the system clipboard: its words, what the environment noted about it, and the answer, without the bills the report adds",
        zh: "把当前任务复制到系统剪贴板：任务内容、环境记录和答案，不含报告里的计量明细",
    },
    Verb {
        group: "look",
        keys: "T",
        row: Some("T reason"),
        tail: false,
        en: "show or hide the model's reasoning under each answer, the detail under each round's line, and the running command whole instead of one row",
        zh: "显示或隐藏每个回答下面的模型思考、每轮账单行下面的执行细节，以及运行中命令的完整内容（折叠时只占一行）",
    },
    Verb {
        group: "set",
        keys: "m|M",
        row: None,
        tail: false,
        en: "walk the models this endpoint offered, or pick one from the list: the header prints the model beside this key",
        zh: "切换端点提供的模型，或从清单里挑选一个：表头在这组键旁边显示当前模型",
    },
    Verb {
        group: "set",
        keys: "e",
        row: None,
        tail: false,
        en: "walk how hard the model thinks; auto lets the task decide",
        zh: "切换思考强度档位；auto 表示由任务自行决定",
    },
    Verb {
        group: "set",
        keys: "N",
        row: None,
        tail: false,
        en: "walk the number of worklines that may be in flight at once; lowering it keeps the shared endpoint\'s prefix cache warm and shortens every answer\'s queue",
        zh: "切换同时运行的 workline 数量；调低可保持共享端点的前缀缓存命中，并缩短每轮回答的等待时间",
    },
    Verb {
        group: "set",
        keys: "\\",
        row: None,
        tail: false,
        en: "switch the keyboard between plain, vim and emacs: the header names the one in use",
        zh: "在 plain、vim、emacs 三种按键风格之间切换：表头会显示当前风格",
    },
    Verb {
        group: "set",
        keys: "B",
        row: None,
        tail: false,
        en: "ask the selected row's house for its balance again, ignoring the refresh interval; a house with no balance endpoint stays silent",
        zh: "让当前任务所在供应商重新查询余额，忽略刷新间隔；不支持余额查询的供应商会保持沉默",
    },
    Verb {
        group: "set",
        keys: "S",
        row: Some("S save"),
        tail: false,
        en: "save these settings to ~/.pearl/config, so the next run starts with them",
        zh: "把当前设置保存到 ~/.pearl/config，下次启动直接沿用",
    },
    Verb {
        group: "set",
        keys: ":",
        row: Some(": set"),
        tail: false,
        en: "name a setting directly, for values the lists do not cover",
        zh: "直接输入一条设置命令，用于设置列表中未覆盖的值",
    },
    Verb {
        group: "set",
        keys: "q|C-c",
        row: Some("q quit"),
        tail: true,
        en: "quit, leaving the queue as it is; it waits while a task is running -- cancel the rows first -- and C-c puts a draft down and closes a list before it quits; in a plain field C-c copies instead",
        zh: "退出并保持队列原样；有任务正在运行时会等待退出，需先取消这些行；C-c 会先暂存草稿、关闭列表，然后才退出；在 plain 输入框中 C-c 是复制",
    },
];

/// The row's own order of groups: the keyboard of the row in front of the
/// cursor, from the keys that make a row work, through the keys that say what
/// it did, to the one key that reshapes the screen.
///
/// It is not the table's order, and the difference is how a row is fitted: it
/// is cut from its end, so whatever rides last is what a narrow terminal yields
/// first. A hundred columns used to keep `1|2|3 panes` -- which decides which
/// windows exist, and is pressed once a session -- and drop `␠ run`, the key a
/// row that has just landed asks for, while `f files` and `y copy`
/// sat ahead of the keys that start and stop work.
///
/// Help keeps the table's own order, because there a group is a page: pages
/// are found by scrolling to them, and a reference read in the order it is
/// written is worth more than one read in the order a hand moves. The words
/// are the table's in both places, which is the part that has to agree.
const ROW_GROUPS: [&str; 5] = ["start", "work", "record", "set", "look"];

/// The setting a list is choosing. One rule for all three: lowercase steps,
/// uppercase chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Model,
    /// Work lines to switch to or move the focused row onto.
    Lines,
    /// The addresses a candidate row can point at, for the row at this index
    /// or for a new one. A candidate is two fields, and the address is picked
    /// from what is already in use before an id is typed against it -- an
    /// endpoint is the half a human reuses.
    Endpoint(Option<usize>),
    /// The oneshot page: the readings a oneshot row carries. Lanes and the
    /// context window are not oneshot decisions and have no row here.
    Oneshot,
    /// The card that shows the rows a draft would be split into and waits for
    /// the human's yes. Its rows are the draft's own tasks.
    Split,
}

/// A draft the splitter read as several tasks, waiting for the human to say
/// yes. Nothing has been placed: the words, the line they were written for and
/// the readings a oneshot carries stay here until the answer comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSplit {
    /// The act the draft was typed for, so a refusal places it exactly as one
    /// row and a cancel can give the words back to the same prompt.
    pub kind: InputKind,
    /// The line the draft was opened on.
    pub line: Option<NodeId>,
    /// The draft as the human typed it, kept whole so a refusal places it
    /// exactly as one row.
    pub whole: String,
    /// The rows the splitter would make of it.
    pub tasks: Vec<String>,
    /// The readings a oneshot row carries, so every child keeps them.
    pub readings: Option<pearl_core::node::Oneshot>,
    /// Where the first row lands.
    pub position: Position,
    /// A notice the draft carried in, to repeat after the rows land.
    pub repeat: Option<String>,
}

/// Which lines the queue shows when several lines exist. The default line and
/// the line holding the cursor stay on screen in every view, so cycling views
/// never hides the row the human is standing on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineView {
    /// Every line's serial queue, grouped by line, on one screen.
    #[default]
    All,
    /// Lines that hold at least one row, plus the default and cursor lines.
    NonEmpty,
    /// Lines with a row at work (running, or waiting on a question for the
    /// human), plus the default and cursor lines.
    Running,
}

impl LineView {
    pub fn as_str(self) -> &'static str {
        match self {
            LineView::All => "all lines",
            LineView::NonEmpty => "non-empty lines",
            LineView::Running => "running lines",
        }
    }

    /// The next queue view in the Tab cycle.
    pub fn next(self) -> Self {
        match self {
            LineView::All => LineView::NonEmpty,
            LineView::NonEmpty => LineView::Running,
            LineView::Running => LineView::All,
        }
    }
}

/// Which language the key screen speaks. Two, because the screen is the one
/// place a name cannot be guessed from context -- and because the person who
/// asked for it works in both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    Zh,
}

impl Lang {
    pub fn header(self, keys: Keys) -> &'static str {
        match (self, keys) {
            (Lang::En, Keys::Plain) => "keys  (Tab Eng|中, ⇧⇩|PgUp|PgDn scroll, ⎋ closes)",
            (Lang::En, Keys::Vim) => "keys  (Tab Eng|中, j|k|PgUp|PgDn scroll, ⎋ closes)",
            (Lang::En, Keys::Emacs) => {
                "keys  (Tab Eng|中, C-n|C-p|C-v|PgUp|PgDn scroll, C-g closes)"
            }
            (Lang::Zh, Keys::Plain) => "按键  (Tab Eng|中, ⇧⇩|PgUp|PgDn 滚动, ⎋ 关闭)",
            (Lang::Zh, Keys::Vim) => "按键  (Tab Eng|中, j|k|PgUp|PgDn 滚动, ⎋ 关闭)",
            (Lang::Zh, Keys::Emacs) => "按键  (Tab Eng|中, C-n|C-p|C-v|PgUp|PgDn 滚动, C-g 关闭)",
        }
    }
}

/// One line of the key screen: the keys, and what they do in both languages.
#[derive(Clone)]
pub struct HelpRow {
    pub keys: String,
    pub en: String,
    pub zh: String,
}

impl HelpRow {
    pub fn text(&self, lang: Lang) -> &str {
        match lang {
            Lang::En => &self.en,
            Lang::Zh => &self.zh,
        }
    }
}

/// A question the surface asks the provider layer. A closure in a struct that
/// is copied and printed needs a name to print as.
#[derive(Clone)]
struct KeyProbe(std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>);

impl std::fmt::Debug for KeyProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyProbe")
    }
}

/// The shared clipboard the surface asks on a human's paste key. A trait
/// object in a struct that is copied and printed needs a name to print as;
/// the real one calls the platform, a story's returns fixed values (ADR 108,
/// ADR 110).
#[derive(Clone)]
pub(crate) struct ClipboardHandle(pearl_clipboard::AnyClipboard);

impl std::fmt::Debug for ClipboardHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ClipboardHandle")
    }
}

/// A clipboard that answers only the picture question, from a closure. Used
/// by `with_picture_probe` so a picture-only story keeps working and cannot
/// accidentally exercise the words path.
struct PictureOnlyClipboard(
    std::sync::Arc<dyn Fn() -> Option<pearl_clipboard::ClipboardPicture> + Send + Sync + 'static>,
);

impl std::fmt::Debug for PictureOnlyClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PictureOnlyClipboard")
    }
}

impl pearl_clipboard::Clipboard for PictureOnlyClipboard {
    fn read_picture(&self) -> Option<pearl_clipboard::ClipboardPicture> {
        (self.0)()
    }
    fn read_text(&self) -> Option<String> {
        None
    }
    fn write_text(&self, _words: &str) -> bool {
        false
    }
}

/// What the surface is doing: navigating, or typing into a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Input(Input),
}

/// A text prompt the human is typing into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub kind: InputKind,
    pub draft: Buffer,
    /// Pictures staged for this draft. The bytes wait in memory: a picture
    /// put down with `Esc` must leave no file behind, and a picture sent to
    /// the wrong row must not have been copied anywhere yet.
    pub pictures: Vec<StagedImage>,
    /// The words the draft's last kill or copy took out, waiting for a yank.
    ///
    /// It belongs to the draft rather than to the keystroke: a copy and the
    /// paste that puts it back are two keypresses, and the string has to
    /// outlive the first. The plain field is given it; vim and emacs keep
    /// their own rings.
    pub killed: String,
    /// Whether the caret is in the draft. A draft that loses the caret keeps
    /// its words and its rows: `Tab` takes the keys to the work and brings
    /// them back without asking the human to write it twice.
    pub focused: bool,
    /// The line the draft was opened on. A draft belongs to the line the
    /// cursor named when the key was pressed, not to whatever the cursor
    /// walks onto while the words are being typed: a row that settles under
    /// the cursor carries it to the next one, and the words were not written
    /// for that row's line.
    pub line: Option<NodeId>,
}

impl Input {
    pub fn new(kind: InputKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            draft: Buffer::new(text),
            pictures: Vec::new(),
            killed: String::new(),
            focused: true,
            line: None,
        }
    }

    /// Bind the draft to the line it was opened on.
    pub fn on(mut self, line: Option<NodeId>) -> Self {
        self.line = line;
        self
    }
}

/// A picture waiting in the draft. The reference carries the label and the
/// size; the bytes are held here until `Enter` makes the picture a row fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedImage {
    pub reference: pearl_image::ImageRef,
    pub bytes: Vec<u8>,
}

/// Which oneshot ceiling a numeric row edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OneshotField {
    /// The round ceiling; a positive whole number, `0` or negative for no
    /// ceiling.
    Rounds,
    /// The uplink fresh-token ceiling (cache reads excluded); a positive whole
    /// number, `0` or negative for no ceiling.
    Tokens,
    /// The spend ceiling; a positive amount, `0` or negative for no ceiling.
    Spend,
}

/// What committing the prompt will do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    /// Place a new task after the focus.
    Append,
    /// Place a new task at the front.
    InsertNow,
    /// Annotate a task with steering.
    Steer(NodeId),
    /// Answer the question a task is waiting on.
    Answer(NodeId),
    /// Replace a task's objective.
    Redirect(NodeId),
    /// Bill a knob that takes effect on the next request.
    Config,
    /// The address side of a candidate row, typed by hand because the list
    /// that offers the others has no row for this one.
    Endpoint(Option<usize>),
    /// The id side of a candidate row, against an address already chosen.
    /// An empty address is the launch endpoint, which the grammar calls `-`.
    ModelOf {
        row: Option<usize>,
        endpoint: String,
    },
    /// A path the human wants back in discovery though git ignores it.
    Scope,
    /// The task text of a oneshot row; its readings are the page's.
    Oneshot,
}

/// A ceiling on the oneshot page being typed in place, on its own row.
///
/// It is not a draft: no `Mode::Input`, no `input.draft`, nothing a plain
/// sentence or a pasted picture can collide with. The page stays up and the
/// row under the cursor is the field -- the buffer is the digits alone, the
/// caret is a character offset into it, and the error is what the last
/// keystroke made uncommittable, said before Enter is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneshotEdit {
    pub field: OneshotField,
    pub buffer: String,
    pub caret: usize,
    pub error: Option<String>,
}

impl InputKind {
    /// The row this draft aims at, when there is one. Pictures need a row:
    /// a new task does not exist until Enter places it, so a picture pasted
    /// into `a` would have nowhere to belong when the words landed.
    pub fn aim(&self) -> Option<NodeId> {
        match self {
            Self::Steer(id) | Self::Answer(id) | Self::Redirect(id) => Some(*id),
            _ => None,
        }
    }
}

/// Which pane holds the screen. The human is either watching what the model
/// is saying or reviewing what the queue holds, and the split is the resting
/// state between the two -- not a cage that makes both cramped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Panes {
    #[default]
    Split,
    Report,
    Queue,
}

/// The name a key is counted under: the same spelling the row and help use,
/// so a count can be read beside the key it belongs to.
fn named(key: KeyEvent) -> String {
    let mut name = String::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        name.push_str("C-");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        name.push_str("M-");
    }
    match key.code {
        KeyCode::Char(' ') => name.push('␠'),
        KeyCode::Char(c) => name.push(c),
        KeyCode::Enter => name.push('⏎'),
        KeyCode::Tab => name.push_str("Tab"),
        KeyCode::Esc => name.push('␛'),
        KeyCode::Backspace => name.push('⌫'),
        KeyCode::Up => name.push('⇧'),
        KeyCode::Down => name.push('⇩'),
        KeyCode::Left => name.push('⇦'),
        KeyCode::Right => name.push('⇨'),
        KeyCode::PageUp => name.push_str("PgUp"),
        KeyCode::PageDown => name.push_str("PgDn"),
        other => name.push_str(&format!("{other:?}")),
    }
    name
}

/// The first card for each `(house, model)` in a snapshot. A card for
/// `deepseek/deepseek-chat` answers both its full key and the model suffix
/// `deepseek-chat`, and the first card in file order wins, exactly as the
/// ordered scan did. Built once when the snapshot changes instead of scanning
/// every card for every bill on every frame.
#[derive(Debug, Clone, Default)]
struct CardIndex {
    len: usize,
    by_house: std::collections::HashMap<String, std::collections::HashMap<String, usize>>,
}

impl CardIndex {
    fn build(cards: &[Card]) -> Self {
        let mut by_house: std::collections::HashMap<
            String,
            std::collections::HashMap<String, usize>,
        > = std::collections::HashMap::new();
        for (index, card) in cards.iter().enumerate() {
            let models = by_house.entry(card.house.clone()).or_default();
            models.entry(card.key.clone()).or_insert(index);
            if let Some(suffix) = card.key.rsplit('/').next() {
                models.entry(suffix.to_string()).or_insert(index);
            }
        }
        Self {
            len: cards.len(),
            by_house,
        }
    }

    fn lookup(&self, house: &str, model: &str) -> Option<usize> {
        self.by_house.get(house)?.get(model).copied()
    }
}

/// One bill's price before it is spelled. The currency borrows from the card
/// that priced it, so walking a ledger allocates nothing to read a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Price<'a> {
    pub(crate) nano: u64,
    pub(crate) actual: bool,
    pub(crate) unit: &'a str,
}

impl Price<'_> {
    /// The price as the surface spells it: a bare amount for what the vendor
    /// invoiced, `≈` for an estimate.
    pub(crate) fn say(&self) -> String {
        telemetry::money(self.nano, self.actual, self.unit)
    }
}

/// The house and model a frame prices against. Resolved once per frame rather
/// than once per bill, so a ledger with sixty rounds reads the settings twice
/// instead of a hundred and twenty times.
#[derive(Debug, Clone)]
pub(crate) struct PriceContext {
    pub(crate) house: String,
    pub(crate) model: String,
}

/// The status row's spend line, and the readings it was computed from. A live
/// frame draws it thirty times a second; pricing every bill in the log for a
/// line that cannot have moved is a tax paid while typing. The clock is read
/// at whole seconds, the same granularity the window line speaks in.
#[derive(Debug, Clone)]
struct SpendCache {
    bills: usize,
    cards_epoch: u64,
    house: String,
    model: String,
    second: i64,
    items: Vec<String>,
}

/// One spend window's running price while the ledger is walked once. `priced`
/// is false when any selected bill could not be priced; a partial window is
/// left off the screen rather than read as the whole cost.
#[derive(Debug)]
pub(crate) struct WindowSpend {
    pub(crate) any: bool,
    pub(crate) priced: bool,
    pub(crate) by_unit: std::collections::BTreeMap<String, (u64, bool)>,
}

impl Default for WindowSpend {
    fn default() -> Self {
        Self {
            any: false,
            priced: true,
            by_unit: std::collections::BTreeMap::new(),
        }
    }
}

impl WindowSpend {
    fn add(&mut self, price: Option<Price<'_>>) {
        self.any = true;
        match price {
            Some(price) => telemetry::add_to(&mut self.by_unit, price),
            None => self.priced = false,
        }
    }

    pub(crate) fn nano(&self) -> u64 {
        self.by_unit
            .values()
            .fold(0u64, |acc, (nano, _)| acc.saturating_add(*nano))
    }

    pub(crate) fn say(&self) -> String {
        telemetry::by_unit_said(&self.by_unit)
    }
}

/// The interactive surface state.
#[derive(Debug, Clone)]
pub struct App {
    pub queue: Queue,
    /// Every key this run handed to an editor, a screen or the queue,
    /// counted by the name the screen uses. The count is the only evidence of
    /// whether a binding earns its place, and a key nobody pressed and a key
    /// nobody knew about look the same without it.
    pub usage: std::collections::BTreeMap<String, u64>,
    pub mode: Mode,
    /// A side question held outside the queue, until dismissed.
    /// Why the last key did nothing. A refused key that says nothing leaves the
    /// human guessing whether the tool is broken or they are.
    pub notice: Option<String>,
    /// The paths `Tab` has offered for the word under the caret. Alive only
    /// while the same word is being pressed on: any other key closes it.
    pub completion: Option<crate::completion::Completion>,
    /// The address pearl itself sends to. A row may name it, and the list
    /// shows it as the launch endpoint rather than twice.
    pub launch: String,
    /// The knobs, shared with the runner: an edit here is felt by the next
    /// request rather than by the next process.
    pub settings: Settings,
    /// Whose endpoint the key belongs to, when the source could say. An
    /// environment variable alone cannot; an authinfo machine name can.
    pub provider: Option<String>,
    /// What this process is holding, refreshed by the caller before a draw:
    /// the surface does not ask the OS, it shows what it was told.
    pub footprint: Option<String>,
    /// The ground the work stands on: directory, branch, sandbox. Refreshed
    /// by the caller; the surface shows what it was told.
    pub place: Option<String>,
    /// Where the work lands and what it is allowed to do there. The surface
    /// reads the ground each frame; the caller says which ground it is.
    pub workspace: std::path::PathBuf,
    pub policy: pearl_sandbox::Policy,
    /// Where this launch's shell may reach. Read when the ground is refreshed,
    /// so the header says what the human gave this launch.
    pub net: pearl_sandbox::Network,
    /// The discovery rule shared with the runner. The key `X` adds a path the
    /// human wants found; the header says how many stand.
    pub scope: Scope,
    /// A half-typed chord: emacs `C-x`, vim `g`. The next key completes it.
    chord_x: bool,
    pending_g: Option<bool>,
    /// The two editors behind the surface. Each holds only the state a buffer
    /// does not: emacs's one kill, vim's mode and register. They are both kept
    /// even while the other style is in use, because the style can change
    /// mid-draft and a half-typed paragraph outlives the keyboard.
    pub plain: Plain,
    pub emacs: pearl_emacs::Emacs,
    pub vim: pearl_vim::Vim,
    /// The columns the editors fold to. A draw reports the glass here and so
    /// does a resize; a key reads the latest width back out. The cell is
    /// shared because both the pane and the loop hold the surface by `&App`.
    draft_width: std::cell::Cell<usize>,
    /// Which row of the draft the emacs `C-l` cycle last put on the glass.
    /// `None` is the ordinary follow mode: the editor names the key, this
    /// surface owns the rows.
    recenter: Option<draft::CaretPlacement>,
    /// Text the surface has copied but not yet handed to the terminal: the
    /// loop owns stdout, and the surface only says what it decided.
    pub pending_copy: Option<String>,
    /// The draft asked to be edited in the human's own editor at the next
    /// gap between frames, when the loop owns the terminal and can drop raw
    /// mode for the child. The surface only says it wants out.
    pub pending_edit: bool,
    /// Questions the human has already put down. A task that asks again on the
    /// next frame would take the line back from someone who refused it once.
    declined: Vec<pearl_core::NodeId>,
    /// The row whose question the surface last put on the line itself. The
    /// notice is only a copy of a question the row already carries: clearing
    /// the line must not have the next frame put the same question straight
    /// back, and nothing else on the screen may take it down either, or a
    /// question nobody read would look like one nobody asked.
    asked_on_line: Option<pearl_core::NodeId>,
    /// The whole legend on a screen of its own, for a window too narrow to
    /// carry it and for a human who wants to read it once.
    /// How many rows a page is in each window. A page is what the drawing
    /// measured, so these are cells: the panes take `&App` to draw and hand
    /// back the height they were given, which is the only figure that matches
    /// the rows on the screen.
    pub queue_page: std::cell::Cell<usize>,
    /// The first row the list window shows. Fixed until the cursor walks
    /// past an edge, so stepping down a row does not scroll the list under
    /// the eye.
    pub list_top: std::cell::Cell<usize>,
    pub report_page: std::cell::Cell<usize>,
    pub help: bool,
    /// The telemetry dashboard, on a screen of its own. Read-only: the panes
    /// and the queue stay exactly as they were underneath.
    pub telemetry: bool,
    /// How far the telemetry dashboard is scrolled.
    pub telemetry_at: usize,
    /// The animation phase, advanced by the event loop on each frame while
    /// work is moving. A test draws at zero, so every story stays still.
    pub pulse: std::cell::Cell<u64>,
    /// The rows the dashboard was last given. The view leaves its height here
    /// so the next scroll can clamp against what is actually on the glass.
    pub telemetry_page: std::cell::Cell<usize>,
    /// The dashboard's total line count as last drawn. The cards rearrange at
    /// a width breakpoint, so the scroll clamp reads the count the glass was
    /// actually given rather than guessing from one nominal width.
    pub telemetry_total: std::cell::Cell<usize>,
    /// Which span the dashboard's curves cover.
    pub telemetry_horizon: telemetry::Horizon,
    /// The row the model list is highlighting, when it is open. The rows
    /// themselves are read from the settings each time, so an edit made from
    /// the list is in the list without a second copy to keep in step.
    pub picker: Option<usize>,
    /// Which setting the open list is choosing. The rows, the legend and what
    /// Enter does all follow from it; the movement keys do not.
    pub pick_kind: Pick,
    /// The oneshot ceiling being typed in place on its own row, when one is.
    /// Independent of the draft: closing the page drops it.
    pub oneshot_edit: Option<OneshotEdit>,
    /// A draft the splitter read as several rows, waiting for a yes. The
    /// card shows `tasks` and places nothing until the human answers.
    pub pending_split: Option<PendingSplit>,
    /// How far the key screen is scrolled. It is taller than a terminal now
    /// that every key carries its sentence, so it scrolls like the rest.
    pub help_at: usize,
    /// The body rows the key screen was last given, so the next scroll can
    /// clamp against what is actually on the glass.
    pub help_page: std::cell::Cell<usize>,
    /// The key screen's total body line count as last drawn, so neither its
    /// footer nor a scroll key has to rebuild every help group to know it.
    /// Zero means "not measured yet".
    pub help_total: std::cell::Cell<usize>,
    /// The language the key screen is written in. A reading choice, not a
    /// keystroke: it survives scrolling and closes with the screen.
    pub help_lang: Lang,
    /// Whether the focused task's request is open on a screen of its own. A
    /// queue row cuts a long title where the glass ends, and the rest of the
    /// request has to be readable somewhere or it is lost.
    pub read: bool,
    /// How far the request screen is scrolled, in wrapped lines.
    pub read_at: usize,
    /// The body rows the request screen was last given. The view leaves its
    /// height here so the next scroll can clamp against what is actually on
    /// the glass.
    pub read_page: std::cell::Cell<usize>,
    /// The request screen's total wrapped line count as last drawn, so End
    /// lands at the bottom the glass actually shows.
    pub read_total: std::cell::Cell<usize>,
    /// Words for the screen `read` shows instead of the focused request: what
    /// one task touched, asked for with `f` and built by the caller, who holds
    /// the ledger.
    pub read_text: Option<String>,
    /// What the read screen is showing when `read_text` holds it: the files a
    /// task touched, or a side question and its answer. `None` keeps the
    /// default titles for the request and the files.
    pub read_title: Option<String>,
    /// The row whose file list is open, asked for with `f`. The list is read
    /// straight from the queue on every frame, so a row that is still writing
    /// files shows them as they land instead of one snapshot taken at the key.
    pub files_open: Option<NodeId>,
    /// How far the file list is scrolled, in rows.
    pub files_at: usize,
    /// The body rows the file list was last given, so the next scroll can
    /// clamp against what is actually on the glass.
    pub files_page: std::cell::Cell<usize>,
    /// The file list's total row count as last drawn.
    pub files_total: std::cell::Cell<usize>,
    /// Whether a key can be found for an endpoint. Injected because finding
    /// one is the provider's business, not the surface's.
    key_probe: Option<KeyProbe>,
    /// The shared clipboard a human's paste key reads and an internal yank
    /// mirrors into. None until installed; the surface installs the platform
    /// reader at launch and a story installs fixed values (ADR 110).
    clipboard: Option<ClipboardHandle>,
    /// The last yank value mirrored out, so an unchanged register on the next
    /// key does not rewrite the clipboard. Reset when a clipboard is installed.
    last_mirrored_yank: Option<String>,
    /// `C-M-k` with three or more staged pictures asks which one to take
    /// back. The next digit is the picture's label, not a word in the draft;
    /// two or fewer keep the old last-in-first-out undo (ADR 113).
    picture_picker: bool,
    suggested: Vec<String>,
    /// The human asked to keep the knobs. One key saves all of them: a save
    /// per knob is a chore nobody performs, and the defaults then drift from
    /// what the screen says.
    pub save_requested: bool,
    /// Which pane has the screen.
    pub panes: Panes,
    /// How many lines the report is held back from its newest. Zero follows
    /// the answer as it arrives; a positive offset is the human reading back.
    pub report_back: usize,
    /// Whether the human has moved the report since the cursor last landed on
    /// a task. A settled task rests at its answer; the first scroll, or the
    /// key for the far end, says the bottom is where they want to be, and the
    /// rest is offered again only when another task takes the cursor.
    pub report_moved: bool,
    /// How many lines the report held when it was last drawn. The far end of
    /// a scrollback is a place only the view can measure, so the view leaves
    /// the measurement here and the next motion reads it.
    pub report_len: std::cell::Cell<usize>,
    /// Where the two panes were laid out on the last frame. A wheel event
    /// carries a screen cell but no notion of which window it landed in; the
    /// view leaves both rectangles here as it draws, so the event can be
    /// routed to the window under the pointer. A frame is drawn before the
    /// first event is read, so there is always a layout to route against.
    pub queue_rect: std::cell::Cell<Rect>,
    pub report_rect: std::cell::Cell<Rect>,
    /// The document's length when the human last walked back, so the distance
    /// they chose is carried across the rounds that landed since.
    pub report_seen: std::cell::Cell<usize>,
    /// When the last mouse event arrived. A fast wheel or a drag split
    /// mid-sequence leaves its tail (`M`, `m`, `d`, `?`, `;`) to be read as a
    /// key, so a bare character arriving in the same breath as a mouse event
    /// is treated as part of the mouse sequence rather than as a keypress --
    /// in a focused draft too, where a release's own `m` would otherwise be
    /// typed into the words being selected.
    last_mouse: std::cell::Cell<Option<std::time::Instant>>,
    /// The task the page was chosen in. A page belongs to a task, not to the
    /// window: a distance carried across a change of task is a distance nobody
    /// asked for in the report that arrives.
    report_of: Option<NodeId>,
    /// Whether the model's thinking is unfolded in the report. Folded by
    /// default: the answer is what the human came for.
    pub show_thinking: bool,
    /// Whether each round's own detail is unfolded under its bill line. Folded
    /// by default: the bill says what a round spent, and the detail is there
    /// for the reader who asks what the round was doing. `T` opens the thinking
    /// and this together: one key for the same question -- what did the run do
    /// on its way to the answer.
    pub show_rounds: bool,
    /// Whether the running row's act is unfolded whole in the report. Folded
    /// by default the act is one row, however many rows the command it names
    /// would take: a multi-line bash command alternating with a one-line one
    /// used to grow and shrink the document on every tool call, and the window
    /// rests at its end, so the whole report jumped. `T` unfolds it.
    pub show_command: bool,
    /// What the window holds, shared with the runner.
    pub gauge: Gauge,
    /// A slot the caller fills from a background fetch. The surface only
    /// reads it while drawing: a billing round trip never holds a key.
    pub balance_slot: Option<BalanceSlot>,
    /// The one-shot ask for a fresh balance, honored on the next driver tick.
    pub balance_signal: Option<pearl_balance::Signal>,
    /// The house the current reading belongs to. A key cannot ask a house
    /// that publishes no endpoint to answer.
    pub balance_house: Option<String>,
    /// The balance of the house the selected row uses, as last reported.
    pub balance: Option<BalanceState>,
    /// When that answer arrived, in milliseconds since the Unix epoch.
    pub balance_at: Option<i64>,
    /// How many bills the surface last looked at. `None` until it has looked
    /// once, so the bills a launch reads back from the log are not mistaken
    /// for a spend this launch just made.
    bills_seen: std::cell::Cell<Option<usize>>,
    /// When the newest bill landed, while its burst of rounds is still
    /// settling. Half a second of quiet is what turns a spend into a question.
    bill_at: std::cell::Cell<Option<i64>>,
    /// When a balance ask's wait ends; zero when none is outstanding. A
    /// fetch runs in another task, so the loop keeps one slow wake alive to
    /// paint the answer without waiting for the next key.
    balance_ask_until: std::cell::Cell<i64>,
    /// The slot contents when that ask went out, so a landed answer ends the
    /// wait at once instead of ticking to the deadline.
    balance_ask_seen: std::cell::RefCell<Option<(String, BalanceState, i64)>>,
    /// A rate card pinned by the caller, used as-is. A test pins one; the
    /// product does not -- it loads the whole snapshot with `with_cards` and
    /// lets the selected row pick the card at draw time.
    rate: Option<Card>,
    /// Every card in the price snapshot, each tagged with the house it
    /// prices. The selected row's house and model choose one at draw time, so
    /// pressing `m` cannot leave a price from the previous model on the line.
    cards: Vec<Card>,
    /// The card lookup built from `cards`, and a generation that moves when
    /// the snapshot does so no cached frame keeps yesterday's money.
    card_index: std::cell::RefCell<Option<CardIndex>>,
    cards_epoch: u64,
    /// The status row's last spend line and the readings it came from.
    spend_cache: std::cell::RefCell<Option<SpendCache>>,
    /// Whether this terminal speaks the enhanced keyboard encoding. Decided
    /// once, when the surface asks the terminal, and then read by the legend:
    /// a key the terminal cannot send is a key the legend must not name.
    /// The report the pane last laid out, and the readings it laid it out
    /// from. An idle screen is redrawn ten times a second, and laying a whole
    /// answer out again on each of those frames is a bill nobody asked for:
    /// ninety-odd rows of code become thousands of small allocations, most of
    /// them thrown away before the next frame.
    pub(crate) report: std::cell::RefCell<Option<crate::view::Laid>>,
    /// The reports laid out for the rows the cursor stood on recently, least
    /// recently visited first. Each entry carries the digest it was laid out
    /// from, so a slot answers only for the readings it was made of; walking
    /// the queue up and down finds the row it just left still laid out.
    pub(crate) report_slots: std::cell::RefCell<Vec<crate::view::Laid>>,
    /// The rows the queue pane last drew, and the readings they were laid out
    /// from. A live round redraws the list ten times a second while nothing on
    /// it moved; the same rows are handed back until one of the fields they
    /// were made of moves.
    pub(crate) list: std::cell::RefCell<Option<crate::view::Listed>>,
    /// The draft's key table, as the style and vim's mode last built it.
    /// Building it means asking the editor for its whole table and binding the
    /// host's three keys over it; doing that once per typed character charged
    /// every key press for a table nothing had changed.
    pub(crate) draft_keys:
        std::cell::RefCell<Option<(Keys, pearl_vim::Mode, Support, std::rc::Rc<KeyMap>)>>,
    pub keys_capable: bool,
    /// The support tier the terminal reached at launch. Bindings that need
    /// the enhanced keyboard encoding are cut when this is not `Full`.
    pub support: Support,
    /// The terminal's own name, as the probe reported it.
    pub terminal_name: String,
    /// The task the cursor was on, and the state it was in, as of the last
    /// frame. A task that settles has to be noticed once: noticed twice it
    /// would drag the cursor off the answer the human is reading.
    seen: Option<(NodeId, pearl_core::NodeState)>,
    /// Repositories a new line can target: (name, absolute path).
    pub line_repos: Vec<(String, std::path::PathBuf)>,
    /// Which queued-row layout line groups are shown in.
    pub line_view: LineView,
    /// Short-lived change flashes (new line, model, effort, lanes).
    pub flash: pearl_tui::Flash,
    /// Last visible position of the focused row, for a row removed elsewhere.
    cursor_at: Option<(NodeId, usize)>,
    /// The list revision and scope `cursor_at` was counted in. While both
    /// still match, the row has not moved, so a frame skips the O(n) position
    /// scan that only exists to keep `cursor_at` honest.
    cursor_epoch: Option<(u64, pearl_core::RowsShown)>,
    pub quit: bool,
    /// The human asked to leave while a row was still running: the runner
    /// stops taking new work and this surface exits once the row in flight
    /// has settled. A second `q` or `C-c` forces the exit at once.
    pub stopping: bool,
}

/// The display name of the fetcher's state, re-exported so a story can say
/// what the surface shows without importing the adapter that fetched it.
pub use pearl_balance::{BalanceState, Slot as BalanceSlot};

/// The name, as a single line of Unicode art. Plain letters when the window is
/// too narrow to spend columns on a wordmark.
pub fn wordmark() -> &'static str {
    "\u{1d5e3}\u{1d5d8}\u{1d5d4}\u{1d5e5}\u{1d5df}"
}

fn price_usage(cost: &pearl_cost::Cost) -> pearl_price::Usage {
    pearl_price::Usage {
        prompt_tokens: cost.up,
        completion_tokens: cost.down,
        cached_tokens: cost.cached,
        image_parts: cost.images,
        rounds: cost.rounds,
        actual_usd_nano: cost.actual_usd_nano,
    }
}

/// Where a line's rows run: its linked worktree when it has one, otherwise the
/// repository root. An unbound default line has neither yet and says so. A
/// Windows canonical path loses its `\\?\` marker on the way to the glass.
pub(crate) fn line_place(line: &pearl_core::Line) -> std::borrow::Cow<'_, str> {
    let place = match line.worktree_path() {
        Some(path) => path,
        None if line.repo.is_empty() => return std::borrow::Cow::Borrowed("launch root"),
        None => &line.repo,
    };
    pearl_core::paths::display(place)
}

/// What kind of line this is, in the vocabulary of the queue: a baseline runs
/// in its repository checkout, a workline in a linked worktree; the launch
/// repository's lines are the default lines, every other repository's lines
/// are submodule lines.
pub(crate) fn line_kind(line: &pearl_core::Line, is_default: bool) -> Option<&'static str> {
    if line.repo.is_empty() {
        return None;
    }
    Some(match (line.is_workline(), is_default) {
        (true, true) => "default workline",
        (true, false) => "submodule workline",
        (false, true) => "default baseline",
        (false, false) => "submodule baseline",
    })
}

/// Keep the distinguishing tail of a long path, so a worktree under a deep
/// superproject still names the line and slug that tell it apart.
pub(crate) fn tail_fit(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let tail: String = text.chars().skip(count - max).collect();
    format!("…{tail}")
}

impl App {
    pub fn new(queue: Queue) -> Self {
        let report_of = queue.focus();
        Self {
            queue,
            usage: std::collections::BTreeMap::new(),
            mode: Mode::Normal,
            notice: None,
            completion: None,
            launch: String::new(),
            settings: Settings::new("deepseek-flash"),
            provider: None,
            picker: None,
            pick_kind: Pick::Model,
            oneshot_edit: None,
            pending_split: None,
            help_at: 0,
            help_page: std::cell::Cell::new(1),
            help_total: std::cell::Cell::new(0),
            help_lang: Lang::En,
            key_probe: None,
            clipboard: None,
            last_mirrored_yank: None,
            picture_picker: false,
            suggested: Vec::new(),
            footprint: None,
            place: None,
            workspace: std::path::PathBuf::from("."),
            policy: pearl_sandbox::Policy::ReadOnly,
            net: pearl_sandbox::Network::Loopback,
            scope: Scope::default(),
            chord_x: false,
            pending_g: None,
            plain: Plain::new(),
            emacs: pearl_emacs::Emacs::new(),
            vim: pearl_vim::Vim::typing(),
            draft_width: std::cell::Cell::new(80),
            recenter: None,
            pending_copy: None,
            pending_edit: false,
            declined: Vec::new(),
            asked_on_line: None,
            queue_page: std::cell::Cell::new(10),
            list_top: std::cell::Cell::new(0),
            report_page: std::cell::Cell::new(10),
            help: false,
            telemetry: false,
            telemetry_at: 0,
            pulse: std::cell::Cell::new(0),
            telemetry_page: std::cell::Cell::new(20),
            telemetry_total: std::cell::Cell::new(0),
            telemetry_horizon: telemetry::Horizon::default(),
            read: false,
            read_at: 0,
            read_page: std::cell::Cell::new(1),
            read_total: std::cell::Cell::new(0),
            read_text: None,
            read_title: None,
            files_open: None,
            files_at: 0,
            files_page: std::cell::Cell::new(1),
            files_total: std::cell::Cell::new(0),
            save_requested: false,
            panes: Panes::Split,
            report_back: 0,
            report_moved: false,
            report_len: std::cell::Cell::new(0),
            queue_rect: std::cell::Cell::new(Rect::default()),
            report_rect: std::cell::Cell::new(Rect::default()),
            report_seen: std::cell::Cell::new(0),
            last_mouse: std::cell::Cell::new(None),
            report_of,
            show_thinking: false,
            show_rounds: false,
            show_command: false,
            report: std::cell::RefCell::new(None),
            report_slots: std::cell::RefCell::new(Vec::new()),
            list: std::cell::RefCell::new(None),
            draft_keys: std::cell::RefCell::new(None),
            gauge: Gauge::new(),
            balance_slot: None,
            balance_signal: None,
            balance_house: None,
            balance: None,
            balance_at: None,
            bills_seen: std::cell::Cell::new(None),
            bill_at: std::cell::Cell::new(None),
            balance_ask_until: std::cell::Cell::new(0),
            balance_ask_seen: std::cell::RefCell::new(None),
            rate: None,
            cards: Vec::new(),
            card_index: std::cell::RefCell::new(None),
            cards_epoch: 0,
            spend_cache: std::cell::RefCell::new(None),
            keys_capable: true,
            support: Support::Full,
            terminal_name: String::from("unknown terminal"),
            seen: None,
            line_repos: Vec::new(),
            line_view: LineView::All,
            flash: pearl_tui::Flash::default(),
            cursor_at: None,
            cursor_epoch: None,
            quit: false,
            stopping: false,
        }
    }

    /// Take the terminal the host probed before the screen entered.
    pub fn set_terminal(&mut self, info: &Terminal) {
        self.terminal_name = info.name().to_string();
        self.support = info.support();
        self.keys_capable =
            info.support() == Support::Full && info.encoding() == TerminalEncoding::Enhanced;
        // The probe measured how wide this terminal draws `╭` before the
        // screen entered; every `fit` measurement in this process reads it.
        crate::fit::set_width(info.width());
    }

    /// The screen answered whether the enhanced key flags went on. A full
    /// terminal that refused them falls back to the degraded tier.
    pub fn set_enhanced(&mut self, capable: bool) {
        self.keys_capable = capable && self.support == Support::Full;
        if !capable && self.support == Support::Full {
            self.support = Support::Degraded;
        }
    }

    /// The support tier this launch reached.
    pub fn support(&self) -> Support {
        self.support
    }

    /// The terminal's own name, as the probe reported it.
    pub fn terminal_name(&self) -> &str {
        &self.terminal_name
    }

    /// Whether anything on the surface is alive on its own: queued work or a
    /// running row. The flow of light on the title follows this, and so does
    /// the event loop's tick.
    pub fn busy(&self) -> bool {
        self.queue.moving()
    }

    /// Whether a bill landed inside its settle window and the balance ask is
    /// still owed. The loop keeps one delayed tick alive until it is paid.
    pub fn balance_waiting(&self) -> bool {
        self.bill_at.get().is_some()
    }

    /// Share the runner's reading of the window.
    pub fn with_gauge(mut self, gauge: Gauge) -> Self {
        self.gauge = gauge;
        *self.spend_cache.get_mut() = None;
        self
    }

    /// Hand the surface the balance of one house. A house with no endpoint is
    /// left silent even if a caller offers it a number.
    pub fn with_balance(mut self, house: &str, state: BalanceState, at: i64) -> Self {
        self.set_balance(house, state, at);
        self
    }

    pub fn set_balance(&mut self, house: &str, state: BalanceState, at: i64) {
        self.balance_house = Some(house.to_string());
        if !pearl_balance::supports(house) {
            self.balance = Some(BalanceState::Unsupported);
            self.balance_at = None;
            return;
        }
        self.balance_at = matches!(state, BalanceState::Ready(_) | BalanceState::Stale(_))
            .then_some(at)
            .or(self.balance_at);
        self.balance = Some(state);
    }

    /// Attach the mailbox a background fetch writes into.
    pub fn with_balance_slot(mut self, slot: BalanceSlot) -> Self {
        self.balance_slot = Some(slot);
        self
    }

    /// Attach the one-shot ask the `B` key sets and the fetcher hears.
    pub fn with_balance_signal(mut self, signal: pearl_balance::Signal) -> Self {
        self.balance_signal = Some(signal);
        self
    }

    /// Ask for a fresh balance because this launch spent. A balance moves when
    /// a key is charged, not when the clock passes, so the moment a bill lands
    /// is the moment the number can have changed. The ask waits for the burst
    /// of rounds a task sends to go quiet first, so one task costs one question
    /// rather than one per round, and an idle surface asks nothing at all --
    /// the refresh interval still owns the slow reading.
    pub fn balance_on_spend(&self, now: i64) {
        let count = self.gauge.bill_count();
        match self.bills_seen.get() {
            None => self.bills_seen.set(Some(count)),
            Some(seen) if count > seen => {
                self.bills_seen.set(Some(count));
                self.bill_at.set(Some(now));
            }
            _ => {}
        }
        if let Some(at) = self.bill_at.get() {
            if now.saturating_sub(at) >= SPEND_SETTLE_MS {
                self.bill_at.set(None);
                self.request_balance(now);
            }
        }
    }

    /// Ask the driver for a fresh balance. The ask itself lives in a shared
    /// signal; when a slot exists for the answer, remember what it held so the
    /// loop can keep one slow wake alive until a new reading lands.
    pub fn request_balance(&self, now: i64) {
        let Some(signal) = &self.balance_signal else {
            return;
        };
        signal.request();
        let Some(slot) = &self.balance_slot else {
            return;
        };
        *self.balance_ask_seen.borrow_mut() =
            slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.balance_ask_until
            .set(now.saturating_add(BALANCE_ASK_WINDOW_MS));
    }

    /// Whether an unanswered balance ask is still worth a wake. A changed
    /// slot ends the wait early; an answer that never comes gives up at the
    /// deadline, after which an idle screen parks again.
    pub fn balance_listening(&self, now: i64) -> bool {
        let until = self.balance_ask_until.get();
        if until == 0 {
            return false;
        }
        if now >= until {
            self.balance_ask_until.set(0);
            return false;
        }
        let Some(slot) = &self.balance_slot else {
            self.balance_ask_until.set(0);
            return false;
        };
        let landed = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if landed != *self.balance_ask_seen.borrow() {
            self.balance_ask_until.set(0);
            return false;
        }
        true
    }

    /// Pin one rate card, used as-is regardless of the selected row. The
    /// product loads the snapshot with `with_cards` instead; a pinned card is
    /// for a caller that already knows which card it wants.
    pub fn with_rate(mut self, card: Card) -> Self {
        self.rate = Some(card);
        self.cards_epoch = self.cards_epoch.wrapping_add(1);
        *self.card_index.get_mut() = None;
        *self.spend_cache.get_mut() = None;
        self
    }

    /// Load a price snapshot. The card is chosen at draw time from the
    /// selected row's house and model, so switching rows cannot leave a price
    /// from another house or model on the status line.
    pub fn with_cards(mut self, cards: Vec<Card>) -> Self {
        self.cards = cards;
        self.cards_epoch = self.cards_epoch.wrapping_add(1);
        *self.card_index.get_mut() = None;
        *self.spend_cache.get_mut() = None;
        self
    }

    /// The generation of the rate snapshot. A cached report, row or spend
    /// line folds this, so a refreshed card moves what is drawn without
    /// pricing every bill on every frame to discover it.
    pub(crate) fn cards_epoch(&self) -> u64 {
        self.cards_epoch
    }

    /// The house and model a frame prices against, read once. Every bill in
    /// the frame then prices against the same snapshot, so two lines on one
    /// screen cannot disagree about which rate is in force.
    pub(crate) fn price_context(&self) -> PriceContext {
        PriceContext {
            house: self.house_for_selection(),
            model: self.settings.chosen().model,
        }
    }

    /// The house the selected row bills. An empty-endpoint row speaks to the
    /// launch base, so the house comes from the effective address -- the same
    /// derivation the balance fetcher uses.
    pub(crate) fn house_for_selection(&self) -> String {
        let endpoint = self.settings.endpoint();
        let endpoint = if endpoint.trim().is_empty() {
            pearl_settings::catalog::normalize_endpoint(&self.launch)
        } else {
            endpoint
        };
        self.house(&endpoint)
    }

    /// The card for one bill: the house that billed it and the model that was
    /// actually asked for. Both must match exactly; no card from another
    /// house, and no card for a different model of this house, is borrowed.
    /// A pinned card is used as-is, for a caller that already knows its rate.
    fn card_for(&self, house: &str, model: &str) -> Option<&Card> {
        if let Some(pinned) = &self.rate {
            return Some(pinned);
        }
        let index = {
            let mut slot = self.card_index.borrow_mut();
            if slot
                .as_ref()
                .is_none_or(|index| index.len != self.cards.len())
            {
                *slot = Some(CardIndex::build(&self.cards));
            }
            slot.as_ref().and_then(|index| index.lookup(house, model))
        };
        index.map(|index| &self.cards[index])
    }

    /// The price of one charge with the card chosen at the hour it landed,
    /// the house that billed it and the model actually asked for. Borrows its
    /// currency from the card, so pricing a row allocates nothing. Shared with
    /// the status line's windows so the two readings cannot disagree.
    pub(crate) fn price_charge<'a>(
        &'a self,
        charge: &Charge,
        ctx: &PriceContext,
    ) -> Option<Price<'a>> {
        self.price_at(
            charge.at,
            charge.house.as_deref(),
            charge.model.as_deref(),
            &charge.cost,
            ctx,
        )
    }

    /// The same reading for a bill's fields, without building a `Charge` or
    /// cloning its house and model strings on the way.
    pub(crate) fn price_at<'a>(
        &'a self,
        at: i64,
        house: Option<&str>,
        model: Option<&str>,
        cost: &pearl_cost::Cost,
        ctx: &PriceContext,
    ) -> Option<Price<'a>> {
        if cost.rounds == 0 {
            return None;
        }
        if let Some(actual) = cost.actual_usd_nano {
            return Some(Price {
                nano: actual,
                actual: true,
                unit: "USD",
            });
        }
        let billed_house = house.unwrap_or(&ctx.house);
        let asked_model = model.unwrap_or(&ctx.model);
        let card = self.card_for(billed_house, asked_model)?;
        self.price_card(at, card, cost)
    }

    /// One bill priced against a card already resolved for its house and
    /// model.
    /// A ledger is mostly one house and one model, so a walk that holds the
    /// card across bills pays `card_for`'s index borrow and two string
    /// hashes once instead of once per bill.
    fn price_card<'a>(
        &self,
        at: i64,
        card: &'a Card,
        cost: &pearl_cost::Cost,
    ) -> Option<Price<'a>> {
        let nano = pearl_price::estimate_nano(card, &price_usage(cost), at).unwrap_or(0);
        Some(Price {
            nano,
            actual: false,
            unit: card.currency.as_str(),
        })
    }

    /// One bill's price, with no price when the bill has no time or no card
    /// can price it.
    pub(crate) fn price_bill<'a>(
        &'a self,
        bill: &pearl_cost::Bill,
        ctx: &PriceContext,
    ) -> Option<Price<'a>> {
        self.price_at(
            bill.at?,
            bill.house.as_deref(),
            bill.model.as_deref(),
            &bill.cost,
            ctx,
        )
    }

    /// One round's price as the report's line says it, or nothing when no
    /// card can price it. The same reading the status row's windows use, said
    /// the same way: a bare amount for what the vendor invoiced, `≈` for what
    /// a card estimates. A round without a time has no interval to price, so
    /// it stays tokens.
    pub(crate) fn round_money_with(
        &self,
        bill: &pearl_cost::Bill,
        ctx: &PriceContext,
    ) -> Option<String> {
        let price = self.price_bill(bill, ctx)?;
        (price.nano > 0).then(|| price.say())
    }

    /// One task's price: the sum of what its rounds cost, or nothing when one
    /// of its billed rounds cannot be priced. The price is summed before it is
    /// spelled, so the row reads one number rather than adding up strings.
    /// A task row's spend, summed per currency: charges in different units
    /// are never added into one number, they read as `mixed (N currencies)`,
    /// the same spelling the status line uses.
    pub(crate) fn node_money_with(
        &self,
        node: &pearl_core::Node,
        ctx: &PriceContext,
    ) -> Option<String> {
        let mut by_unit: std::collections::BTreeMap<String, (u64, bool)> =
            std::collections::BTreeMap::new();
        for bill in &node.bills {
            if bill.cost.rounds == 0 {
                continue;
            }
            let price = self.price_bill(bill, ctx)?;
            telemetry::add_to(&mut by_unit, price);
        }
        if by_unit.values().all(|(nano, _)| *nano == 0) {
            None
        } else {
            Some(telemetry::by_unit_said(&by_unit))
        }
    }

    /// The unit of a balance reading carried in the shared slot, when one
    /// landed. This is the live reading; a caller falls back to the static
    /// balance only when the slot holds nothing readable.
    pub(crate) fn slot_balance_unit(&self) -> Option<String> {
        let slot = self.balance_slot.as_ref()?;
        let guard = slot.lock().ok()?;
        let (_, state, _) = guard.as_ref()?;
        match state {
            BalanceState::Ready(b) | BalanceState::Stale(b) => Some(b.unit.clone()),
            _ => None,
        }
    }

    /// The balance as one status item, or nothing for a house that has no
    /// balance to show. The age is the age of the last successful reading:
    /// a failed refresh does not make the money younger.
    pub fn balance_item_at(&self, now: i64) -> Option<String> {
        if let Some(slot) = &self.balance_slot {
            if let Ok(guard) = slot.lock() {
                if let Some((_, state, at)) = guard.as_ref() {
                    return (state != &BalanceState::Unsupported)
                        .then(|| self.balance_line(state, *at, now));
                }
            }
        }
        let state = self.balance.as_ref()?;
        if state == &BalanceState::Unsupported {
            return None;
        }
        Some(self.balance_line(state, self.balance_at.unwrap_or(now), now))
    }

    fn balance_line(&self, state: &BalanceState, at: i64, now: i64) -> String {
        let when = || -> String {
            let left = pearl_balance::TTL_MS - now.saturating_sub(at);
            if left > 0 {
                format!("{}s", left / 1000)
            } else {
                String::from("due")
            }
        };
        match state {
            BalanceState::Unsupported => String::new(),
            BalanceState::Pending => String::from("bal …"),
            BalanceState::Failed => String::from("bal ?"),
            BalanceState::Ready(balance) => format!(
                "bal {} {}",
                pearl_price::money(&balance.value, &balance.unit),
                when()
            ),
            BalanceState::Stale(balance) => format!(
                "bal ~{} {}",
                pearl_price::money(&balance.value, &balance.unit),
                when()
            ),
        }
    }

    /// Whether the balance in force is below the low-balance line. Read from
    /// the same slot/state the status item comes from, so the alert style and
    /// the money can never disagree.
    pub(super) fn balance_is_low(&self) -> bool {
        let low = |state: &BalanceState| match state {
            BalanceState::Ready(balance) | BalanceState::Stale(balance) => {
                balance_value_is_low(&balance.value)
            }
            _ => false,
        };
        if let Some(slot) = &self.balance_slot {
            if let Ok(guard) = slot.lock() {
                if let Some((_, state, _)) = guard.as_ref() {
                    return low(state);
                }
            }
        }
        self.balance.as_ref().is_some_and(low)
    }

    /// Spend in three spans, spoken only as money. Token counts already sit
    /// on the first row as the total; a window that can only repeat them is
    /// left off the screen rather than spending a second row saying the same
    /// thing. A window earns a line only when the endpoint reported money for
    /// it or a rate card for the selected row can price it. `≈` marks an
    /// estimate, a bare amount what the vendor invoiced.
    ///
    /// Windows holding the same reading are named together, `5m/1h/1d`,
    /// instead of repeating one number three times. A short session does not
    /// spread three copies of its only bill across the row; the names split
    /// apart the moment an older bill leaves one window outside another.
    ///
    /// The ledger is walked once: each selected bill is priced once and
    /// added to every window that holds it, rather than walking and cloning
    /// three windows of the whole log on every frame.
    pub fn spend_items_at(&self, now: i64) -> Vec<String> {
        let ctx = self.price_context();
        self.spend_items_for(now, &ctx)
    }

    pub(crate) fn spend_items_for(&self, now: i64, ctx: &PriceContext) -> Vec<String> {
        let names = ["5m", "1h", "1d"];
        let windows = self.spend_windows(now, ctx);
        let mut groups: Vec<(String, String)> = Vec::new();
        for (name, window) in names.into_iter().zip(windows) {
            if !window.any || !window.priced || window.nano() == 0 {
                continue;
            }
            let said = window.say();
            if let Some((label, _)) = groups.iter_mut().find(|(_, held)| *held == said) {
                label.push('/');
                label.push_str(name);
            } else {
                groups.push((name.to_string(), said));
            }
        }
        groups
            .into_iter()
            .map(|(label, said)| format!("{label}{said}"))
            .collect()
    }

    /// The three spend windows read in one pass over the ledger. Each selected
    /// bill is priced once and added to every window whose span holds it.
    pub(crate) fn spend_windows(&self, now: i64, ctx: &PriceContext) -> [WindowSpend; 3] {
        let mut windows: [WindowSpend; 3] = std::array::from_fn(|_| WindowSpend::default());
        // The card is resolved for the run of bills that name the same house
        // and model, not once per bill: `card_for` borrows the index slot and
        // hashes two strings, which on a long log was fourteen times the cost
        // of the pricing arithmetic it feeds.
        let mut last: Option<(String, String, Option<&Card>)> = None;
        self.gauge.for_each_windowed(now, |charge, mask| {
            if !charge.house.as_deref().is_none_or(|h| h == ctx.house) || charge.cost.rounds == 0 {
                return;
            }
            let price = match charge.cost.actual_usd_nano {
                Some(nano) => Some(Price {
                    nano,
                    actual: true,
                    unit: "USD",
                }),
                None => {
                    let house = charge.house.as_deref().unwrap_or(&ctx.house);
                    let model = charge.model.as_deref().unwrap_or(&ctx.model);
                    let held = matches!(
                        &last,
                        Some((h, m, _)) if h.as_str() == house && m.as_str() == model
                    );
                    let card = if held {
                        last.as_ref().and_then(|(_, _, card)| *card)
                    } else {
                        let card = self.card_for(house, model);
                        last = Some((house.to_string(), model.to_string(), card));
                        card
                    };
                    card.and_then(|card| self.price_card(charge.at, card, &charge.cost))
                }
            };
            for (index, window) in windows.iter_mut().enumerate() {
                if mask & (1 << index) != 0 {
                    window.add(price);
                }
            }
        });
        windows
    }

    /// One round's price as the report's line says it, or nothing when no card
    /// can price it. The same reading `price_charge` gives the status row's
    /// windows, said the same way: a bare amount for what the vendor invoiced,
    /// `≈` for what a card estimates. A round without a time has no interval
    /// to price, so it stays tokens.
    pub fn round_money(&self, bill: &pearl_cost::Bill) -> Option<String> {
        let ctx = self.price_context();
        self.round_money_with(bill, &ctx)
    }

    /// Say where the work lands and under which sandbox, so the surface can
    /// name the ground rather than leave the human to guess it.
    pub fn with_place(
        mut self,
        root: impl Into<std::path::PathBuf>,
        policy: pearl_sandbox::Policy,
    ) -> Self {
        self.workspace = root.into();
        self.policy = policy;
        self
    }

    /// Say where this launch's shell may reach, so the ground the header
    /// prints names the network the human gave it.
    pub fn with_net(mut self, net: pearl_sandbox::Network) -> Self {
        self.net = net;
        self
    }

    /// Share the runner's discovery scope, so a key here reaches its search.
    pub fn with_scope(mut self, scope: Scope) -> Self {
        self.workspace = scope.root().to_path_buf();
        self.scope = scope;
        self
    }

    /// Share the runner's configuration, so the surface edits the same knobs.
    /// Name the house the endpoint belongs to, for the status line.
    /// Ask this before claiming a row has a key. Without one the surface says
    /// nothing about keys rather than guessing.
    /// Addresses the surface was told about but no row names yet -- the
    /// machines a key already exists for. They are offers, not choices.
    pub fn with_suggested_endpoints(mut self, addresses: Vec<String>) -> Self {
        self.suggested = addresses;
        self
    }

    /// Repositories offered when creating a work line.
    pub fn with_line_repos(mut self, repos: Vec<(String, std::path::PathBuf)>) -> Self {
        self.line_repos = repos;
        self
    }

    pub fn with_key_probe(mut self, probe: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        self.key_probe = Some(KeyProbe(std::sync::Arc::new(probe)));
        self
    }

    /// Install a clipboard that answers only the picture question. Kept for
    /// the picture stories written before the shared clipboard; new callers
    /// should use `with_clipboard`.
    pub fn with_picture_probe(
        mut self,
        probe: impl Fn() -> Option<crate::picture::ClipboardPicture> + Send + Sync + 'static,
    ) -> Self {
        self.clipboard = Some(ClipboardHandle(std::sync::Arc::new(PictureOnlyClipboard(
            std::sync::Arc::new(probe),
        ))));
        self
    }

    /// Install the shared clipboard. The surface installs the platform
    /// clipboard at launch; a story installs fixed values so no test forks a
    /// platform command (ADR 110).
    pub fn with_clipboard(mut self, clipboard: pearl_clipboard::AnyClipboard) -> Self {
        self.clipboard = Some(ClipboardHandle(clipboard));
        self
    }

    pub fn with_provider(mut self, name: impl Into<String>) -> Self {
        self.provider = Some(name.into());
        self
    }

    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// The address pearl itself sends to, so the list can offer it once: as
    /// the launch endpoint, not again under its URL.
    pub fn with_launch(mut self, endpoint: impl Into<String>) -> Self {
        self.launch = endpoint.into();
        self
    }

    /// Report the outcome of one action: keep what worked, say what did not.
    /// The queue's own reason is the message -- it names the state the task is
    /// in and the state the move needed, which is what the human has to know.
    /// Say a key cannot act on this task, before it asks for words it cannot
    /// use: the queue's own wording, so the two refusals never disagree.
    fn refused(&mut self, said: &str, verb: pearl_core::Verb, id: NodeId, found: NodeState) {
        self.notice = Some(format!(
            "{said}: {}",
            self.reason(&verb.wrong_state(id, found))
        ));
    }

    fn did<T>(&mut self, verb: &str, outcome: Result<T, QueueError>) -> Option<T> {
        match outcome {
            Ok(value) => {
                self.notice = None;
                self.follow();
                Some(value)
            }
            Err(why) => {
                self.notice = Some(format!("{verb}: {}", self.reason(&why)));
                None
            }
        }
    }

    /// Move to the next arrangement of the two panes.
    /// Give the screen to one window, or share it. There is no pane focus:
    /// every key already names its window, so a layout is a layout and not a
    /// mode the next keypress has to be interpreted against.
    pub fn set_panes(&mut self, panes: Panes) {
        self.panes = panes;
    }

    /// How far back the window can sit: the document's length less the pane it
    /// is drawn in, or nothing while no drawing has measured either.
    fn report_room(&self) -> Option<usize> {
        let len = self.report_len.get();
        (len > 0).then(|| len.saturating_sub(self.report_page.get()))
    }

    /// How far back the answer rests: the distance from the end of the
    /// document to the row the settled task's answer begins on. The window
    /// opens there, and a motion from there has to measure itself from the
    /// same place rather than from the bottom.
    fn report_rest(&self) -> usize {
        match (self.report_room(), crate::view::report_answer(self)) {
            (Some(room), Some(answer)) => room.saturating_sub(answer.min(room)),
            _ => 0,
        }
    }

    /// How far back the window sits now: the distance the human asked for,
    /// carried across whatever the document has done since they asked.
    ///
    /// A distance from the end is the right place for a window that follows the
    /// work: the newest line keeps being the newest line. It is the wrong place
    /// for a human who walked back -- that window is pinned to the end of a
    /// document still being written, so every round that lands drags the words
    /// up the pane at the speed of the work, and reading back through a running
    /// task is a race the reader cannot win. Past the newest line the page is
    /// pinned to the rows it holds instead: what it showed, it keeps showing.
    ///
    /// The oldest screen is its own sentinel and stays the first screen however
    /// long the document becomes, and at the newest there is nothing to hold:
    /// following the work is the promise there.
    pub fn report_held(&self) -> usize {
        if self.report_back == 0 || self.report_back == usize::MAX {
            return self.report_back;
        }
        let len = self.report_len.get();
        let seen = self.report_seen.get();
        let held = if len >= seen {
            self.report_back.saturating_add(len - seen)
        } else {
            self.report_back.saturating_sub(seen - len)
        };
        match self.report_room() {
            None => held,
            Some(room) => held.min(room),
        }
    }

    /// The page is the focused task's.
    ///
    /// Reading back is a place in one task's report, and only that task's
    /// report has those rows. When the cursor lands somewhere else -- a key,
    /// or a settle that hands the cursor on -- the pane below is a different
    /// document, and a reader starts it where a reader starts: the newest line.
    /// Called after every key and every settle, so no path that moves the
    /// cursor has to remember to say so.
    fn settle_page(&mut self) {
        let now = self.focused();
        self.settle_page_to(now);
    }

    /// The same, when the caller already knows which row is focused.
    fn settle_page_to(&mut self, now: Option<NodeId>) {
        if now != self.report_of {
            self.report_of = now;
            self.report_back = 0;
            self.report_moved = false;
        }
    }

    /// Scroll the report: negative reads back, positive returns to the newest.
    /// A window is one screen tall, so its furthest place is the top of the
    /// first full screen -- not the end of the text less one line, which is a
    /// window shorter than the pane. Clamped at both ends: at the newest line,
    /// and at that first screen, so a page key at the top stays full.
    pub fn scroll_report(&mut self, lines: isize) {
        let rested = !self.report_moved && self.report_back == 0;
        self.report_moved = true;
        self.report_back = if rested {
            self.report_rest()
        } else {
            self.report_held()
        };
        self.report_seen.set(self.report_len.get());
        if self.report_back == usize::MAX {
            self.report_back = self.report_room().unwrap_or(0);
        }
        if lines < 0 {
            self.report_back = self.report_back.saturating_add(lines.unsigned_abs());
        } else {
            self.report_back = self.report_back.saturating_sub(lines as usize);
        }
        if let Some(room) = self.report_room() {
            self.report_back = self.report_back.min(room);
        }
    }

    /// The oldest line of the report. The count is not known here -- wrapping
    /// decides it -- so this asks for the far end and the view clamps it.
    pub fn report_oldest(&mut self) {
        self.report_moved = true;
        self.report_back = usize::MAX;
    }

    /// The newest line: the far end, asked for by name rather than reached by
    /// paging. A settled task rests at its answer, so the key that says "the
    /// end" has to say it out loud.
    pub fn report_end(&mut self) {
        self.report_moved = true;
        self.report_back = 0;
    }

    /// Open or fold the thinking of the focused task, the detail under each
    /// of its rounds, and the act on hand, as one key: all three answer what
    /// the task did on its way to the answer. The act on hand is the one this
    /// key also keeps from jittering: folded it is one row however many rows
    /// the command names, and unfolded the command is laid out whole. A task
    /// that has none of the three says so, rather than leaving the key looking
    /// broken.
    pub fn toggle_thinking(&mut self) {
        let Some(id) = self.focused() else {
            self.notice = Some(String::from("thinking: nothing is focused"));
            return;
        };
        let (has_thought, has_rounds, has_act) = self.queue.with_task(id, |node| {
            node.map_or((false, false, false), |n| {
                (
                    n.reasoning.is_some(),
                    !n.bills.is_empty(),
                    n.result.is_none()
                        && n.error.is_none()
                        && n.activity
                            .as_deref()
                            .is_some_and(|act| act.lines().count() > 1),
                )
            })
        });
        if !has_thought && !has_rounds && !has_act {
            self.notice = Some(String::from("no thinking recorded for this task"));
            return;
        }
        self.show_thinking = !self.show_thinking;
        self.show_rounds = !self.show_rounds;
        self.show_command = !self.show_command;
        // The doors open and close in place: the reader's place in the
        // report is where they left the screen, not back at the answer.
        // The held offset already follows the rows it is anchored to as
        // the report grows and shrinks, so pressing T never moves the page.
        self.pin_report_place();
    }

    /// Hold the window on the line it is showing before the report changes
    /// length, so an open or fold keeps the reader's place instead of letting
    /// the rows above push the page around. A window still resting at the
    /// answer stays resting; one the reader walked back stays at its line.
    fn pin_report_place(&mut self) {
        if self.report_back == 0 && !self.report_moved {
            return;
        }
        self.report_moved = true;
        self.report_seen.set(self.report_len.get());
        if self.report_back == usize::MAX {
            return;
        }
        self.report_back = self.report_held();
    }

    /// Take back what the human's editor wrote, as one step of the draft's
    /// undo history: the whole old text goes out and the whole new text comes
    /// in inside one group, so a single undo puts the draft back as it was. A
    /// child that would not start, or left with a bad code, says why and
    /// leaves every word where it stood.
    pub fn settle_edit(&mut self, outcome: Result<String, String>) {
        self.pending_edit = false;
        let Mode::Input(input) = &mut self.mode else {
            return;
        };
        match outcome {
            Ok(text) => {
                if text == input.draft.text() {
                    self.notice = Some(String::from("the editor left the draft as it was"));
                    return;
                }
                let words = text.chars().count();
                input.draft.begin_group();
                input.draft.set_caret(0);
                let end = input.draft.len_chars();
                input.draft.cut(0, end);
                input.draft.insert(&text);
                input.draft.end_group();
                self.completion = None;
                self.notice = Some(format!(
                    "the draft is back from the editor ({words} character{})",
                    if words == 1 { "" } else { "s" }
                ));
            }
            Err(why) => self.notice = Some(why),
        }
    }

    /// Show where the knobs were kept, or why they were not.
    pub fn settle_save(&mut self, outcome: Result<String, String>) {
        self.save_requested = false;
        self.notice = Some(match outcome {
            Ok(path) => format!("saved defaults to {path}"),
            Err(why) => format!("save: {why}"),
        });
    }

    /// Show what the row under the cursor touched. One key opens the list and
    /// the same list closes it: nothing is copied out of the queue at open
    /// time, so a row still running keeps the list current.
    pub(crate) fn open_files(&mut self, id: NodeId) {
        self.files_open = Some(id);
        self.files_at = 0;
        self.files_total.set(0);
    }

    /// Put the file list away and forget how far it was scrolled.
    pub(crate) fn close_files(&mut self) {
        self.files_open = None;
        self.files_at = 0;
        self.files_total.set(0);
    }

    /// The list `y` copies off the file screen: the clean paths, one per line,
    /// so what lands in the clipboard can be pasted into a shell.
    pub(crate) fn files_copy_text(&self, id: NodeId) -> String {
        self.queue.with_task(id, |node| {
            node.map(|n| n.changed_paths.join("\n")).unwrap_or_default()
        })
    }

    /// The focused id, or a notice saying there is nothing to act on.
    fn target(&mut self, verb: &str) -> Option<NodeId> {
        match self.focused() {
            Some(id) => Some(id),
            None => {
                self.notice = Some(format!("{verb}: nothing is focused"));
                None
            }
        }
    }
    /// The line a landing leaves behind: where the row went, and the one key
    /// it is owed when it is stopped.
    fn landed(&self, said: &str, _level: Option<NodeId>, waits: bool) -> String {
        if waits {
            format!("{said}; ␠ runs it")
        } else {
            said.to_string()
        }
    }

    fn title_of(&self, id: NodeId) -> String {
        self.queue.with_task(id, |node| {
            node.map(|n| n.title.clone())
                .unwrap_or_else(|| String::from("that row"))
        })
    }

    /// The line the cursor is on: the line whose header holds the cursor, or
    /// the line of the focused row. Falls back to the default line when the
    /// queue has no cursor yet. The default is read without creating one, so
    /// drawing an empty queue cannot move its revision.
    pub fn display_line(&self) -> Option<pearl_core::Line> {
        self.cursor_line()
            .and_then(|id| self.queue.line(id))
            .or_else(|| {
                self.queue
                    .default_line_if_any()
                    .and_then(|id| self.queue.line(id))
            })
    }

    /// The line under the cursor, without falling back. The cursor is either
    /// on a line header or on a row, and either one names its line.
    pub(crate) fn cursor_line(&self) -> Option<NodeId> {
        if let Some(line) = self.queue.focus_line() {
            if self.queue.has_line(line) {
                return Some(line);
            }
        }
        self.focused().and_then(|id| self.queue.line_of(id))
    }

    /// The newly created line while its one-second flash is still alive.
    pub fn flashing_line(&self) -> Option<NodeId> {
        self.flash
            .active()
            .and_then(|key| key.strip_prefix("line:"))
            .and_then(|id| id.parse().ok())
    }

    /// The carrier row the `C` key just landed on, while its one-second
    /// flash is still alive. Its own key: a carrier is not a new line.
    pub fn flashing_carrier(&self) -> Option<NodeId> {
        self.flash
            .active()
            .and_then(|key| key.strip_prefix("carried:"))
            .and_then(|id| id.parse().ok())
    }

    /// A short line marker for the queue rule: the line under the cursor and
    /// how many lines the queue carries.
    pub fn line_banner(&self) -> Option<String> {
        let shown = self.display_line()?;
        let branch = if shown.branch.is_empty() {
            String::new()
        } else {
            format!(" · ⎇ {}", shown.branch)
        };
        let place = tail_fit(&line_place(&shown), 28);
        let total = self.queue.line_count();
        let more = if total > 1 {
            format!(" · {total} lines")
        } else {
            String::new()
        };
        Some(format!(
            "⑂ line:{}{} · ▣ {}{}",
            shown.name, branch, place, more
        ))
    }

    /// The line a new task joins: the line under the cursor, else the default
    /// line. The cursor names the target wherever it rests: on a line header it
    /// chooses that line, and on a row it chooses that row's line.
    fn target_line(&self) -> Option<NodeId> {
        self.target_line_if_any()
            .or_else(|| Some(self.queue.default_line()))
    }

    /// The same target as `target_line`, but never invents the default line.
    /// Reading or drawing the surface must not change the queue.
    pub(crate) fn target_line_if_any(&self) -> Option<NodeId> {
        self.cursor_line()
            .or_else(|| self.queue.default_line_if_any())
    }

    /// Which rows the queue currently shows. Filtered views keep the default
    /// line and the cursor's line pinned, so the scope always contains the
    /// focused row when one exists.
    pub(crate) fn focus_scope(&self) -> RowsShown {
        match self.line_view {
            LineView::All => RowsShown::All,
            LineView::NonEmpty => RowsShown::NonEmpty,
            LineView::Running => RowsShown::Running,
        }
    }

    /// Cycle the queue through its three views and announce the new one.
    pub(crate) fn cycle_line_view(&mut self) {
        self.line_view = self.line_view.next();
        self.notice = Some(format!("queue view: {}", self.line_view.as_str()));
    }

    /// The focused row when it is actually on screen. A row hidden by the
    /// line view is not a target: keys must not act on something the human
    /// cannot see.
    pub(crate) fn focused(&self) -> Option<NodeId> {
        self.queue.focus_in(self.focus_scope())
    }

    /// Move the cursor by `delta` among the displayed items (line headers and
    /// rows) under the current view, clamped to the ends.
    fn move_focus(&mut self, delta: isize) {
        self.queue.focus_step_in(self.focus_scope(), delta);
    }

    /// Move the cursor to the next or previous running row in the order the
    /// current queue view shows, crossing lines. It never wraps: a jump past
    /// the last running row says so instead of landing on the other end,
    /// which is what `Home`/`End` already do. The search is over the rows the
    /// view shows, so a hidden row is not a target -- keys do not act on
    /// something the human cannot see.
    pub(super) fn jump_running(&mut self, forward: bool) -> bool {
        enum Item {
            Line(NodeId),
            Row(NodeId),
        }
        let scope = self.focus_scope();
        let rows = self.queue.shown_ids(scope);
        let mut items: Vec<Item> = Vec::with_capacity(rows.len() + self.queue.lines().len());
        let mut rest = rows.into_iter().peekable();
        for line in self.queue.shown_lines(scope) {
            items.push(Item::Line(line));
            while rest
                .peek()
                .is_some_and(|id| self.queue.line_of(*id) == Some(line))
            {
                if let Some(id) = rest.next() {
                    items.push(Item::Row(id));
                }
            }
        }
        let current = match (self.queue.focus(), self.queue.focus_line()) {
            (Some(id), _) => items
                .iter()
                .position(|item| matches!(item, Item::Row(row) if *row == id)),
            (None, Some(line)) => items
                .iter()
                .position(|item| matches!(item, Item::Line(held) if *held == line)),
            _ => None,
        };
        let running = |id: NodeId| {
            self.queue.with_task(id, |node| {
                node.is_some_and(|node| node.state == NodeState::Running)
            })
        };
        let target = match (current, forward) {
            (Some(at), true) => items[at + 1..].iter().find_map(|item| match item {
                Item::Row(id) if running(*id) => Some(*id),
                _ => None,
            }),
            (Some(at), false) => items[..at].iter().rev().find_map(|item| match item {
                Item::Row(id) if running(*id) => Some(*id),
                _ => None,
            }),
            (None, true) => items.iter().find_map(|item| match item {
                Item::Row(id) if running(*id) => Some(*id),
                _ => None,
            }),
            (None, false) => items.iter().rev().find_map(|item| match item {
                Item::Row(id) if running(*id) => Some(*id),
                _ => None,
            }),
        };
        match target {
            Some(id) => {
                self.notice = None;
                let _ = self.queue.focus_on(id);
            }
            None => {
                self.notice = Some(String::from(if forward {
                    "run: no running row below"
                } else {
                    "run: no running row above"
                }));
            }
        }
        true
    }

    /// Where the attention goes when the task in front of you settles: away
    /// from a row that left nothing to read, and nowhere else.
    ///
    /// A row that wrote an answer keeps the cursor: the moment it lands is the
    /// moment the human reads it, and moving the cursor would take the report
    /// away from the one thing there is to look at. A cancelled or failed row
    /// keeps it too, so `R` retries the row under the cursor. Only a done row
    /// with no words of its own leaves an empty page and hands the cursor to
    /// the next row that still has work. Only a change under the cursor moves
    /// it: a human who walked back to a finished task asked for that task, and
    /// a walk is not a queue move.
    pub fn follow(&mut self) {
        let now = self.carry_cursor();
        self.settle_page_to(now);
    }

    /// Where the cursor goes when the task under it settles, and where it goes
    /// when it is standing on no row at all.
    ///
    /// Two jobs, because a cursor with no row under it is the same failure as
    /// a cursor left on a row that is over: every key that names a
    /// row answers "nothing is focused", and the screen has no lit line. Both
    /// are settled here, once a frame, so no path that moves the cursor has to
    /// remember to repair it.
    fn carry_cursor(&mut self) -> Option<NodeId> {
        let settled = |state: NodeState| {
            matches!(
                state,
                NodeState::Done | NodeState::Failed | NodeState::Cancelled
            )
        };
        fn first_below(queue: &Queue, id: NodeId, waited: bool) -> Option<NodeId> {
            queue.with_task(id, |node| {
                let node = node?;
                let over = matches!(
                    node.state,
                    NodeState::Done | NodeState::Failed | NodeState::Cancelled
                );
                if over || (node.held && !waited) {
                    return None;
                }
                Some(id)
            })
        }
        fn first_movable(queue: &Queue, id: NodeId) -> Option<NodeId> {
            first_below(queue, id, false).or_else(|| first_below(queue, id, true))
        }
        let scope = self.focus_scope();
        // One lock tells us the cursor, its state, whether the scope still
        // shows it, and the list revision. On a quiet frame that is all this
        // function needs to do.
        let reading = self.queue.focus_reading(scope);
        let focus = reading.focus;
        let current = reading.current;
        // A cursor resting on a line header is already where the human put it:
        // there is no row to settle or repair, and no report to clear. Every
        // shown line draws its header, including the default one.
        if reading.focus_line.is_some() && reading.shown {
            self.seen = None;
            self.cursor_epoch = None;
            return None;
        }
        if let Some((id, state)) = current
            && reading.shown
        {
            let changed = matches!(self.seen, Some((seen, was)) if seen == id && was != state);
            let wrote = changed
                && settled(state)
                && self
                    .queue
                    .with_task(id, |node| node.and_then(|n| n.result.as_ref()).is_some());
            // A cancelled or failed row keeps the cursor too: `R` retries it
            // from where it stands, and a cursor that ran on to the next row
            // made the retry land on someone else's work or be refused
            // outright -- a retry that fails again must stay on the row it
            // retried.
            let retryable = changed && matches!(state, NodeState::Cancelled | NodeState::Failed);
            if !changed || !settled(state) || wrote || retryable {
                let epoch = Some((reading.list_revision, scope));
                if self.cursor_epoch == epoch
                    && self.cursor_at.is_some_and(|(seen, _)| seen == id)
                    && self.seen == Some((id, state))
                {
                    return Some(id);
                }
                if let Some(at) = self.queue.position_in(scope, id) {
                    self.cursor_at = Some((id, at));
                }
                self.cursor_epoch = epoch;
                self.seen = Some((id, state));
                return Some(id);
            }
            // On screen, settled, and nothing to read: hand the cursor to the
            // next shown row that still has work.
            let ids = self.queue.shown_ids(scope);
            if let Some(at) = ids.iter().position(|row| *row == id) {
                let below = ids[at + 1..]
                    .iter()
                    .find_map(|row| first_movable(&self.queue, *row));
                let above = ids[..at]
                    .iter()
                    .rev()
                    .find_map(|row| first_movable(&self.queue, *row));
                if let Some(next) = below.or(above) {
                    let _ = self.queue.focus_on(next);
                }
            }
            self.seen = self
                .queue
                .focus()
                .and_then(|id| self.queue.with_task(id, |node| node.map(|n| (id, n.state))));
            self.cursor_epoch = None;
            return self.queue.focus_in(scope);
        }
        // No row under the cursor, or the line view hides the one that was.
        // A view with nothing on screen leaves the cursor nowhere rather than
        // paying for a list every frame to prove it.
        if self.queue.first_shown_in(scope).is_none() {
            self.seen = current;
            return None;
        }
        let ids = self.queue.shown_ids(scope);
        let anchor = focus.and_then(|id| {
            self.cursor_at
                .filter(|(seen, _)| *seen == id)
                .map(|(_, at)| at)
                .or_else(|| self.seen.and_then(|(seen, _)| (seen == id).then_some(0)))
        });
        let next = match anchor {
            Some(at) => {
                let at = at.min(ids.len().saturating_sub(1));
                (at..ids.len())
                    .find_map(|i| first_movable(&self.queue, ids[i]))
                    .or_else(|| {
                        (0..at)
                            .rev()
                            .find_map(|i| first_movable(&self.queue, ids[i]))
                    })
                    .or_else(|| ids.get(at).copied())
            }
            None => ids
                .iter()
                .find_map(|row| first_movable(&self.queue, *row))
                .or_else(|| ids.first().copied()),
        };
        if let Some(next) = next {
            let _ = self.queue.focus_on(next);
        }
        self.seen = self
            .queue
            .focus()
            .and_then(|id| self.queue.with_task(id, |node| node.map(|n| (id, n.state))));
        self.queue.focus_in(scope)
    }

    /// Close what is open, or leave when nothing is. The order is the order a
    /// human would undo things in: the line being typed, the list over it, the
    /// screen over that, and only then the program.
    fn back_out(&mut self) {
        if self.picker.is_some() {
            self.oneshot_edit = None;
            // A split card is the draft's answer, not a page over it: backing
            // out says no and keeps the words as one row rather than dropping
            // what the human typed.
            if self.pending_split.is_some() {
                self.decline_split();
                return;
            }
            self.picker = None;
            return;
        }
        if matches!(&self.mode, Mode::Input(input) if input.focused) {
            self.put_down();
            return;
        }
        if self.help {
            self.help = false;
            self.help_at = 0;
            self.help_total.set(0);
            return;
        }
        if self.read {
            self.read = false;
            self.read_at = 0;
            self.read_total.set(0);
            self.read_text = None;
            self.read_title = None;
            return;
        }
        if self.files_open.is_some() {
            self.close_files();
            return;
        }
        if self.telemetry {
            self.telemetry = false;
            self.telemetry_at = 0;
            return;
        }
        self.request_quit();
    }
}

mod keys;
mod picker;
mod status;
pub(crate) mod telemetry;
/// Meta is a modifier, not a key. A terminal that speaks the enhanced
/// encoding sends Command as `SUPER` and Option as `ALT`, and the row calls
/// both of them Meta: `M-` is the name, and either key answers it. A terminal
/// that does not speak the encoding sends only Option, which is the same
/// modifier under the only name it has -- so nothing here has to know which
/// terminal it is running in.
/// The key as the legacy encoding would have sent it.
///
/// A terminal may spell a shifted key two ways. The legacy encoding puts the
/// capital or the symbol on the wire and leaves Shift out; the kitty one names
/// the key itself and sets SHIFT instead. Every arm in this file spells the
/// first way, because that is what the help offers and what a terminal without
/// the encoding sends, so the second is read as the first before an arm can
/// look at it. Without this, a shifted key went to the wrong arm and
/// `Shift+G` started a `g` that was waiting for its second letter.
/// Spell a letter the way a Chinese or Japanese input method hands it over in
/// command mode: full-width punctuation and the ideographic space arrive as
/// themselves, and a key that only knew the ASCII form did nothing. A focused
/// draft is never passed through here, so text typed in a sentence keeps the
/// punctuation the human chose.
fn ime(key: KeyEvent) -> KeyEvent {
    let KeyCode::Char(c) = key.code else {
        return key;
    };
    let ascii = match c {
        '\u{3000}' => Some(' '),
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0),
        _ => None,
    };
    match ascii {
        Some(ascii) => KeyEvent {
            code: KeyCode::Char(ascii),
            modifiers: key.modifiers - KeyModifiers::SHIFT,
            ..key
        },
        None => key,
    }
}

fn spelled(key: KeyEvent) -> KeyEvent {
    if !key.modifiers.contains(KeyModifiers::SHIFT) {
        return key;
    }
    let KeyCode::Char(c) = key.code else {
        return key;
    };
    let Some(symbol) = shifted(c) else {
        return key;
    };
    KeyEvent {
        code: KeyCode::Char(symbol),
        modifiers: key.modifiers - KeyModifiers::SHIFT,
        ..key
    }
}

/// What Shift makes of a key. Not every keyboard puts these where this table
/// does -- a layout that reaches `{` by another key sends the symbol itself and
/// never asks -- so a key the table does not know is left as the terminal
/// spelled it rather than guessed at.
fn shifted(c: char) -> Option<char> {
    if c.is_ascii_lowercase() {
        return Some(c.to_ascii_uppercase());
    }
    Some(match c {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        _ => return None,
    })
}

fn meta(modifiers: KeyModifiers) -> bool {
    modifiers.contains(KeyModifiers::ALT) || modifiers.contains(KeyModifiers::SUPER)
}

/// How the grammar spells "the address the process launched against".
fn dash(endpoint: &str) -> &str {
    if endpoint.is_empty() { "-" } else { endpoint }
}

/// A convenience for building a key event in stories and the event loop.
pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// The form a steering request takes (re-exported for the surface's callers).
pub fn steering(title: impl Into<String>, target: NodeId) -> Request {
    Request::steering(title, target)
}

/// The refusal in the words the human uses. An id is a handle for the program;
/// what the person needs is the state the task is in and the state the move
/// wanted, both as words they can match against the badge on the screen.
impl App {
    /// The words for a refusal, which sometimes depend on the row the human
    /// is standing on: work in flight is refused at the row itself or at the
    /// place that holds it, and one sentence cannot say both.
    fn reason(&self, why: &QueueError) -> String {
        match why {
            QueueError::WrongState {
                found, expected, ..
            } => {
                format!("this task is {}, needs {expected}", state_word(*found))
            }
            QueueError::Terminal(_) => String::from("this task already settled; it cannot change"),
            QueueError::Unknown(_) => String::from("no such task"),
            QueueError::SteeringNeedsTarget => String::from("steering needs a task to aim at"),
            QueueError::Empty => String::from("a task needs a word"),
            QueueError::TooManyImages => String::from("a row carries at most four pictures"),
            QueueError::ImageBytes => {
                String::from("a row carries at most ten megabytes of pictures")
            }
            QueueError::SameLine(_) => String::from("that row is already on this line"),
            QueueError::Oneshot(_) => {
                String::from("a oneshot row settles inside its own row and dispatches nothing")
            }
            QueueError::CommitRow(_) => {
                String::from("a commit row runs a short hand-off and opens no row after it")
            }
            QueueError::WorklineTarget(_) => String::from("a dispatch never lands on a workline"),
        }
    }
}

fn state_word(state: pearl_core::NodeState) -> &'static str {
    use pearl_core::NodeState::*;
    match state {
        Queued => "queued",
        Running => "running",
        AwaitingInput => "waiting for an answer",
        Paused => "paused",
        Done => "done",
        Failed => "failed",
        Cancelled => "cancelled",
    }
}

/// The terminal's key, as an editor reads it. One `From`-shaped function is
/// the whole of the dependency between the surface's terminal library and the
/// editors, which is why the editors do not depend on one.
/// A key as the help screen writes it: `C-j`, `M-⏎`, `S-⏎`, `⏎`.
pub(crate) fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn as_key(key: KeyEvent, ctrl: bool, alt: bool) -> Key {
    let code = match key.code {
        KeyCode::Char(c) => Code::Char(c),
        KeyCode::Backspace => Code::Backspace,
        KeyCode::Delete => Code::Delete,
        KeyCode::Left => Code::Left,
        KeyCode::Right => Code::Right,
        KeyCode::Up => Code::Up,
        KeyCode::Down => Code::Down,
        KeyCode::Home => Code::Home,
        KeyCode::End => Code::End,
        KeyCode::Enter => Code::Enter,
        KeyCode::Tab => Code::Tab,
        KeyCode::Esc => Code::Escape,
        _ => Code::Other,
    };
    let shift =
        !matches!(key.code, KeyCode::Char(_)) && key.modifiers.contains(KeyModifiers::SHIFT);
    let mut key = Key::new(code);
    if shift {
        key = key.shift();
    }
    if ctrl {
        key = key.ctrl();
    }
    if alt {
        key = key.alt();
    }
    key
}
