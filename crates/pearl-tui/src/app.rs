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

use crate::aside::Aside;
use crate::draft;
use pearl_core::{
    Effort, Form, Gauge, Keys, NodeId, NodeState, Position, Queue, QueueError, Request, Settings,
};
use pearl_price::Card;
use pearl_text::{Buffer, Code, Command, Encoding, Key, KeyMap, Outcome, Plain};
use pearl_tools::{Scope, worktree};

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
        "work" => ("work", "干活"),
        "record" => ("record", "记录"),
        "ask" => ("ask", "提问"),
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

/// The three windows' rules in the style the human chose, in the order a hand
/// uses them: a line, a page, the ends, the level. `capable` is the terminal's
/// own answer -- a legacy terminal cannot send `Ctrl+Shift+v`, so the emacs
/// report names the key it can send instead.
fn motions(style: Keys, capable: bool) -> Vec<Motion> {
    let (page_down, page_up) = emacs_page(capable);
    let (oldest, newest) = emacs_ends(capable);
    match style {
        Keys::Plain => vec![
            motion("queue", "⇧⇩", "one task", "上下一个任务"),
            motion("queue", "PgUp|PgDn", "one screen of them", "翻一屏"),
            motion(
                "queue",
                "Home|End",
                "the first task and the last",
                "第一个任务和最后一个",
            ),
            motion("report", "Alt+⇧⇩", "one line", "上下滚动一行"),
            motion("report", "Alt+PgUp|PgDn", "one screen", "翻一屏"),
            motion(
                "report",
                "Alt+Home|End",
                "the oldest line and back to the newest",
                "最旧的一行和回到最新",
            ),
            motion(
                "level",
                "⇦|u|⌫",
                "out a level: the words go beside the row",
                "退出一层：内容写在它旁边",
            ),
            motion(
                "level",
                "⇨|⏎",
                "in a level: the words go inside the row",
                "进到里面：内容写进这一行",
            ),
        ],
        Keys::Vim => vec![
            motion("queue", "j|k", "one task", "上下一个任务"),
            motion("queue", "f|b", "one screen of them", "翻一屏"),
            motion("queue", "C-d|C-u", "half a screen", "翻半屏"),
            motion(
                "queue",
                "gg|G",
                "the first task and the last",
                "第一个任务和最后一个",
            ),
            motion("report", "M-j|M-k", "one line", "上下滚动一行"),
            motion("report", "M-f|M-b", "one screen", "翻一屏"),
            motion("report", "M-C-d|M-C-u", "half a screen", "翻半屏"),
            motion(
                "report",
                "M-gg|M-G",
                "the oldest line and back to the newest",
                "最旧的一行和回到最新",
            ),
            motion(
                "level",
                "h|u|⌫",
                "out a level: the words go beside the row",
                "退出一层：内容写在它旁边",
            ),
            motion(
                "level",
                "l|⏎",
                "in a level: the words go inside the row",
                "进到里面：内容写进这一行",
            ),
        ],
        Keys::Emacs => vec![
            motion("queue", "C-n|C-p", "one task", "上下一个任务"),
            motion("queue", "C-v|M-v", "one screen of them", "翻一屏"),
            motion(
                "queue",
                "M-/|M-\\",
                "the first task and the last",
                "第一个任务和最后一个",
            ),
            motion("report", "M-n|M-p", "one line", "上下滚动一行"),
            motion(
                "report",
                format!("{page_down}|{page_up}"),
                "one screen",
                "翻一屏",
            ),
            motion(
                "report",
                format!("{oldest}|{newest}"),
                "the oldest line and back to the newest",
                "最旧的一行和回到最新",
            ),
            motion(
                "report",
                "C-l",
                "in a report, jump back to the newest",
                "报告里直接回到最新",
            ),
            motion(
                "look",
                "C-l",
                "in a draft, the caret's row mid, top and bottom",
                "草稿里光标行居中、顶、底",
            ),
            motion(
                "level",
                "^|u|⌫",
                "out a level: the words go beside the row",
                "退出一层：内容写在它旁边",
            ),
            motion(
                "level",
                "⏎",
                "in a level: the words go inside the row",
                "进到里面：内容写进这一行",
            ),
        ],
    }
}

/// The Chinese name a window's rule carries on the screen.
fn window_names(window: &str) -> &'static str {
    match window {
        "queue" => "队列",
        "report" => "报告",
        _ => "层级",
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
        // Through `counted`, because a verb's row is written for a hand too:
        // `Alt+1|2|3` is the screen's way of saying the three keys the log
        // counts as `M-1`, `M-2`, `M-3`, and `--usage` reads the log.
        for name in counted(styled_key(verb, style)) {
            offered.push((group, name));
        }
    }
    // `?` is the row's too, though the table does not carry it: `tail_items`
    // adds it by hand. It rides with the tail's `q`, so a press of it is never
    // called a key the row lacks.
    if let Some(tail) = VERBS.iter().find(|verb| verb.tail) {
        offered.push((group_names(tail.group).0, String::from("?")));
    }
    for rule in motions(style, capable) {
        for name in counted(&rule.keys) {
            offered.push(("look", name));
        }
    }
    // The arrows move every window in every style; a rule names its own keys
    // and leaves these to the hand that already knows them, so they are
    // offered once here rather than three times in rules that do not say so.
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
    // One `Alt+` at the head of a rule covers both halves: the screen writes
    // `Alt+PgUp|PgDn` for two keys that both want Alt.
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
            // The screen writes Alt-Ctrl the way vim does; the counter writes
            // the modifiers in the order it tests them.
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
        en: "add a task at the cursor's row: on a topic it goes inside at the end, on a task it goes right after it, on the level itself at the end; the row waits wherever it lands, and ␠ starts it",
        zh: "在光标所在行加一个任务：光标在话题上就进话题末尾，在任务上就紧跟在它后面，在层级本身上就加在末尾；新行落在哪里都等着，按 ␠ 才开始",
    },
    Verb {
        group: "start",
        keys: "A",
        row: Some("A topic"),
        tail: false,
        en: "start a line of work: name a new topic, or make the row in your hand a topic",
        zh: "开一条线：给新标题起名，或把手里的那一行变成话题",
    },
    // The way out of a move is the way back to where it started, so it sits
    // with the keys that make a move and not with the settings: the row after
    // a lift reads in the order a hand reaches for it.
    Verb {
        group: "start",
        keys: "␛",
        row: Some("␛ put back"),
        tail: false,
        en: "close whatever is open -- a prompt, a list, a screen, or the answer beside the work; with a row in your hand, it puts it back",
        zh: "关掉当前打开的东西：输入行、清单、整屏，或者旁边那个回答；手上有任务时，它把任务丢掉",
    },
    Verb {
        group: "look",
        keys: "1|2|3",
        row: Some("1|2|3 panes"),
        tail: false,
        en: "show the queue, the report, or both on the screen",
        zh: "只看队列 / 只看报告 / 都看",
    },
    Verb {
        group: "look",
        keys: "v",
        row: None,
        tail: false,
        en: "read the focused task's request in full: a queue row shortens a long title where the screen ends",
        zh: "看当前任务的完整原始输入：队列里的标题放不下时会截断，这里能看到全文",
    },
    Verb {
        group: "record",
        keys: "f",
        row: Some("f files"),
        tail: false,
        en: "read what the focused task touched: the writes it is on the hook for, oldest first, and the commands it ran",
        zh: "看这条任务碰过什么：它写过的文件和跑过的命令，从旧到新",
    },
    Verb {
        group: "look",
        keys: "X",
        row: None,
        tail: false,
        en: "put a git-ignored path into discovery: name the path and press Enter; the header keeps the exceptions in sight",
        zh: "把一个被 git 忽略的路径纳入可搜索范围：输入路径回车，顶栏会一直显示这些例外",
    },
    Verb {
        group: "work",
        keys: "Tab",
        row: None,
        tail: false,
        en: "take the keys to the queue while the draft waits, and bring them back to the words with one more Tab; Esc puts a draft down and a second Esc drops it",
        zh: "把按键交给队列，草稿原样等着，再按一次 Tab 回到草稿；Esc 放下草稿，再按一次丢弃",
    },
    Verb {
        group: "work",
        keys: "⏎|u",
        row: Some("⏎ in⋮ u out"),
        tail: false,
        en: "the level: ⏎ puts the words inside the row you are on, u puts them back beside it; the rule over the list names the level in force, so a step out is visible",
        zh: "层级：⏎ 让内容进到光标这一行里面，u 退回到它旁边；列表上方的标题会写明内容落在哪一层，退出也看得见",
    },
    Verb {
        group: "work",
        keys: "i",
        row: Some("i first"),
        tail: false,
        en: "put a task at the front of the cursor's row: on a topic it goes first inside it, on a task it goes ahead of everything waiting on that level; the topic opens for it and the new row waits for ␠",
        zh: "把任务放到光标所在行的最前面：光标在话题上就进话题最前，在任务上就排在那层所有还在等的任务前面；话题会为它打开，新行等 ␠ 才跑",
    },
    Verb {
        group: "work",
        keys: "t",
        row: Some("t take"),
        tail: false,
        en: "pick a row up so you can put it back somewhere else: the row keeps whatever it is doing, so a move never starts or stops work; r retypes it in your hand while ␛ gives it back",
        zh: "把一行取到手上，好放回别的层级：取起时这一行和它里面的都停住，放下后仍然停着，按 ␠ 才重新开始；正在跑的行不允许取，拿在手上时按 r 改写它，按 ␛ 原样放回",
    },
    Verb {
        group: "work",
        keys: "r",
        row: Some("r rewrite"),
        tail: false,
        en: "rewrite a live task where it is: a waiting or stopped one gets new words, a running one is re-planned around them, and it keeps its place and the work already done",
        zh: "就地改写当前任务：还在等的换成新的说法，已经开跑的围绕新目标重新计划，位置和已经做完的部分都保留",
    },
    Verb {
        group: "work",
        keys: "s",
        row: Some("s steer"),
        tail: false,
        en: "say something to the focused task: a note while it runs, without stopping it, or the answer when it is waiting on you",
        zh: "给当前任务说一句：它在跑就补一句提示、不打断它，它等你答话时这就是回答",
    },
    Verb {
        group: "work",
        keys: "n",
        row: None,
        tail: false,
        en: "split the focused task: add a smaller task inside it, for work that has its own steps",
        zh: "拆分当前任务：在它里面加一个更小的任务，用来装可以单独做完的一步",
    },
    Verb {
        group: "work",
        keys: "o|O",
        row: Some("o|O worktree"),
        tail: false,
        en: "the topic's own tree: o moves it in, holding its parts where they are and letting them go on in the new tree (a second o does nothing); O queues one row that lands it, checking every path against the base before anything moves so the move is one undo",
        zh: "话题自己的树：o 把它移进去，里面的任务带着已有进度停下，再在新树里继续（再按一次 o 不会重开）；O 排一行把它落地，移动前每个路径都跟起点比对，整次移动只算一次撤销",
    },
    Verb {
        group: "work",
        keys: "␠",
        row: Some("␠ pause"),
        tail: false,
        en: "one key for both ways: the row says which one this task takes -- `␠ pause` stops it where it is, `␠ run` lets a stopped one go on or starts one just written; on a topic it says one word for all its parts, and a part in flight is stopped on the part itself",
        zh: "两个方向一个键，底行会按当前任务写明是哪个：`␠ pause` 就地停住，`␠ run` 让停下的接着跑，也让刚写好还没开始的那一行开始；在话题上它替里面所有任务说同一个词，正在跑的部件只能在它自身上停",
    },
    Verb {
        group: "work",
        keys: "R",
        row: Some("R retry"),
        tail: false,
        en: "run a finished task again from the start: one that failed, was cancelled, or already answered",
        zh: "把已经结束的任务从头再跑一遍：失败的、取消的、答完的都可以",
    },
    Verb {
        group: "work",
        keys: "!",
        row: Some("! start here"),
        tail: false,
        en: "start this row and the ones after it on the list: the way to pick up a resumed list where you left off, leaving earlier rows held, and the way a batch of rows you have just written is let go",
        zh: "从这一行开始往下跑：resume 回来后指定起点的键，前面的行仍然保持停住；刚写好的一批行也用它放行",
    },
    Verb {
        group: "work",
        keys: "c",
        row: Some("c cancel"),
        tail: false,
        en: "the row names it for the row at hand: `c cancel` stops a live task and everything inside it, `c dissolve` takes a topic apart while none of its parts has run, `c drop` takes a finished row off the list",
        zh: "底行按当前那一行换词：`c cancel` 停掉还在的任务（含子任务），`c dissolve` 把还没跑过任何一部分的话题拆开，`c drop` 把已结束的那一行从列表去掉",
    },
    // The moves are the answer's, not the row's: the report prints each one on
    // its key directly under the words it belongs to, so the tail does not
    // repeat them and a row with no answer yet offers nothing.
    Verb {
        group: "work",
        keys: "Alt+1|2|3",
        row: None,
        tail: false,
        en: "take a move the answer ended with: the sentence goes into the line you send from, where enter sends it, the editor's keys change it, and Esc drops it",
        zh: "取答案结尾给出的下一步动作：这句话进入待发送的行，按 ⏎ 直接发送，按键编辑，按 Esc 放弃",
    },
    Verb {
        group: "record",
        keys: "z",
        row: Some("z undo"),
        tail: false,
        en: "take this row's writes back, putting every file the row changed on disk back as it stood when the row began -- a row is one undo, because a command is not a thing anyone asked for",
        zh: "撤回这一行写下的所有改动，把行开始时磁盘上的样子放回去：撤销的单位是行，不是某一条命令",
    },
    Verb {
        group: "work",
        keys: "Z",
        row: Some("Z undo move"),
        tail: false,
        en: "put the row you just moved back where it came from: z takes back what a row wrote, Z takes back where a row went",
        zh: "把刚挪走的那一行放回原处：z 撤回一行写下的内容，Z 撤回一行挪去的位置",
    },
    Verb {
        group: "record",
        keys: "y",
        row: Some("y copy"),
        tail: false,
        en: "copy the focused task to the system clipboard: its words, what the environment noted about it, and the answer, without the bills the report adds or the block that offered the moves",
        zh: "把当前任务复制到系统剪贴板：任务内容、环境提示和答案，不含报告里那些计量，也不含给出下一步动作的那一块",
    },
    Verb {
        group: "ask",
        keys: "/",
        row: Some("/ btw"),
        tail: false,
        en: "ask a quick question beside the work: the answer is shown, never put in the queue, and ␛ clears it",
        zh: "顺手问一句，不占用队列：回答只看一眼，按 ␛ 收起来",
    },
    Verb {
        group: "ask",
        keys: "T",
        row: Some("T reason"),
        tail: false,
        en: "show or hide the model's reasoning under each answer",
        zh: "显示或隐藏模型在每个回答下面的思考过程",
    },
    // The header prints each knob beside its reading, and the row does not
    // repeat it: a key whose job is to change a number printed three columns
    // away is taught once, where the number sits. Help still names it, so the
    // screen that lists every key stays the one place that does.
    Verb {
        group: "set",
        keys: "m|M",
        row: None,
        tail: false,
        en: "walk the models this endpoint offered, or pick one from the list: the header prints the model beside this key",
        zh: "在这些模型之间走，或从清单里挑一个：表头就在这组键旁边显示当前模型",
    },
    Verb {
        group: "set",
        keys: "e|E",
        row: None,
        tail: false,
        en: "walk how hard the model thinks, or pick a level from the list; auto lets the task decide",
        zh: "在思考档位之间走，或从清单里挑一个；auto 表示由任务自己决定",
    },
    Verb {
        group: "set",
        keys: "w|W",
        row: None,
        tail: false,
        en: "walk the context window sizes, or pick one from the list; a smaller window folds its history sooner",
        zh: "在上下文窗口大小之间走，或从清单里挑一个；窗口越小，历史越早被压缩",
    },
    Verb {
        group: "set",
        keys: "\\",
        row: None,
        tail: false,
        en: "switch the keyboard between plain, vim and emacs: the header names the one in use",
        zh: "在 plain、vim、emacs 三种按键风格之间切换：表头显示当前用的是哪种",
    },
    Verb {
        group: "set",
        keys: "B",
        row: None,
        tail: false,
        en: "ask the selected row's house for its balance again, ignoring the refresh interval; a house with no balance endpoint stays silent",
        zh: "让当前行的供应商重新报一次余额，不受刷新间隔限制；不支持余额的供应商保持沉默",
    },
    Verb {
        group: "set",
        keys: "S",
        row: Some("S save"),
        tail: false,
        en: "save these settings to ~/.pearl/config, so the next run starts with them",
        zh: "把这些设置存进 ~/.pearl/config，下次启动直接沿用",
    },
    Verb {
        group: "set",
        keys: ":",
        row: Some(": set"),
        tail: false,
        en: "name a setting directly, for values the lists do not cover",
        zh: "直接敲一条设置，用来设定清单里没有的值",
    },
    Verb {
        group: "set",
        keys: "q|C-c",
        row: Some("q quit"),
        tail: true,
        en: "quit, leaving the queue as it is; it waits while a task is running -- cancel the rows first -- and C-c puts a draft down and closes a list before it quits; in a plain field C-c copies instead",
        zh: "退出，队列保持原样；还有任务在跑时不会退出，要先把那些行取消掉；C-c 会先放下草稿、关掉列表，再退出；plain 输入框里 C-c 是复制",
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
/// row that has just landed asks for, while `f files`, `z undo` and `y copy`
/// sat ahead of the keys that start and stop work.
///
/// Help keeps the table's own order, because there a group is a page: pages
/// are found by scrolling to them, and a reference read in the order it is
/// written is worth more than one read in the order a hand moves. The words
/// are the table's in both places, which is the part that has to agree.
const ROW_GROUPS: [&str; 6] = ["start", "work", "record", "ask", "set", "look"];

/// The setting a list is choosing. One rule for all three: lowercase steps,
/// uppercase chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Model,
    Effort,
    Window,
    /// The addresses a candidate row can point at, for the row at this index
    /// or for a new one. A candidate is two fields, and the address is picked
    /// from what is already in use before an id is typed against it -- an
    /// endpoint is the half a human reuses.
    Endpoint(Option<usize>),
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
            (Lang::En, Keys::Plain) => {
                "keys  (Tab Eng|中, ⇧⇩|PgUp|PgDn scroll, any other key closes)"
            }
            (Lang::En, Keys::Vim) => {
                "keys  (Tab Eng|中, j|k|PgUp|PgDn scroll, any other key closes)"
            }
            (Lang::En, Keys::Emacs) => {
                "keys  (Tab Eng|中, C-n|C-p|C-v|PgUp|PgDn scroll, any other key closes)"
            }
            (Lang::Zh, Keys::Plain) => "按键  (Tab Eng|中, ⇧⇩|PgUp|PgDn 滚动, 其它键关闭)",
            (Lang::Zh, Keys::Vim) => "按键  (Tab Eng|中, j|k|PgUp|PgDn 滚动, 其它键关闭)",
            (Lang::Zh, Keys::Emacs) => "按键  (Tab Eng|中, C-n|C-p|C-v|PgUp|PgDn 滚动, 其它键关闭)",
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
}

impl Input {
    pub fn new(kind: InputKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            draft: Buffer::new(text),
            pictures: Vec::new(),
            killed: String::new(),
            focused: true,
        }
    }
}

/// A picture waiting in the draft. The reference carries the label and the
/// size; the bytes are held here until `Enter` makes the picture a row fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedImage {
    pub reference: pearl_image::ImageRef,
    pub bytes: Vec<u8>,
}

/// What committing the prompt will do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    /// Place a new task after the focus.
    Append,
    /// Place a new task at the front.
    InsertNow,
    /// Start a topic at the end of the roots: a topic for a line of work.
    Topic,
    /// Annotate a task with steering.
    Steer(NodeId),
    /// Answer the question a task is waiting on.
    Answer(NodeId),
    /// Nest a part under a task: the parts run first, then the whole.
    Nest(NodeId),
    /// Replace a task's objective.
    Redirect(NodeId),
    /// Edit the title of the request in the hand.
    EditHand,
    /// Ask a side question that enters neither the queue nor the log.
    Aside,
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
}

impl InputKind {
    /// The row this draft aims at, when there is one. Pictures need a row:
    /// a new task does not exist until Enter places it, so a picture pasted
    /// into `a` would have nowhere to belong when the words landed.
    pub fn aim(&self) -> Option<NodeId> {
        match self {
            Self::Steer(id) | Self::Answer(id) | Self::Nest(id) | Self::Redirect(id) => Some(*id),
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
        // The row and the help write `PgUp` because that is the word on the
        // key; the counter writes the same word, so a report cannot call one
        // key two names.
        KeyCode::PageUp => name.push_str("PgUp"),
        KeyCode::PageDown => name.push_str("PgDn"),
        other => name.push_str(&format!("{other:?}")),
    }
    name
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
    /// A taken request awaiting placement -- the loose part, made visible.
    /// The lifted node: a task or a topic, kept whole. The hand is an id, not
    /// a request, because a topic taken off the list must keep its parts.
    pub hand: Option<NodeId>,
    /// The merge the last `a` proposed, and the two rows it would join. A
    /// merge takes a name off the list and there is no undo for a name, so the
    /// key that would do it says what it would do first, and the same key
    /// again does it. Any other key lets the question go.
    pub merge_asked: Option<(NodeId, NodeId)>,
    /// A side question held outside the queue, until dismissed.
    pub aside: Option<Aside>,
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
    /// Whether the launch root stands in a git repository, so the worktree
    /// keys belong on the row. Asked of git once and kept; moving the ground
    /// clears it. Without the cache a draw would fork git for every key.
    repo: std::cell::Cell<Option<bool>>,
    pub policy: pearl_tools::sandbox::Policy,
    /// Where this launch's shell may reach. Read when the ground is refreshed,
    /// so the header says what the human gave this launch.
    pub net: pearl_tools::sandbox::Network,
    /// The discovery rule shared with the runner. The key `X` adds a path the
    /// human wants found; the header says how many stand.
    pub scope: Scope,
    /// The human asked to take the last write back. The surface cannot restore
    /// files itself -- the runner owns the workspace -- so it asks, and the
    /// caller settles it through `settle_undo`.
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
    /// Questions the human has already put down. A task that asks again on the
    /// next frame would take the line back from someone who refused it once.
    declined: Vec<pearl_core::NodeId>,
    /// The whole legend on a screen of its own, for a window too narrow to
    /// carry it and for a human who wants to read it once.
    /// How many rows a page is in each window. A page is what the drawing
    /// measured, so these are cells: the panes take `&App` to draw and hand
    /// back the height they were given, which is the only figure that matches
    /// the rows on the screen.
    pub queue_page: std::cell::Cell<usize>,
    pub report_page: std::cell::Cell<usize>,
    pub help: bool,
    /// The row the model list is highlighting, when it is open. The rows
    /// themselves are read from the settings each time, so an edit made from
    /// the list is in the list without a second copy to keep in step.
    pub picker: Option<usize>,
    /// Which setting the open list is choosing. The rows, the legend and what
    /// Enter does all follow from it; the movement keys do not.
    pub pick_kind: Pick,
    /// How far the key screen is scrolled. It is taller than a terminal now
    /// that every key carries its sentence, so it scrolls like the rest.
    pub help_at: usize,
    /// The language the key screen is written in. A reading choice, not a
    /// keystroke: it survives scrolling and closes with the screen.
    pub help_lang: Lang,
    /// Whether the focused task's request is open on a screen of its own. A
    /// queue row cuts a long title where the glass ends, and the rest of the
    /// request has to be readable somewhere or it is lost.
    pub read: bool,
    /// How far the request screen is scrolled, in wrapped lines.
    pub read_at: usize,
    /// Words for the screen `read` shows instead of the focused request: what
    /// one task touched, asked for with `f` and built by the caller, who holds
    /// the ledger.
    pub read_text: Option<String>,
    /// The task whose file report was asked for, waiting on the caller.
    pub files_requested: Option<NodeId>,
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
    /// The row whose writes the human asked to take back. A row and not an
    /// op: one row's ops write over each other (ADR 66).
    pub undo_requested: Option<NodeId>,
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
    /// The task the page was chosen in. A page belongs to a task, not to the
    /// window: a distance carried across a change of task is a distance nobody
    /// asked for in the report that arrives.
    report_of: Option<NodeId>,
    /// Whether the model's thinking is unfolded in the report. Folded by
    /// default: the answer is what the human came for.
    pub show_thinking: bool,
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
    /// A rate card pinned by the caller, used as-is. A test pins one; the
    /// product does not -- it loads the whole snapshot with `with_cards` and
    /// lets the selected row pick the card at draw time.
    pub rate: Option<Card>,
    /// Every card in the price snapshot, each tagged with the house it
    /// prices. The selected row's house and model choose one at draw time, so
    /// pressing `m` cannot leave a price from the previous model on the line.
    pub cards: Vec<Card>,
    /// Whether this terminal speaks the enhanced keyboard encoding. Decided
    /// once, when the surface asks the terminal, and then read by the legend:
    /// a key the terminal cannot send is a key the legend must not name.
    /// The report the pane last laid out, and the readings it laid it out
    /// from. An idle screen is redrawn ten times a second, and laying a whole
    /// answer out again on each of those frames is a bill nobody asked for:
    /// ninety-odd rows of code become thousands of small allocations, most of
    /// them thrown away before the next frame.
    pub(crate) report: std::cell::RefCell<Option<crate::view::Laid>>,
    pub keys_capable: bool,
    /// The task the cursor was on, and the state it was in, as of the last
    /// frame. A task that settles has to be noticed once: noticed twice it
    /// would drag the cursor off the answer the human is reading.
    seen: Option<(NodeId, pearl_core::NodeState)>,
    pub quit: bool,
}

/// The display name of the fetcher's state, re-exported so a story can say
/// what the surface shows without importing the adapter that fetched it.
pub use pearl_balance::{BalanceState, Slot as BalanceSlot};

/// The name, as a single line of Unicode art. Plain letters when the window is
/// too narrow to spend columns on a wordmark.
pub fn wordmark() -> &'static str {
    "\u{1d5e3}\u{1d5d8}\u{1d5d4}\u{1d5e5}\u{1d5df}"
}

fn price_usage(cost: &pearl_core::Cost) -> pearl_price::Usage {
    pearl_price::Usage {
        prompt_tokens: cost.up,
        completion_tokens: cost.down,
        cached_tokens: cost.cached,
        image_parts: cost.images,
        rounds: cost.rounds,
        actual_usd_nano: cost.actual_usd_nano,
    }
}

impl App {
    pub fn new(queue: Queue) -> Self {
        let report_of = queue.focus();
        Self {
            queue,
            usage: std::collections::BTreeMap::new(),
            mode: Mode::Normal,
            hand: None,
            merge_asked: None,
            aside: None,
            notice: None,
            completion: None,
            launch: String::new(),
            settings: Settings::new("deepseek-chat"),
            provider: None,
            picker: None,
            pick_kind: Pick::Model,
            help_at: 0,
            help_lang: Lang::En,
            key_probe: None,
            clipboard: None,
            last_mirrored_yank: None,
            picture_picker: false,
            suggested: Vec::new(),
            footprint: None,
            place: None,
            workspace: std::path::PathBuf::from("."),
            repo: std::cell::Cell::new(None),
            policy: pearl_tools::sandbox::Policy::ReadOnly,
            net: pearl_tools::sandbox::Network::Loopback,
            scope: Scope::default(),
            chord_x: false,
            pending_g: None,
            plain: Plain::new(),
            emacs: pearl_emacs::Emacs::new(),
            vim: pearl_vim::Vim::typing(),
            draft_width: std::cell::Cell::new(80),
            recenter: None,
            pending_copy: None,
            declined: Vec::new(),
            queue_page: std::cell::Cell::new(10),
            report_page: std::cell::Cell::new(10),
            help: false,
            read: false,
            read_at: 0,
            read_text: None,
            files_requested: None,
            undo_requested: None,
            save_requested: false,
            panes: Panes::Split,
            report_back: 0,
            report_moved: false,
            report_len: std::cell::Cell::new(0),
            queue_rect: std::cell::Cell::new(Rect::default()),
            report_rect: std::cell::Cell::new(Rect::default()),
            report_seen: std::cell::Cell::new(0),
            report_of,
            show_thinking: false,
            report: std::cell::RefCell::new(None),
            gauge: Gauge::new(),
            balance_slot: None,
            balance_signal: None,
            balance_house: None,
            balance: None,
            balance_at: None,
            rate: None,
            cards: Vec::new(),
            keys_capable: false,
            seen: None,
            quit: false,
        }
    }

    /// Share the runner's reading of the window.
    pub fn with_gauge(mut self, gauge: Gauge) -> Self {
        self.gauge = gauge;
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

    /// Pin one rate card, used as-is regardless of the selected row. The
    /// product loads the snapshot with `with_cards` instead; a pinned card is
    /// for a caller that already knows which card it wants.
    pub fn with_rate(mut self, card: Card) -> Self {
        self.rate = Some(card);
        self
    }

    /// Load a price snapshot. The card is chosen at draw time from the
    /// selected row's house and model, so switching rows cannot leave a price
    /// from another house or model on the status line.
    pub fn with_cards(mut self, cards: Vec<Card>) -> Self {
        self.cards = cards;
        self
    }

    /// The house the selected row bills. An empty-endpoint row speaks to the
    /// launch base, so the house comes from the effective address -- the same
    /// derivation the balance fetcher uses.
    fn house_for_selection(&self) -> String {
        let endpoint = self.settings.endpoint();
        let endpoint = if endpoint.trim().is_empty() {
            pearl_core::catalog::normalize_endpoint(&self.launch)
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
        self.cards.iter().find(|card| {
            card.house == house && (card.key == model || card.key.rsplit('/').next() == Some(model))
        })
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
    pub fn spend_items_at(&self, now: i64) -> Vec<String> {
        let house = self.house_for_selection();
        let current_model = self.settings.chosen().model;
        let names = ["5m", "1h", "1d"];
        // Price each bill at the hour it landed, the house that billed it and
        // the model it asked for, then add the amounts inside a window. The
        // card is chosen per bill: switching model inside one house cannot
        // reprice work the earlier model already answered. A bill whose house
        // or model is unknown (a test charge, or an old log entry) falls back
        // to this row's values so it still prices; a bill from another house
        // is left for that row.
        let mut groups: Vec<(String, u64, bool, Option<String>)> = Vec::new();
        for (name, charges) in names.into_iter().zip(self.gauge.window_charges(now)) {
            let selected: Vec<_> = charges
                .iter()
                .filter(|c| c.house.as_deref().is_none_or(|h| h == house))
                .filter(|c| c.cost.rounds > 0)
                .collect();
            if selected.is_empty() {
                continue;
            }
            let mut nano = 0u64;
            let mut all_actual = true;
            let mut priced = true;
            let mut unit: Option<String> = None;
            for c in &selected {
                if let Some(actual) = c.cost.actual_usd_nano {
                    nano = nano.saturating_add(actual);
                    continue;
                }
                all_actual = false;
                let billed_house = c.house.as_deref().unwrap_or(&house);
                let asked_model = c.model.as_deref().unwrap_or(&current_model);
                match self.card_for(billed_house, asked_model) {
                    Some(card) => {
                        nano = nano.saturating_add(
                            pearl_price::estimate_nano(card, &price_usage(&c.cost), c.at)
                                .unwrap_or(0),
                        );
                        if unit.is_none() {
                            unit = Some(card.currency.clone());
                        }
                    }
                    None => priced = false,
                }
            }
            if !priced || nano == 0 {
                continue;
            }
            if let Some((label, _, _, _)) = groups
                .iter_mut()
                .find(|(_, held, actual, _)| *held == nano && *actual == all_actual)
            {
                label.push('/');
                label.push_str(name);
            } else {
                groups.push((name.to_string(), nano, all_actual, unit));
            }
        }
        groups
            .into_iter()
            .map(|(label, nano, all_actual, unit)| {
                let amount = format!("{}", nano as f64 / 1e9);
                let said = if all_actual {
                    pearl_price::money(&amount, "USD")
                } else {
                    let unit = unit.as_deref().unwrap_or("USD");
                    format!("≈{}", pearl_price::money(&amount, unit))
                };
                format!("{label}{said}")
            })
            .collect()
    }

    /// Say where the work lands and under which sandbox, so the surface can
    /// name the ground rather than leave the human to guess it.
    pub fn with_place(
        mut self,
        root: impl Into<std::path::PathBuf>,
        policy: pearl_tools::sandbox::Policy,
    ) -> Self {
        self.workspace = root.into();
        self.repo.set(None);
        self.policy = policy;
        self
    }

    /// Say where this launch's shell may reach, so the ground the header
    /// prints names the network the human gave it.
    pub fn with_net(mut self, net: pearl_tools::sandbox::Network) -> Self {
        self.net = net;
        self
    }

    /// Share the runner's discovery scope, so a key here reaches its search.
    pub fn with_scope(mut self, scope: Scope) -> Self {
        self.workspace = scope.root().to_path_buf();
        self.repo.set(None);
        self.scope = scope;
        self
    }

    /// Whether the launch root stands in a git repository. Asked of git once,
    /// then kept until the ground moves: the row asks on every draw, and
    /// forking git in a draw would cost more than the keys it decides.
    fn in_repo(&self) -> bool {
        if let Some(yes) = self.repo.get() {
            return yes;
        }
        let yes = worktree::repository(&self.workspace).is_some();
        self.repo.set(Some(yes));
        yes
    }

    /// Move the focused topic into a worktree of its own. Its running parts
    /// are held with the frame they already have, the binding is written on
    /// the topic, and the parts go back into line -- so the next round runs
    /// in the new tree instead of repeating the one in flight (ADR 95).
    fn enter_worktree(&mut self) {
        let Some(id) = self.target("worktree") else {
            return;
        };
        let Some(node) = self.queue.get(id) else {
            return;
        };
        if node.form != Form::Topic {
            self.notice = Some(String::from(
                "worktree: put the cursor on a topic; a task is not a work line",
            ));
            return;
        }
        if node.worktree.is_some() {
            self.notice = Some(String::from(
                "worktree: this topic is already in its own tree; O lands it",
            ));
            return;
        }
        let held: Vec<_> = node
            .children
            .iter()
            .filter_map(|part| self.queue.get(*part))
            .filter(|part| part.state == NodeState::Running)
            .map(|part| {
                (
                    part.id,
                    part.frame.clone().map(|f| f.progress).unwrap_or_default(),
                )
            })
            .collect();
        for (part, progress) in &held {
            let _ = self.queue.hold(*part, progress.clone());
        }
        match worktree::create(&self.workspace, &id.to_string()) {
            Ok(made) => {
                if let Err(why) =
                    self.queue
                        .bind_worktree(id, made.path.to_string_lossy(), made.repo.clone())
                {
                    self.notice = Some(format!("worktree: {why}"));
                    return;
                }
                for (part, _) in &held {
                    let _ = self.queue.run(*part);
                }
                self.notice = Some(format!(
                    "worktree: \"{}\" works in {}; O lands it",
                    node.title,
                    made.path.display()
                ));
            }
            Err(why) => {
                for (part, _) in &held {
                    let _ = self.queue.run(*part);
                }
                self.notice = Some(format!("worktree: {why}"));
            }
        }
    }

    /// Queue the row that lands the focused topic's worktree. The runner
    /// performs it as one machine-checked op; the key only puts the row where
    /// the human can read it.
    fn land_worktree(&mut self) {
        let Some(id) = self.target("land") else {
            return;
        };
        let Some(node) = self.queue.get(id) else {
            return;
        };
        if node.form != Form::Topic {
            self.notice = Some(String::from("land: put the cursor on a topic"));
            return;
        }
        if node.worktree.is_none() {
            self.notice = Some(String::from(
                "land: this topic has no worktree; o gives it one",
            ));
            return;
        }
        let title = format!("land worktree: {} {id}", node.title);
        match self.queue.continue_after(id, title) {
            Ok(_) => {
                self.notice = Some(format!(
                    "land: one row queued to bring \"{}\" home; press ␠ on it to run it now",
                    node.title
                ));
            }
            Err(why) => self.notice = Some(format!("land: {why}")),
        }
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
                // A verb that ends the row under the cursor -- `c cancel`, the
                // last part of a topic, an answer that closes the whole line of
                // work -- hands the cursor on in the same keystroke. The rule
                // is the frame loop's `follow`, not a second one: a settle the
                // human asked for is the same settle the runner makes, and
                // leaving it to the next frame meant the page under the cursor
                // described a task that had already been stopped.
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
            // Nothing has been drawn yet, so nothing knows how tall a page is
            // and there is no far end to clamp against.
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
        let now = self.queue.focus();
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
        // Whether the window was resting at the answer, which is a place the
        // held distance does not name: an empty `report_back` means either
        // "the newest line" or "the answer, halfway down a settled task", and
        // the two are a whole document apart. One step from the answer has to
        // start there, or the first press lands at the end of the text.
        let rested = !self.report_moved && self.report_back == 0;
        // The human has asked for a place, so the resting place is no longer
        // what they are looking at: the bottom stays reachable from here.
        self.report_moved = true;
        // A page moves from where the page actually is, not from where it was
        // when the human last pressed a key: the rounds that landed since are
        // exactly what the held distance already carries.
        self.report_back = if rested {
            self.report_rest()
        } else {
            self.report_held()
        };
        self.report_seen.set(self.report_len.get());
        if self.report_back == usize::MAX {
            // Standing at the far end, the distance back is whatever the last
            // drawing measured; a page forward from there is a real page.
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

    /// Open or fold the thinking of the focused task. A task that never
    /// thought says so, rather than leaving the key looking broken.
    pub fn toggle_thinking(&mut self) {
        let has = self
            .queue
            .focus()
            .and_then(|id| self.queue.get(id))
            .and_then(|n| n.reasoning)
            .is_some();
        if !has {
            self.notice = Some(String::from("no thinking recorded for this task"));
            return;
        }
        self.show_thinking = !self.show_thinking;
        self.report_back = 0;
    }

    /// Show where the knobs were kept, or why they were not.
    pub fn settle_save(&mut self, outcome: Result<String, String>) {
        self.save_requested = false;
        self.notice = Some(match outcome {
            Ok(path) => format!("saved defaults to {path}"),
            Err(why) => format!("save: {why}"),
        });
    }

    /// Show what the undo did, or why there was nothing to do.
    pub fn settle_undo(&mut self, outcome: Result<String, String>) {
        self.undo_requested = None;
        self.notice = Some(match outcome {
            Ok(said) if said.is_empty() => String::from("undo: nothing to take back"),
            Ok(said) => said,
            Err(why) => format!("undo: {why}"),
        });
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

    /// The level the human's words land on, in the words a line can carry:
    /// `at the root`, or the name of the row that holds them.
    ///
    /// Asked of the queue rather than kept here, because the queue is what
    /// `place` reads: a label written from a second copy of the answer is a
    /// label that can promise a level the row will not land on.
    fn level_said(&self) -> String {
        match self.queue.level().and_then(|id| self.queue.get(id)) {
            Some(node) => format!("in \"{}\"", node.title),
            None => String::from("at the root"),
        }
    }

    /// The line a landing leaves behind: where the row went, and the one key
    /// it is owed when it is stopped. A move starts and stops nothing, so the
    /// sentence never promises a run the human did not ask for.
    fn landed(&self, said: &str, level: Option<NodeId>, waits: bool) -> String {
        let mut line = format!(
            "{said} {}",
            match level {
                Some(id) => format!("in \"{}\"", self.title_of(id)),
                None => String::from("at the root"),
            }
        );
        if waits {
            line.push_str("; ␠ runs it");
        }
        line
    }

    fn title_of(&self, id: NodeId) -> String {
        self.queue
            .get(id)
            .map(|n| n.title.clone())
            .unwrap_or_else(|| String::from("that row"))
    }

    /// Step the words out of the row the cursor stands on, and say where they
    /// went: this is the one level the screen cannot show by itself.
    fn step_out(&mut self) {
        self.queue.step_out();
        self.notice = Some(format!("level: {}", self.level_said()));
    }

    /// The focused node's id and form, when the focus is on a node in view.
    fn focused_form(&self) -> Option<(NodeId, Form)> {
        let focus = self.queue.focus()?;
        self.queue
            .view()
            .iter()
            .find(|n| n.id == focus)
            .map(|n| (n.id, n.form))
    }

    /// The focused node's id, if the focus is on a node in the current view.
    fn focused(&self) -> Option<NodeId> {
        let focus = self.queue.focus()?;
        self.queue
            .view()
            .iter()
            .find(|n| n.id == focus)
            .map(|n| n.id)
    }

    /// Move the focus by `delta` within the flat view, clamped to the ends.
    fn move_focus(&mut self, delta: isize) {
        let ids: Vec<NodeId> = self.queue.view().iter().map(|n| n.id).collect();
        if ids.is_empty() {
            return;
        }
        let current = self
            .queue
            .focus()
            .and_then(|f| ids.iter().position(|i| *i == f))
            .unwrap_or(0);
        let next = (current as isize + delta).clamp(0, ids.len() as isize - 1) as usize;
        let _ = self.queue.focus_on(ids[next]);
    }

    /// Where the attention goes when the task in front of you settles: the next
    /// unsettled task below it, and no further. A run ends without a keystroke,
    /// so the cursor has to move with the queue or the report beside it goes on
    /// describing work that is over. Only a change under the cursor moves it:
    /// a human who walked back to a finished task asked for that task, and a
    /// walk is not a queue move. The last task keeps the cursor, because the
    /// answer it just wrote is what there is to read.
    pub fn follow(&mut self) {
        self.carry_cursor();
        self.settle_page();
    }

    /// Where the cursor goes when the task under it settles, and where it goes
    /// when it is standing on no row at all.
    ///
    /// Two jobs, because a cursor with no row of the level under it is the same
    /// failure as a cursor left on a row that is over: every key that names a
    /// row answers "nothing is focused", and the screen has no lit line. Both
    /// are settled here, once a frame, so no path that moves the cursor has to
    /// remember to repair it.
    fn carry_cursor(&mut self) {
        let view = self.queue.view();
        let settled = |state: NodeState| {
            matches!(
                state,
                NodeState::Done | NodeState::Failed | NodeState::Cancelled
            )
        };
        // The first row at or below `id` the cursor may stand on: work not
        // yet over, and work that can move on its own if there is any.
        //
        // Held comes second, not never. A held row the human stopped is not a
        // place to park -- the scheduler skips it, and the cursor wants the
        // work that continues -- but every row begins held now, so a list
        // where everything waits for the human still has a first row, and
        // that is where the cursor belongs.
        //
        // A topic is never a place to park: it names a line of work and runs
        // none of it, so standing on one reads an empty page, and it leaves
        // the cursor behind when a part settles -- a topic's own state turns
        // once, when its last part is done, so the parts finishing under a
        // parked cursor move nothing. What the cursor wants is the first row
        // inside it that does move. A held place hides everything inside it,
        // because the scheduler does not go in either.
        fn first_below(queue: &Queue, id: NodeId, waited: bool) -> Option<NodeId> {
            let node = queue.get(id)?;
            let over = matches!(
                node.state,
                NodeState::Done | NodeState::Failed | NodeState::Cancelled
            );
            if over || (node.held && !waited) {
                return None;
            }
            if node.form == Form::Topic {
                if node.held {
                    return None;
                }
                return node
                    .children
                    .iter()
                    .find_map(|c| first_below(queue, *c, waited));
            }
            Some(id)
        }
        fn first_movable(queue: &Queue, id: NodeId) -> Option<NodeId> {
            first_below(queue, id, false).or_else(|| first_below(queue, id, true))
        }
        let alive = |n: &pearl_core::Node| first_movable(&self.queue, n.id);
        match self
            .queue
            .focus()
            .and_then(|f| view.iter().position(|n| n.id == f))
        {
            Some(at) => {
                // Only a change under the cursor moves it: a human who walked
                // back to a finished task asked for that task, and a walk is
                // not a queue move.
                let changed = matches!(self.seen, Some((id, was)) if id == view[at].id && was != view[at].state);
                if changed && settled(view[at].state) {
                    // Down first, because work runs in the order the list
                    // shows it. Below the row that just went is the work that
                    // continues. Nothing below means either the answer that
                    // was just written -- which is what there is to read, so
                    // the cursor stays on it -- or a row that stopped without
                    // one, a cancel, which leaves nothing to read and work
                    // still waiting a screen up.
                    let below = view[at + 1..].iter().find_map(alive);
                    let above = || view[..at].iter().rev().find_map(alive);
                    let next = below.or_else(|| {
                        if view[at].state == NodeState::Done {
                            None
                        } else {
                            above()
                        }
                    });
                    if let Some(next) = next {
                        let _ = self.queue.focus_on(next);
                    }
                }
            }
            // The cursor is on no row of this level: it stepped out of a topic
            // and back onto a level that does not draw the row it stood on, or
            // a row was taken while the level changed under it. Nothing on the
            // screen can be acted on until it stands somewhere, so it takes
            // the nearest row that still has work, else the first row there
            // is. A level with no rows leaves it as it is: there is nothing to
            // stand on, and the next key that adds a row puts the cursor on it.
            None => {
                let first = view.first().map(|n| n.id);
                if let Some(next) = view.iter().find_map(alive).or(first) {
                    let _ = self.queue.focus_on(next);
                }
            }
        }
        self.seen = self
            .queue
            .focus()
            .and_then(|id| self.queue.get(id).map(|n| (id, n.state)));
    }

    /// Close what is open, or leave when nothing is. The order is the order a
    /// human would undo things in: the line being typed, the list over it, the
    /// screen over that, and only then the program.
    fn back_out(&mut self) {
        if self.picker.is_some() {
            self.picker = None;
            return;
        }
        if matches!(self.mode, Mode::Input(_)) {
            // A draft is put down, not thrown away: a paragraph is not
            // something a stray `C-c` gets to delete. The notice says how to
            // come back and how to drop it for good.
            self.put_down();
            return;
        }
        if self.help {
            self.help = false;
            self.help_at = 0;
            return;
        }
        if self.read {
            self.read = false;
            self.read_at = 0;
            self.read_text = None;
            return;
        }
        // Nothing is open, so the chord asked to leave -- and leaving takes
        // the runner with it, exactly as `q` does. The two doors are held by
        // one refusal, so a human who reaches for either is told the same
        // thing: the rows go first.
        if self.quit_refused() {
            return;
        }
        self.quit = true;
    }

    /// Handle one key. Pure: mutates state, returns nothing, needs no terminal.
    /// What this run pressed, as one line of JSON.
    pub fn usage_json(&self) -> String {
        // Serialised, not spelled: a key that contains a quote would otherwise
        // write a line no reader can parse, and a report that cannot parse a
        // line reports zero presses for that key without saying so.
        serde_json::to_string(&self.usage).unwrap_or_else(|_| String::from("{}"))
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        self.answer_key(key);
        self.settle_page();
    }

    /// The key itself. Every path out of it -- a motion, a level, a take, a
    /// quit -- ends at `handle_key`, which is where the page learns whether the
    /// task under it is still the same task.
    fn answer_key(&mut self, key: KeyEvent) {
        let key = spelled(key);
        // A key while the draft has the keyboard is a character in a sentence,
        // not a binding: `pearl-emacs` and `pearl-vim` are the ones reading it,
        // and counting `e` because a word contained one would make the report
        // a census of the alphabet.
        if !matches!(&self.mode, Mode::Input(input) if input.focused) {
            let counted = named(key);
            *self.usage.entry(counted).or_insert(0) += 1;
        }
        // The one chord the surface answers, and it answers it from every
        // screen. It backs out one step before it leaves: a shell kills the
        // line with C-c and so does an editor, and a human half-way through a
        // title did not ask to lose the log. Nothing open means nothing
        // to back out of, and then it quits. A focused plain field is the
        // exception: C-c is its copy, and Esc backs out of the draft instead.
        let plain_copy = matches!(&self.mode, Mode::Input(input) if input.focused)
            && self.settings.keys() == Keys::Plain;
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && !meta(key.modifiers)
            && key.code == KeyCode::Char('c')
            && !plain_copy
        {
            self.back_out();
            return;
        }
        if self.picker.is_some() && matches!(self.mode, Mode::Normal) {
            self.handle_picker_key(key);
            return;
        }
        if self.help {
            // The screen is taller than the terminal, so the moving keys move
            // through it; anything else is the human done reading.
            if !self.scroll_help(key) {
                self.help = false;
                self.help_at = 0;
            }
            return;
        }
        if self.read {
            if !self.scroll_read(key) {
                self.read = false;
                self.read_at = 0;
                self.read_text = None;
            }
            return;
        }
        if key.code == KeyCode::Char('?') && matches!(self.mode, Mode::Normal) {
            self.help = true;
            self.help_at = 0;
            return;
        }
        // `M-1`..`M-3`: the moves the answer offered, put in the line the human
        // sends from. Answered here rather than in `handle_normal_key` because
        // the offer is the surface's own, like `C-c` and `Tab`: it means the
        // same thing whether the human is reading the queue or half-way through
        // a sentence, and a key that only worked from one of those would be a
        // key nobody learns.
        if let Some(n) = move_key(key) {
            self.take_move(n);
            return;
        }
        // `C-M-i` reads a picture off the clipboard. It is the host's, not an
        // editor's: the clipboard belongs to the surface holding the human's
        // key. Answered here, before the mode split, so a key pressed with no
        // draft open says where to press instead of being swallowed by the
        // queue. Checked with the raw key so a differently-spelled chord still
        // reaches it.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.modifiers.contains(KeyModifiers::ALT)
            && key.code == KeyCode::Char('i')
        {
            self.paste_picture();
            return;
        }
        // A numbered removal is waiting for its label. The digit is not a
        // word: it answers the picture the human just asked to take back, and
        // consuming it here keeps it out of every editor's draft (ADR 113).
        if self.picture_picker {
            if key.code == KeyCode::Esc && key.modifiers.is_empty() {
                self.picture_picker = false;
                self.notice = Some(String::from("kept every picture on this draft"));
                return;
            }
            if let KeyCode::Char(digit) = key.code
                && key.modifiers.is_empty()
                && digit.is_ascii_digit()
            {
                self.take_numbered_picture(digit.to_digit(10).unwrap_or(0) as usize);
                return;
            }
            self.picture_picker = false;
        }
        // `C-M-k` is the undo of `C-M-i`: take the last picture back off the
        // draft. With three or more the last is not necessarily the wrong
        // one, so the key asks for a label first; with two or fewer the old
        // last-in-first-out undo is still the shortest answer (ADR 109, 113).
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.modifiers.contains(KeyModifiers::ALT)
            && key.code == KeyCode::Char('k')
        {
            let count = match &self.mode {
                Mode::Input(input) => input.pictures.len(),
                _ => 0,
            };
            if count > 2 && matches!(self.mode, Mode::Input(_)) {
                self.picture_picker = true;
                self.notice = Some(format!("which picture should go? choose 1..{count}"));
            } else {
                self.picture_picker = false;
                self.drop_picture();
            }
            return;
        }
        match &mut self.mode {
            Mode::Input(input) if input.focused => self.handle_input_key(key),
            _ => self.handle_normal_key(key),
        }
    }

    /// Motion, in the keyboard the human chose. Returns true when the key was
    /// a motion, so the product's own letters are only reached afterwards.
    fn handle_motion(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let style = self.settings.keys();
        // One rule across every style: the plain key acts on the queue and Alt
        // acts on the report. The region is an argument of the keypress, not a
        // mode the surface remembers. What is universal here is only what all
        // three editors really share -- arrows and page keys. Letters belong to
        // the style that owns them: j/k in a plain legend is a vim key wearing
        // the wrong clothes.
        let plain = matches!(style, Keys::Plain);
        let qpage = self.queue_page.get() as isize;
        let rpage = self.report_page.get() as isize;
        match key.code {
            // Plain, these are the three panes; under Alt they are the three
            // moves the answer ended with, which is a different question: the
            // layout is where you look, a move is what you say next.
            KeyCode::Char('1') if !alt => return self.take_layout(Panes::Queue),
            KeyCode::Char('2') if !alt => return self.take_layout(Panes::Report),
            KeyCode::Char('3') if !alt => return self.take_layout(Panes::Split),
            KeyCode::Down if !alt => return self.queue_line(1),
            KeyCode::Up if !alt => return self.queue_line(-1),
            KeyCode::Down if alt => return self.report_line(1),
            KeyCode::Up if alt => return self.report_line(-1),
            // The four keys that sit outside the letters belong to the plain
            // keyboard. Vim and emacs reach the same places from the home row
            // -- `gg`/`G`, `M-/`/`M-\` -- and a style that taught both would
            // be teaching a hand that never leaves the letters to leave them.
            KeyCode::PageDown if !alt && plain => return self.queue_line(qpage),
            KeyCode::PageUp if !alt && plain => return self.queue_line(-qpage),
            KeyCode::PageDown if alt && plain => return self.report_line(rpage),
            KeyCode::PageUp if alt && plain => return self.report_line(-rpage),
            KeyCode::End if alt && plain => {
                self.report_end();
                return true;
            }
            KeyCode::Home if alt && plain => {
                self.report_oldest();
                return true;
            }
            KeyCode::Home if plain => return self.queue_line(isize::MIN / 2),
            KeyCode::End if plain => return self.queue_line(isize::MAX / 2),
            _ => {}
        }
        match style {
            Keys::Plain => match key.code {
                KeyCode::Right => self.drill(),
                KeyCode::Left => self.step_out(),
                _ => return false,
            },
            Keys::Vim => match key.code {
                KeyCode::Char('j') if !alt => return self.queue_line(1),
                KeyCode::Char('k') if !alt => return self.queue_line(-1),
                KeyCode::Char('J') if !alt => return self.queue_line(qpage),
                KeyCode::Char('K') if !alt => return self.queue_line(-qpage),
                KeyCode::Char('j') if alt => return self.report_line(1),
                KeyCode::Char('k') if alt => return self.report_line(-1),
                KeyCode::Char('J') if alt => return self.report_line(rpage),
                KeyCode::Char('K') if alt => return self.report_line(-rpage),
                KeyCode::Char('G') if alt => {
                    self.report_end();
                    return true;
                }
                KeyCode::Char('h') => self.step_out(),
                KeyCode::Char('l') => self.drill(),
                // vim scrolls the window that holds the cursor, and the cursor
                // is carried with it -- which is what queue_line does.
                KeyCode::Char('d') if ctrl && !alt => return self.queue_line(qpage / 2),
                KeyCode::Char('u') if ctrl && !alt => return self.queue_line(-qpage / 2),
                // Bare, not under Ctrl: the row has to name the key a hand
                // presses, and C-f/C-b would have been a second name for the
                // same motion that the legend had no room for.
                KeyCode::Char('f') if !alt && !ctrl => return self.queue_line(qpage),
                KeyCode::Char('b') if !alt && !ctrl => return self.queue_line(-qpage),
                KeyCode::Char('d') if ctrl && alt => return self.report_line(rpage / 2),
                KeyCode::Char('u') if ctrl && alt => return self.report_line(-rpage / 2),
                KeyCode::Char('f') if alt => return self.report_line(rpage),
                KeyCode::Char('b') if alt => return self.report_line(-rpage),
                KeyCode::Char('G') => return self.queue_line(isize::MAX / 2),
                KeyCode::Char('g') => {
                    if self.pending_g == Some(alt) {
                        self.pending_g = None;
                        if alt {
                            self.report_oldest();
                            return true;
                        }
                        return self.queue_line(isize::MIN / 2);
                    }
                    self.pending_g = Some(alt);
                    return true;
                }
                _ => return false,
            },
            Keys::Emacs => match key.code {
                KeyCode::Char('n') if ctrl => return self.queue_line(1),
                KeyCode::Char('p') if ctrl => return self.queue_line(-1),
                KeyCode::Char('v') if ctrl && !alt => return self.queue_line(qpage),
                KeyCode::Char('v') if alt && !ctrl => return self.queue_line(-qpage),
                // scroll-other-window: emacs already has the report's page as
                // a command of its own rather than a focus to switch first.
                // Down is one control byte, so this chord arrives everywhere.
                KeyCode::Char('v') if ctrl && alt => return self.report_line(rpage),
                // Up needs Shift beside Ctrl, which a terminal without the
                // encoding drops. There the letter carries the shift instead,
                // the spelling vim's report page already uses.
                KeyCode::Char('V') if ctrl && alt => return self.report_line(-rpage),
                KeyCode::Char('P') if alt && !self.keys_capable => return self.report_line(-rpage),
                KeyCode::Char('n') if alt => return self.report_line(1),
                KeyCode::Char('p') if alt => return self.report_line(-1),
                // The queue's ends, the way nano spells them: two letters a
                // hand already rests on, one for each end. Home and End are
                // the plain keyboard's keys, and emacs reaches them here.
                KeyCode::Char('/') if alt => return self.queue_line(isize::MIN / 2),
                KeyCode::Char('\\') if alt => return self.queue_line(isize::MAX / 2),
                // The report's ends. `C-M-<` is one keystroke only where the
                // encoding says so; elsewhere Alt and the bracket is the same
                // motion.
                KeyCode::Char('<') if alt && ctrl => self.report_oldest(),
                KeyCode::Char('>') if alt && ctrl => self.report_end(),
                KeyCode::Char('<') if alt => self.report_oldest(),
                KeyCode::Char('>') if alt => self.report_end(),
                KeyCode::Char('l') if ctrl => {
                    self.report_end();
                }
                KeyCode::Char('g') if ctrl => {
                    self.aside = None;
                    self.notice = None;
                }
                KeyCode::Char('^') => self.step_out(),
                KeyCode::Char('x') if ctrl => {
                    self.chord_x = true;
                    return true;
                }
                KeyCode::Char('1') if self.chord_x => {
                    self.chord_x = false;
                    self.set_panes(Panes::Queue);
                }
                KeyCode::Char('2') if self.chord_x => {
                    self.chord_x = false;
                    self.set_panes(Panes::Report);
                }
                KeyCode::Char('3') if self.chord_x => {
                    self.chord_x = false;
                    self.set_panes(Panes::Split);
                }
                _ => return false,
            },
        }
        self.pending_g = None;
        self.chord_x = false;
        true
    }

    fn take_layout(&mut self, panes: Panes) -> bool {
        self.set_panes(panes);
        true
    }

    /// Move the queue's cursor. The window follows the cursor, so a page
    /// carries it along and it can never end up outside what is on screen.
    ///
    /// The report resumes following the newest line of whatever the cursor
    /// lands on (M23), and `settle_page` is what decides whether it landed
    /// anywhere: a key that had nowhere to go is not a request for another
    /// task's report.
    fn queue_line(&mut self, lines: isize) -> bool {
        self.move_focus(lines);
        true
    }

    /// Move the report. Negative goes back in history, positive comes forward
    /// toward the newest line; at the newest there is nothing further forward.
    fn report_line(&mut self, lines: isize) -> bool {
        self.scroll_report(lines);
        true
    }

    /// Route a wheel event to the window under the pointer.
    ///
    /// A cell means nothing without a layout to read it against: the view
    /// leaves both pane rectangles where it drew them, and a wheel is sent to
    /// the one holding the pointer. In a single-pane surface there is no
    /// choice to make -- the whole body is that pane, whatever row the pointer
    /// is on. Buttons other than the wheel are not actions on the surface: a
    /// click is never a stand-in for a key (there is no click-to-focus).
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> bool {
        let lines = match mouse.kind {
            MouseEventKind::ScrollDown => 1,
            MouseEventKind::ScrollUp => -1,
            _ => return false,
        };
        // A screen that replaced the panes owns the wheel. Routing by a rect
        // left behind by the last normal frame would scroll a window nobody
        // can see.
        if self.help || self.read || self.picker.is_some() {
            return false;
        }
        let contains = |rect: Rect| {
            mouse.column >= rect.x
                && mouse.column < rect.x.saturating_add(rect.width)
                && mouse.row >= rect.y
                && mouse.row < rect.y.saturating_add(rect.height)
        };
        match self.panes {
            Panes::Queue => self.queue_line(lines),
            Panes::Report => self.report_line(lines),
            Panes::Split => {
                if contains(self.queue_rect.get()) {
                    self.queue_line(lines)
                } else if contains(self.report_rect.get()) {
                    self.report_line(lines)
                } else {
                    false
                }
            }
        }
    }

    /// Enter the focused task's level, saying so when it has none.
    ///
    /// The view narrows to the row and the words follow it there: one key, one
    /// meaning, and the rule above the list repeats which level is in force.
    fn drill(&mut self) {
        if let Some(id) = self.target("drill in") {
            let outcome = self.queue.narrow(id);
            if self.did("drill in", outcome).is_some() {
                self.notice = Some(format!("level: {}", self.level_said()));
            }
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) {
        // A remark is the answer to the last act, so the next key ends it. A
        // line that waits for a particular key to clear it says the wrong
        // thing about everything that happened in between.
        // A task in the hand is a mode, but the cursor still moves: a place is
        // chosen on screen, so refusing motion would leave the task with
        // exactly one destination -- wherever it already stood. Motion answers
        // first; every other key is refused with the four roads that finish or
        // undo the move.
        // A merge is a question the last `a` asked, and any key that is not the
        // answer ends it -- in the hand as well as out of it, because the
        // question is drawn on the same line either way. A question whose words
        // have been wiped by another key but whose answer still counts is a
        // merge nobody confirmed.
        let answers_merge = match key.code {
            KeyCode::Char('a') => true,
            KeyCode::Char('i') => self.hand.is_some(),
            _ => false,
        };
        if !answers_merge {
            self.merge_asked = None;
        }
        let finishing = matches!(
            key.code,
            KeyCode::Char('a')
                | KeyCode::Char('i')
                | KeyCode::Char('r')
                | KeyCode::Char('A')
                | KeyCode::Esc
                | KeyCode::Char('?')
                | KeyCode::Char('q')
        );
        if self.hand.is_some() && !finishing {
            if self.handle_motion(key) {
                return;
            }
            // A lift is a move, and a move may have to go inside a topic
            // before it lands. `⏎` and the way out are the level keys, so they
            // keep the meaning they have everywhere else.
            match key.code {
                KeyCode::Enter => {
                    self.drill();
                    return;
                }
                KeyCode::Char('u') | KeyCode::Backspace => {
                    self.step_out();
                    return;
                }
                _ => {}
            }
            self.notice = Some(String::from(
                "in hand: ⏎ goes in, u comes out, a places it, i puts it first, A makes it a topic, ␛ puts it back",
            ));
            return;
        }
        self.notice = None;
        if self.handle_motion(key) {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        // Every arm below is a bare key. A chord that arrives wearing a letter
        // is not one: a terminal speaking the kitty encoding sends C-M-v as a
        // single `Char('v')`, and read as a letter it opened the request
        // screen; through `\\` it changed the keyboard itself, and every letter
        // after that was typed into a prompt nobody asked for. C-c is answered
        // before any mode is consulted, so it never reaches this point.
        if ctrl || alt {
            return;
        }
        match key.code {
            KeyCode::Char('q') => {
                if self.hand.is_some() {
                    self.notice = Some(String::from(
                        "quit: a row is in your hand; a places it, ␛ puts it back where it was",
                    ));
                    return;
                }
                if self.quit_refused() {
                    return;
                }
                self.quit = true;
            }
            KeyCode::Char('/') => self.prompt(InputKind::Aside),
            KeyCode::Char('X') => {
                self.notice = Some(String::from(
                    "scope: name a path to take back from git's ignore rules",
                ));
                self.prompt(InputKind::Scope);
            }
            KeyCode::Char('z') => self.undo_requested = self.focused(),
            // `z` takes back what a row wrote; `Z` takes back where a row went.
            // Two undoings, two keys, and the row says which is which.
            KeyCode::Char('Z') => {
                if self.hand.is_some() {
                    self.notice = Some(String::from(
                        "put back: a row is in your hand; ␛ gives it back where it was",
                    ));
                    return;
                }
                if self.did("put back", self.queue.undo_move()).is_some() {
                    self.notice = Some(String::from("the row is back where it was"));
                }
            }
            KeyCode::Char('S') => self.save_requested = true,
            // `B` asks the house of the selected row for its balance again,
            // ignoring the TTL. The fetcher hears it on its next tick; no key
            // is read or held on this side of the wire.
            KeyCode::Char('B') => {
                let house = self
                    .balance_house
                    .clone()
                    .unwrap_or_else(|| self.settings.endpoint());
                let house = pearl_core::catalog::house_of(&house).unwrap_or(house);
                if pearl_balance::supports(&house) {
                    if let Some(signal) = &self.balance_signal {
                        signal.request();
                        self.notice = Some(String::from("balance: asking again"));
                    }
                } else {
                    self.notice = Some(String::from("balance: this house publishes none"));
                }
            }
            KeyCode::Char('m') => self.settings.cycle_model(),
            KeyCode::Char('M') => self.open_picker(Pick::Model),
            KeyCode::Char('E') => self.open_picker(Pick::Effort),
            KeyCode::Char('w') => self.settings.cycle_window(),
            KeyCode::Char('W') => self.open_picker(Pick::Window),
            // A lowercase key moves a topic out into its own tree; the
            // uppercase one brings it home through one landing row.
            KeyCode::Char('o') => self.enter_worktree(),
            KeyCode::Char('O') => self.land_worktree(),
            KeyCode::Char('T') => self.toggle_thinking(),
            KeyCode::Char('\\') => self.settings.cycle_keys(),
            KeyCode::Char(':') => self.prompt(InputKind::Config),
            // A draft that has lost the caret is still there, and this is the
            // key that says so. With nothing written there is nothing to go
            // back to, and a key that pretends otherwise leaves the human
            // pressing it.
            KeyCode::Tab => {
                if matches!(self.mode, Mode::Input(_)) {
                    if let Mode::Input(input) = &mut self.mode {
                        input.focused = true;
                    }
                    self.notice = None;
                } else {
                    self.notice = Some(String::from("tab: nothing is being written"));
                }
            }
            KeyCode::Char('y') => self.yank_document("copy"),
            KeyCode::Esc => {
                // A question still out is a wait, and a wait is the one thing
                // here the human can end without losing anything: nothing was
                // queued, so nothing is thrown away. It comes before the
                // draft's meaning, but not while words are being typed, where
                // Escape is already the key that lets a sentence go.
                if matches!(self.mode, Mode::Normal)
                    && self.aside.as_ref().is_some_and(|a| a.is_asking())
                {
                    self.aside = None;
                    self.notice = Some(String::from("not waiting any more"));
                } else if matches!(self.mode, Mode::Input(_)) {
                    // A draft that lost the caret is still the human's words,
                    // so Escape is how they are let go; nothing else on the
                    // surface throws them away.
                    self.mode = Mode::Normal;
                    self.aside = None;
                    self.notice = Some(String::from("the draft was dropped"));
                } else if self.hand.is_some() {
                    // A lift is a move half made, and a mis-pressed `t` must
                    // not cost a row: Escape gives it back where it came from.
                    // Taking a row out of the list is `c` on it, once it is
                    // back -- one key for one act, and no key that costs work
                    // by being the neighbour of one that does not.
                    if let Some(id) = self.hand.take() {
                        let outcome = self.queue.put_back(id);
                        if self.did("put back", outcome).is_some() {
                            self.notice = Some(String::from("the row is back where it was"));
                        }
                    }
                    self.aside = None;
                } else {
                    self.aside = None;
                    self.notice = None;
                }
            }
            // One pair of keys for one act: putting words in a place. With a
            // task in the hand the words are the task; without one they are a
            // line typed now.
            KeyCode::Char('a') => match self.hand {
                Some(_) => self.place_hand(Position::After),
                None => self.prompt(InputKind::Append),
            },
            KeyCode::Char('A') => {
                // Two ways in, told apart by what is in the hand rather than by
                // what the cursor happens to be on: `A` alone names a new line
                // of work, and `t` then `A` makes a row into one. The second
                // step is deliberate, because a topic changes what the row
                // means, and the first step is the one every list has.
                match self.hand {
                    Some(id) => {
                        let title = self.hand_title().unwrap_or_default();
                        let outcome = self.queue.promote(id);
                        if self.did("topic", outcome).is_some() {
                            self.notice = Some(format!(
                                "topic: \"{title}\" is a topic now; a places it, i puts it first, ␛ puts it back where it was"
                            ));
                        }
                    }
                    None => {
                        // A topic is a root by nature: a topic inside a
                        // topic would make membership a tree of trees. The
                        // question is whether the rows on screen are roots --
                        // a cursor standing among a topic's parts, or a view
                        // narrowed into one, is not -- and the new topic lands
                        // at the end of the roots either way, because that is
                        // where a line of work starts.
                        // The refusal names the way out: a human who pressed
                        // `A` on a part meant "this row should be a topic of
                        // its own", and that is `t` then `A` -- the lift is
                        // what takes it out of the topic, and it is the same
                        // lift every other move uses. A sentence that only
                        // says the rule leaves them to guess the key.
                        if !self.can_make_topic() {
                            self.notice = Some(String::from(
                                "a topic is a root: t lifts this row out of the topic, then A makes it one",
                            ));
                            return;
                        }
                        self.prompt(InputKind::Topic);
                    }
                }
            }
            // With a task in the hand `i` puts it in front of the row under
            // the cursor -- the whole level, not inside a topic, because a
            // topic is a row the human is pointing at like any other.
            KeyCode::Char('i') => match self.hand {
                Some(_) => self.place_hand(Position::Now),
                None => self.prompt(InputKind::InsertNow),
            },
            KeyCode::Char('s') => {
                // A task waiting on a question gets an answer, not steering:
                // the same key, because the human's move is the same -- say
                // something to this row from the keyboard.
                if let Some(id) = self.target("steer") {
                    // The line opens only for a task that can take words: a
                    // line that accepted typing and refused it on Enter spent
                    // the human's sentence to learn what the key already knew.
                    if self.focused_form().map(|(_, form)| form) == Some(Form::Topic) {
                        self.notice = Some(String::from(
                            "nest: a topic does not run, so it cannot own a step; press a on it to add work",
                        ));
                    } else {
                        match self.queue.get(id).map(|n| n.state) {
                            Some(NodeState::AwaitingInput) => self.prompt(InputKind::Answer(id)),
                            Some(NodeState::Queued) | Some(NodeState::Running) => {
                                self.prompt(InputKind::Steer(id))
                            }
                            Some(found) => {
                                self.refused("steer", pearl_core::Verb::Steer, id, found)
                            }
                            None => {}
                        }
                    }
                }
            }
            KeyCode::Char('n') => {
                if let Some(id) = self.target("nest") {
                    // A topic does not run, so it has no step to own. Both
                    // ways of adding work open it -- `a` at the end, `i` at the
                    // front -- and `a` is named because appending is the one
                    // that leaves the topic's own order alone. Saying this at
                    // the key is cheaper than a line that refuses on Return.
                    if self.focused_form().map(|(_, form)| form) == Some(Form::Topic) {
                        self.notice = Some(String::from(
                            "nest: a topic does not run; press a on it to add work",
                        ));
                        return;
                    }
                    // A settled task cannot grow work, and the words would be
                    // typed for nothing: the refusal belongs at the key.
                    match self.queue.get(id).map(|n| n.state) {
                        Some(NodeState::Queued)
                        | Some(NodeState::Running)
                        | Some(NodeState::Paused) => self.prompt(InputKind::Nest(id)),
                        Some(found) => self.refused("nest", pearl_core::Verb::Nest, id, found),
                        None => {}
                    }
                }
            }
            // The row cuts a long request where the glass ends; the whole of
            // it is one key away rather than nowhere.
            // Vim's `f` pages the queue, so the same verb is also reachable
            // with `F` there. The help and the row name whichever key the
            // style can actually press.
            KeyCode::Char('f') | KeyCode::Char('F') => {
                if let Some(id) = self.target("files") {
                    self.files_requested = Some(id);
                }
            }
            KeyCode::Char('v') => {
                self.read = true;
                self.read_at = 0;
                self.read_text = None;
            }
            // Rewrite the focused task where it stands. Moving it through the
            // hand would lose the two things this keeps: its place on the list
            // and the work already done on it.
            // With a task in hand `r` renames it. The rename used to sit on
            // `⏎`, which the queue's own level group already means "go inside
            // this task" -- one key cannot be two promises.
            KeyCode::Char('r') if self.hand.is_some() => {
                if self.hand_renameable() {
                    self.prompt(InputKind::EditHand);
                } else {
                    self.notice = Some(String::from(
                        "rename: a task in flight keeps its words until it stops",
                    ));
                }
            }
            KeyCode::Char('r') => {
                if let Some(id) = self.target("rewrite") {
                    // A settled task has nothing to rewrite: the line would
                    // take words the queue then hands back.
                    match self.queue.get(id).map(|n| n.state) {
                        Some(NodeState::Queued)
                        | Some(NodeState::Running)
                        | Some(NodeState::Paused)
                        | Some(NodeState::AwaitingInput) => self.prompt(InputKind::Redirect(id)),
                        Some(found) => {
                            self.refused("rewrite", pearl_core::Verb::Rewrite, id, found)
                        }
                        None => {}
                    }
                }
            }
            KeyCode::Char('t') => {
                // A second take would overwrite the first, and the first has
                // already left the queue: the words would be gone from both.
                if self.hand.is_some() {
                    self.notice = Some(String::from(
                        "take: a row is already in your hand; a places it, ␛ puts it back",
                    ));
                    return;
                }
                if let Some(id) = self.target("take") {
                    // A lift changes where a row stands and nothing else: a
                    // row at work goes on working in the hand, and one that
                    // was stopped lands stopped. Both `␠` and the row's work
                    // are the same before and after the move.
                    let outcome = self.queue.take(id);
                    if let Some((lifted, _)) = self.did("take", outcome) {
                        self.hand = Some(lifted);
                    }
                }
            }
            // One job: the effort key steps the effort whether or not a task
            // is in the hand. Enter opens the hand, where the footer says so.
            KeyCode::Char('e') => self.settings.cycle_effort(),
            // One key for one state: a task that is running or waiting stops,
            // and a task that is stopped goes on. Two keys said the same thing
            // and made the human read the row to know which one applied.
            KeyCode::Char(' ') => {
                if let Some(id) = self.target("pause") {
                    // A place has no state of its own: the key asks the work
                    // inside it, and says one word for all of it. Work in
                    // flight is not in that word -- a running part is stopped
                    // on the part itself.
                    if self.queue.get(id).is_some_and(|n| n.form == Form::Topic) {
                        let run = self.queue.parts_can_run(id);
                        let pause = self.queue.parts_can_pause(id);
                        if !run && !pause {
                            self.notice = Some(format!(
                                "pause: nothing in \"{}\" is waiting for this key; ␠ on a running part stops it",
                                self.title_of(id)
                            ));
                        } else if self.did("pause", self.queue.toggle_parts(id)).is_some() {
                            self.notice = Some(if run {
                                format!("\"{}\" runs its parts", self.title_of(id))
                            } else {
                                format!("\"{}\" stops its parts where they are", self.title_of(id))
                            });
                        }
                        return;
                    }
                    let stopped = matches!(
                        self.queue.get(id).map(|n| (n.state, n.held)),
                        Some((NodeState::Paused, _)) | Some((NodeState::Queued, true))
                    );
                    let outcome = if stopped {
                        self.queue.run(id)
                    } else {
                        self.queue.hold(id, "")
                    };
                    self.did("pause", outcome);
                }
            }
            // One key for the row in front of the cursor, and the row says
            // which reading it is. A finished row is reading material, not
            // work: stopping it takes the row away instead of refusing, so the
            // list can be cleared without another key. The reading comes from
            // `c_verb`, the same question the row's own word is drawn from --
            // this key used to go by the form alone, so on a finished topic it
            // took the row apart while the row said `cancel`.
            KeyCode::Char('c') => {
                if let Some(id) = self.target("cancel") {
                    match self.c_verb(id) {
                        Some(pearl_core::Verb::Dissolve) => {
                            let outcome = self.queue.dissolve(id);
                            self.did("dissolve", outcome);
                        }
                        Some(pearl_core::Verb::Drop) => {
                            let outcome = self.queue.withdraw(id);
                            self.did("drop", outcome);
                        }
                        Some(_) => {
                            let outcome = self.queue.cancel(id);
                            self.did("cancel", outcome);
                        }
                        None => {}
                    }
                }
            }
            KeyCode::Char('R') => {
                if let Some(id) = self.target("retry") {
                    let outcome = self.queue.retry(id);
                    self.did("retry", outcome);
                }
            }
            KeyCode::Char('!') => {
                if let Some(id) = self.target("start here") {
                    let outcome = self.queue.start_from(id);
                    if let Some(events) = self.did("start here", outcome) {
                        let rows = events
                            .iter()
                            .filter(|e| matches!(e, pearl_core::Event::Resumed { .. }))
                            .count();
                        self.notice = Some(format!("start here: {rows} row(s) will run"));
                    }
                }
            }
            KeyCode::Enter => {
                // `⏎` belongs to the queue's level group -- "go inside this
                // task" -- and a lift does not borrow it: the hand renames
                // with `r` so that one key means one thing in both windows.
                if let Some(id) = self.target("drill in") {
                    let outcome = self.queue.narrow(id);
                    self.did("drill in", outcome);
                }
            }
            KeyCode::Char('u') | KeyCode::Backspace => self.step_out(),
            _ => {}
        }
    }

    /// The table the draft reads from: the style's own, with the two keys
    /// the surface insists on bound by the host and not by the editor. `⏎`
    /// hands the task in and `⇧⏎` breaks the line -- that rebinding is the
    /// whole reason the tables belong to the host. Vim's Normal mode gets no
    /// break: a newline is not something a mode that only moves can type.
    fn draft_map(&self) -> KeyMap {
        let style = self.settings.keys();
        let vim = self.vim.mode();
        let map = match style {
            Keys::Plain => pearl_text::plain(),
            Keys::Emacs => pearl_emacs::map(),
            Keys::Vim => match vim {
                pearl_vim::Mode::Insert => pearl_vim::insert(),
                _ => pearl_vim::normal(),
            },
        };
        let map = map.bind(Key::enter(), Command::Submit);
        if style == Keys::Vim && vim != pearl_vim::Mode::Insert {
            return map;
        }
        // `C-j` is a line feed on the wire; a terminal that cannot tell the
        // two apart sends it as `⏎` with Control, and one that can sends `j`.
        map.bind(Key::shift_enter(), Command::Break)
            .bind(Key::enter().ctrl(), Command::Break)
            .bind(Key::ch('j').ctrl(), Command::Break)
    }

    /// A key while the caret is in the draft. The style decides what the keys
    /// mean; the tables that answer that question live in `pearl-text`,
    /// `pearl-emacs` and `pearl-vim`, and this function is the host's half of
    /// the bargain: it hands the key over, and it does the two things an
    /// editor cannot do alone -- hand the form in, put it down when told.
    fn handle_input_key(&mut self, key: KeyEvent) {
        // A Command/Windows/Super chord belongs to the terminal or the window
        // manager: it is never text, and typing it would put a letter in the
        // draft that the human never saw themselves press.
        if key
            .modifiers
            .intersects(KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META)
        {
            return;
        }
        // The shared clipboard is asked before any editor: the style's native
        // paste key (vim's `p`/`P`, emacs's `C-y`) carries OS words or pixels
        // into the draft, and an editor that keeps its own register still owns
        // every other key (ADR 110).
        if self.try_clipboard_paste(key) {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let key = as_key(key, ctrl, alt);
        // `Tab` is the surface's own, and it answers before any editor. A word
        // that names paths is completed; a word that does not is the draft
        // saying nothing, and then `Tab` keeps its older meaning -- the keys go
        // to the work without touching the words.
        if key.code == Code::Tab {
            if !self.complete_path() {
                self.blur_draft();
            }
            return;
        }
        self.completion = None;
        // The pane was drawn before this key arrived, so its last width is the
        // glass the editors should reflow to.
        let width = self.draft_width.get();
        self.emacs.set_width(width);
        self.vim.set_width(width);
        let style = self.settings.keys();
        let map = self.draft_map();
        let Mode::Input(input) = &mut self.mode else {
            return;
        };
        let outcome = match style {
            Keys::Plain => self
                .plain
                .handle(key, &mut input.draft, &map, &mut input.killed),
            Keys::Emacs => self.emacs.handle(key, &mut input.draft, &map),
            Keys::Vim => self.vim.handle(key, &mut input.draft, &map),
        };
        match outcome {
            Outcome::Host(Command::Recenter) => {
                // One key cycles the same row through the three places emacs
                // names. Any other key starts over with the view following
                // the caret, which is how the draft behaved before C-l.
                self.recenter = Some(match self.recenter {
                    None | Some(draft::CaretPlacement::Follow | draft::CaretPlacement::Bottom) => {
                        draft::CaretPlacement::Middle
                    }
                    Some(draft::CaretPlacement::Middle) => draft::CaretPlacement::Top,
                    Some(draft::CaretPlacement::Top) => draft::CaretPlacement::Bottom,
                });
                self.notice = Some(String::from("caret row placed"));
            }
            Outcome::Host(Command::Submit) => self.commit_input(),
            Outcome::Host(Command::Cancel) => self.put_down(),
            Outcome::Host(Command::Leave) => self.blur_draft(),
            _ => self.recenter = None,
        }
        // A yank this key made becomes the shared clipboard's words, so the
        // next paste from any style -- or outside PEARL -- gets the same text.
        self.mirror_yank_to_clipboard(style);
    }

    /// `Tab`: the word under the caret, offered as the paths that start with
    /// it. Pressed again on the same word it walks the list; any other edit
    /// closes it, so a stale list cannot outlive the word it was read from.
    fn complete_path(&mut self) -> bool {
        let Mode::Input(input) = &mut self.mode else {
            return false;
        };
        let walking = self
            .completion
            .as_ref()
            .is_some_and(|open| open.fits(&input.draft));
        if walking {
            if let Some(open) = &mut self.completion {
                open.cycle(&mut input.draft);
                self.notice = Some(open.said());
            }
            return true;
        }
        let text = input.draft.text();
        let caret = input.draft.caret();
        let Some(mut open) = crate::completion::Completion::offer(text, caret, &self.workspace)
        else {
            return false;
        };
        open.cycle(&mut input.draft);
        self.notice = Some(open.said());
        self.completion = Some(open);
        true
    }

    /// Whether the draft is being written in vim's Normal mode.
    fn vim_normal(&self) -> bool {
        self.settings.keys() == Keys::Vim && self.vim.mode() == pearl_vim::Mode::Normal
    }

    /// Whether the line holds anything worth setting aside.
    ///
    /// A draft opened and left, or written and taken back out letter by
    /// letter, holds nothing at all: there is no paragraph to come back to,
    /// and promising `Tab` back to a blank row is a promise the surface
    /// cannot keep. Spaces are nothing as well, the same way the queue reads a
    /// title of spaces as no title. A question waiting for an answer is the
    /// exception -- the line is the whole of the question, so `Tab` back does
    /// find something there even before a word is typed. Nothing being written
    /// is not a draft either: the keys have nothing to set aside.
    fn draft_holds_something(&self) -> bool {
        match &self.mode {
            Mode::Input(input) => {
                !input.draft.text().trim().is_empty()
                    || !input.pictures.is_empty()
                    || matches!(input.kind, InputKind::Answer(_))
            }
            Mode::Normal => false,
        }
    }

    /// Close a line that holds nothing, and say nothing about it: no words
    /// were written, so none were lost and none were kept.
    fn close_blank_draft(&mut self) {
        if matches!(self.mode, Mode::Input(_)) {
            self.mode = Mode::Normal;
            self.notice = None;
        }
    }

    /// Put the draft down without losing it: the keys go back to the queue
    /// and `Tab` brings the caret back to the words. A line holding no words
    /// closes instead, because there is nothing to put down.
    fn put_down(&mut self) {
        if !self.draft_holds_something() {
            return self.close_blank_draft();
        }
        let words = match &self.mode {
            Mode::Input(input) => {
                !input.draft.text().trim().is_empty() || !input.pictures.is_empty()
            }
            Mode::Normal => false,
        };
        if let Mode::Input(input) = &mut self.mode {
            input.focused = false;
            // A question put down is a question the human chose to leave for
            // later: the next frame must not hand it back to them.
            if let InputKind::Answer(id) = input.kind {
                self.declined.push(id);
            }
        }
        // An answer line may hold the question and no words yet. Saying the
        // words were kept would be a sentence about something that is not
        // there; what is there is the question, and it waits.
        self.notice = Some(String::from(if words {
            "the draft is kept: Tab back to it, ␛ drops it"
        } else {
            "the question waits: Tab back to it, ␛ drops it"
        }));
    }

    /// Open the line for a task that stopped to ask, when nothing holds it.
    ///
    /// A run that stops and says nothing leaves a still screen and no idea
    /// that the answer is the human's to type. The row carries the question,
    /// but a row is read only after the eye goes looking; the line that takes
    /// typing is where the eye already is. A draft being typed, a request in
    /// hand, or a question already refused keeps the line where it is.
    pub fn offer_question(&mut self) {
        if !matches!(self.mode, Mode::Normal) {
            return;
        }
        // A request in hand is a move half made: the line that carries it is
        // the one the human is looking at, and taking it away would undo a
        // placement they were in the middle of.
        if self.hand.is_some() {
            return;
        }
        let waiting = self
            .queue
            .view()
            .iter()
            .find(|n| {
                n.state == pearl_core::NodeState::AwaitingInput && !self.declined.contains(&n.id)
            })
            .map(|n| (n.id, n.question.clone().unwrap_or_default()));
        let Some((id, question)) = waiting else {
            return;
        };
        let _ = self.queue.focus_on(id);
        self.mode = Mode::Input(Input::new(InputKind::Answer(id), String::new()));
        self.notice = Some(question);
    }

    /// Leaves the caret where it is and lets the work have the keys. The draft
    /// keeps its rows and its words; `Tab` brings the caret back. A line with
    /// nothing in it has nothing to wait behind the queue, so it closes.
    pub fn blur_draft(&mut self) {
        if !self.draft_holds_something() {
            return self.close_blank_draft();
        }
        if let Mode::Input(input) = &mut self.mode {
            input.focused = false;
            self.notice = None;
            self.completion = None;
        }
    }

    /// The moves the focused task's answer ends with, in the order it named
    /// them: what the report draws on `M-1`..`M-3`.
    ///
    /// Read from the answer each time rather than kept in a field beside it: a
    /// second copy of the same three sentences would go stale the moment the
    /// task it belongs to changed, and `pearl_core::next::split` is the one
    /// reading of the block, for the drawing and for the key.
    /// Whether the focused task has an answer of its own: what a move has to be
    /// taken from, and what a refusal is worth saying about.
    fn has_answer(&self) -> bool {
        match self.queue.focus() {
            Some(id) => self
                .queue
                .with_task(id, |node| node.and_then(|n| n.result.as_ref()).is_some()),
            None => false,
        }
    }

    pub fn next_moves(&self) -> Vec<String> {
        let answer = self.queue.focus().and_then(|id| {
            self.queue
                .with_task(id, |node| node.and_then(|n| n.result.clone()))
        });
        match answer {
            Some(answer) => pearl_core::next::split(&answer).1,
            None => Vec::new(),
        }
    }

    /// `M-<number>`: take the move the answer offered on that key into the line
    /// the human sends from.
    ///
    /// It is appended rather than sent, because the human decides what to do
    /// with it: `⏎` sends it as it stands, the keys of the editor edit it, and
    /// `␛` drops the whole line. Taking a move is the offer accepted, not the
    /// request made -- a key that sent would take the one decision the human
    /// asked to keep.
    fn take_move(&mut self, number: usize) {
        // Spelled the way the human's own keyboard spells it: `M-3` under an
        // editor, `Alt-3` on a plain keyboard, one key either way.
        let key = format!("{}{number}", crate::view::key_name(self.settings.keys()));
        let moves = self.next_moves();
        let Some(said) = moves.get(number - 1).cloned() else {
            self.notice = Some(match (moves.is_empty(), self.has_answer()) {
                // A row with no answer yet is the ordinary case: the work has
                // not finished, so there is nothing it could have offered.
                (true, false) => {
                    format!("nothing to take on {key}: the focused task has no answer yet")
                }
                (true, true) => {
                    format!("nothing to take on {key}: this answer ended without naming any moves")
                }
                (false, _) => format!(
                    "nothing on {key}: this answer named {} move{} ({})",
                    moves.len(),
                    if moves.len() == 1 { "" } else { "s" },
                    (1..=moves.len())
                        .map(|n| format!("{}{n}", crate::view::key_name(self.settings.keys())))
                        .collect::<Vec<String>>()
                        .join(" "),
                ),
            });
            return;
        };
        match &mut self.mode {
            // A line the human is already writing takes the move at its end,
            // on a line of its own: two sentences joined by a space become one
            // request, and the human would be sending them both.
            Mode::Input(input) if takes_a_move(&input.kind) => {
                let end = input.draft.len_chars();
                input.draft.set_caret(end);
                if !input.draft.text().trim().is_empty() {
                    input.draft.break_line();
                }
                input.draft.insert(&said);
                self.completion = None;
                // Focus is left as it was. A human who pressed Tab gave the
                // keys back to the work on purpose, and a move taken while
                // reading is not the surface's cue to take them again.
                self.notice = Some(match input.focused {
                    true => String::from(
                        "the move is in the line after your words: ⏎ sends it, ␛ drops the line",
                    ),
                    false => String::from("the move is in the draft: Tab back to it, ␛ drops it"),
                });
            }
            // A draft open for something else -- a knob, an address, a title --
            // is not a place a request can go, and appending to it would be the
            // surface answering a question nobody asked.
            Mode::Input(_) => {
                self.notice = Some(format!(
                    "this line answers the surface, not the model: ␛ drops it, then {key} takes the move"
                ));
            }
            Mode::Normal => {
                // A move is the next thing to ask for, so it opens the line a
                // task is written on: appending it after the row under the
                // cursor, where the human was pointing when they asked.
                let mut input = Input::new(InputKind::Append, said);
                // The caret goes after the sentence rather than in front of
                // it: a move taken is a move about to be sent, and a hand that
                // changes a word should not first walk past the words it is
                // keeping.
                let end = input.draft.len_chars();
                input.draft.set_caret(end);
                self.mode = Mode::Input(input);
                self.notice = Some(String::from(
                    "the move is in the line: ⏎ sends it, Tab takes the keys to the work",
                ));
            }
        }
    }

    /// Copy the focused task as the document a human would paste: its words,
    /// what the environment noted about it, and the answer -- without the round
    /// bills, which measure the work instead of being it, and without any of
    /// the glass the pane draws it in.
    fn yank_document(&mut self, verb: &str) {
        let Some(id) = self.target(verb) else {
            return;
        };
        let Some(node) = self.queue.get(id) else {
            return;
        };
        let mut doc = String::new();
        doc.push_str(&node.title);
        doc.push('\n');
        for notice in &node.notices {
            doc.push_str("note: ");
            doc.push_str(notice);
            doc.push('\n');
        }
        if let Some(result) = &node.result {
            doc.push('\n');
            // The moves' block is the surface's, not the answer's: the human
            // pastes this document somewhere that has no keys to press, where
            // three lines in a fence would be read as the model's words.
            doc.push_str(pearl_core::next::split(result).0);
            doc.push('\n');
        }
        self.pending_copy = Some(doc);
        self.notice = Some(String::from("copying..."));
    }

    /// The rows the draft is allowed to take: a third of the window, never
    /// fewer than two, never more than eight, and never so many that the two
    /// panes fall below three rows each. The dead without a limit is a window
    /// where a paragraph has eaten the queue.
    pub fn draft_cap(&self, height: usize) -> usize {
        let room = height.saturating_sub(8).max(1);
        (height / 3).clamp(1, 8).min(room)
    }

    /// What the draft needs said beside it, if anything: the way to break the
    /// line, until the line has been broken once. A hint about a key that has
    /// already been used is a hint that will never be read again.
    pub fn draft_hint(&self) -> Option<String> {
        let Mode::Input(input) = &self.mode else {
            return None;
        };
        if !input.focused {
            return Some(String::from("Tab to return"));
        }
        // A query is where the hand is looking: its prompt and the letters
        // typed so far take the hint line over everything else, and disappear
        // the moment the query is confirmed or cancelled. The editor owns the
        // query; this side only draws it.
        let query = match self.settings.keys() {
            Keys::Plain => self.plain.query(),
            Keys::Emacs => self.emacs.query(),
            Keys::Vim => self.vim.query(),
        };
        if let Some(query) = query {
            return Some(match query.replacement() {
                Some(replacement) => {
                    format!("{}{}/{}", query.prompt(), query.text(), replacement)
                }
                None => format!("{}{}", query.prompt(), query.text()),
            });
        }
        // A held task is a move half made: the ways to finish or undo it sit
        // on the line, because the row is behind the draft while it is open.
        if matches!(input.kind, InputKind::EditHand) && self.hand.is_some() {
            return Some(String::from("⏎ keep⋮ a place here⋮ i place first⋮ ␛ drop"));
        }
        // vim's Normal mode has no caret sign of its own, so the words being
        // readable would be the only way to tell it from Insert: the hint says
        // which one the keys are in.
        if self.vim_normal() {
            return Some(String::from("i insert"));
        }
        if input.draft.has_break()
            || !matches!(
                input.kind,
                InputKind::Append
                    | InputKind::InsertNow
                    | InputKind::Topic
                    | InputKind::Steer(_)
                    | InputKind::Nest(_)
                    | InputKind::Redirect(_)
                    | InputKind::EditHand
                    | InputKind::Aside
            )
        {
            return None;
        }
        // `C-j` is a break only where the terminal tells it apart from `C-m`;
        // elsewhere it arrives as Return and would hand the words in.
        let breakout = self.settings.keys() == Keys::Emacs && self.keys_capable;
        Some(String::from(match self.settings.keys() {
            Keys::Emacs if breakout => "C-j newline",
            _ if self.keys_capable => "S-⏎ newline",
            _ => "M-⏎ newline",
        }))
    }

    /// What the terminal can tell apart, as the surface last heard it.
    fn draft_encoding(&self) -> Encoding {
        if self.keys_capable {
            Encoding::Enhanced
        } else {
            Encoding::Plain
        }
    }

    /// The editor keys this terminal cannot deliver, in words: empty when every
    /// key the style binds arrives as written.
    pub fn draft_note(&self) -> String {
        if self.settings.keys() == Keys::Plain {
            return String::new();
        }
        // The table the keys will actually meet, not the editor's default one:
        // what the host binds on top is the host's to declare.
        let missing = self.draft_map().unreachable(self.draft_encoding());
        if missing.is_empty() {
            return String::new();
        }
        let said: Vec<String> = missing
            .iter()
            .take(3)
            .map(|entry| format!("{} {}", speak(&entry.key), entry.why))
            .collect();
        format!("this terminal cannot send {}", said.join("; "))
    }

    /// Tell the editors how wide the draft pane is. The pane calls this as it
    /// draws and the loop calls it again on a resize, so a key always folds to
    /// the glass the human can see. One column is margin. This is the only
    /// place the width is converted and stored.
    pub fn set_draft_width(&self, pane_width: usize) {
        self.draft_width.set(pane_width.saturating_sub(1).max(1));
    }

    /// The draft as the glass will draw it.
    pub fn draft_placed(&self, width: usize, rows: usize) -> Option<crate::draft::Placed> {
        let Mode::Input(input) = &self.mode else {
            return None;
        };
        // The furniture keeps one column of margin; the draft is furniture
        // while it is being written, so it keeps the same column.
        let (label, _) = self.prompt_parts();
        let label = format!(" {label}");
        let hint = self.draft_hint();
        Some(draft::place_with(
            &input.draft,
            &label,
            hint.as_deref(),
            width,
            rows,
            self.recenter.unwrap_or(draft::CaretPlacement::Follow),
        ))
    }

    /// The rows of the model list, each saying whether a key was found. A row
    /// that cannot be paid for is still choosable -- a local endpoint needs no
    /// key -- but it must not look like one that can.
    /// The values the open list offers, in the order the stepping key walks
    /// them. A list that offered a different set from the cycle would make the
    /// two keys disagree about what the setting can be.
    pub fn picker_rows(&self) -> Vec<String> {
        match self.pick_kind {
            Pick::Effort => {
                // A rung the endpoint refused keeps its row and gains a word.
                // Deleting it would hide the one thing this screen knows that
                // the human does not: why the word they want is not in force.
                let refused = self.settings.refused();
                let dialect = self.settings.dialect();
                let mut rows = vec![String::from("auto")];
                for rung in Effort::ladder() {
                    let mut row = rung.as_str().to_string();
                    if refused.contains(rung) {
                        row.push_str("   (this endpoint refused it)");
                    } else if !dialect.says(*rung) {
                        row.push_str("   (this endpoint has no setting for this strength)");
                    }
                    rows.push(row);
                }
                rows
            }
            Pick::Window => Settings::windows()
                .iter()
                .map(|w| format!("{}k", w / 1000))
                .collect(),
            Pick::Model => self.model_rows(),
            Pick::Endpoint(_) => {
                // The rows are what the eye reads, so the empty address is
                // spelled out here and read back as empty on Enter.
                let rows: Vec<(String, String, Option<&str>)> = self
                    .endpoint_choices()
                    .iter()
                    .map(|e| self.endpoint_row(e))
                    .collect();
                // The house is the first column and every row has one, so the
                // column is as wide as the longest name in this list rather
                // than a guess. Addresses line up under each other for the
                // same reason: the eye reads a column, not a paragraph.
                let width = rows
                    .iter()
                    .map(|(house, _, _)| crate::fit::width_of(house))
                    .max()
                    .unwrap_or(0);
                let mut lines: Vec<String> = rows
                    .iter()
                    .map(|(house, address, note)| {
                        let pad = " ".repeat(width - crate::fit::width_of(house));
                        match note {
                            Some(note) => format!("{house}{pad}  {address}  ({note})"),
                            None => format!("{house}{pad}  {address}"),
                        }
                    })
                    .collect();
                // The last row is not an address at all: it is the act of
                // naming one the list does not have.
                lines.push(String::from("enter an address of your own"));
                lines
            }
        }
    }

    /// The addresses on offer, in the order they are shown: every address a
    /// row already names, then the launch endpoint, then the ones the major
    /// houses publish. The last row of the list is the way to an address that
    /// is none of these, so this is not the whole list.
    ///
    /// An address the config already names is not offered twice, and the
    /// launch endpoint keeps its own row: a suggestion is a place requests can
    /// go, and a place already on the list is not a second place.
    fn endpoint_choices(&self) -> Vec<String> {
        let mut rows: Vec<String> = Vec::new();
        for c in self.settings.candidates() {
            if c.endpoint.is_empty() || rows.contains(&c.endpoint) {
                continue;
            }
            rows.push(c.endpoint.clone());
        }
        rows.push(String::new());
        // The launch endpoint answers to the first row: offering the address it
        // sends to a second time, under its URL, would be two rows for one
        // place -- and the eye would have no way to know they are the same.
        let launch = pearl_core::catalog::normalize_endpoint(&self.launch);
        // The machines a key already exists for come before the houses the
        // human has not paid: the list is a list of places they can go, and
        // these are the ones they have already been to.
        for address in &self.suggested {
            if address != &launch && !rows.contains(address) {
                rows.push(address.clone());
            }
        }
        for address in pearl_core::catalog::WELL_KNOWN {
            let address = address.to_string();
            if !rows.contains(&address) && address != launch {
                rows.push(address);
            }
        }
        rows
    }

    /// What an endpoint row shows: the house the address belongs to, the
    /// address itself, and the one thing neither can say -- that this is the
    /// place the process was launched against, which `-` names in the grammar
    /// and a sentence names on screen. The house is read off the address
    /// rather than stored, so the word is the one the header and the key
    /// lookup use; a host that belongs to no company is this machine.
    fn endpoint_row(&self, endpoint: &str) -> (String, String, Option<&'static str>) {
        if endpoint.is_empty() {
            let launch = pearl_core::catalog::normalize_endpoint(&self.launch);
            // Which address the launch endpoint is, when this surface was
            // told: a row that says only "the launch" makes the human guess.
            return match launch.is_empty() {
                true => (String::from("-"), String::from("the launch endpoint"), None),
                false => (
                    self.house(&launch),
                    pearl_core::catalog::wire_url(&launch),
                    Some("the launch endpoint"),
                ),
            };
        }
        // The list shows where the request goes, not the half of it the
        // config stores: `/chat/completions` is what the provider appends,
        // and an address the eye cannot see the end of is one it has to
        // trust.
        (
            self.house(endpoint),
            pearl_core::catalog::wire_url(endpoint),
            None,
        )
    }

    /// The house an address belongs to, as one word the human already meets in
    /// the header and in the name of the key: `api.deepseek.com` is `deepseek`.
    fn house(&self, endpoint: &str) -> String {
        pearl_core::catalog::house_of(endpoint).unwrap_or_else(|| String::from("local"))
    }

    /// Where the open list starts: on the value in force, so choosing nothing
    /// and pressing Enter is not a change. The mark on the screen is the same
    /// answer -- a list that marked one row and started on another would make
    /// the first press a jump.
    pub(crate) fn picker_start(&self) -> usize {
        match self.pick_kind {
            Pick::Model => self
                .settings
                .candidates()
                .iter()
                .position(|c| *c == self.settings.chosen())
                .unwrap_or(0),
            Pick::Effort => {
                let word = self.settings.effort().map(|e| e.as_str()).unwrap_or("auto");
                // The row may carry its reason after the word, so the word is
                // what is compared, not the line.
                self.picker_rows()
                    .iter()
                    .position(|r| r.split_whitespace().next() == Some(word))
                    .unwrap_or(0)
            }
            Pick::Window => {
                let now = self.settings.window();
                Settings::windows()
                    .iter()
                    .position(|w| *w == now)
                    .unwrap_or(0)
            }
            Pick::Endpoint(row) => {
                let now = row
                    .and_then(|n| {
                        self.settings
                            .candidates()
                            .get(n)
                            .map(|c| c.endpoint.clone())
                    })
                    .unwrap_or_default();
                self.endpoint_choices()
                    .iter()
                    .position(|e| *e == now)
                    .unwrap_or(0)
            }
        }
    }

    /// Open the values of one setting, on the value already in force.
    fn open_picker(&mut self, kind: Pick) {
        self.pick_kind = kind;
        self.picker = Some(self.picker_start());
    }

    fn model_rows(&self) -> Vec<String> {
        self.settings
            .candidates()
            .iter()
            .map(|c| {
                let found = match (&self.key_probe, c.endpoint.is_empty()) {
                    (Some(probe), false) => (probe.0)(&c.endpoint),
                    _ => true,
                };
                if found {
                    c.label()
                } else {
                    format!("{}  (no key)", c.label())
                }
            })
            .collect()
    }

    /// Keys while the model list is open. The rows are the product's own
    /// letters, so they mean the same thing here as anywhere else.
    fn handle_picker_key(&mut self, key: KeyEvent) {
        let rows = self.picker_rows().len();
        let at = self.picker.unwrap_or(0);
        let style = self.settings.keys();
        let up = matches!(key.code, KeyCode::Up)
            || (style == Keys::Vim && key.code == KeyCode::Char('k'))
            || (style == Keys::Emacs
                && key.code == KeyCode::Char('p')
                && key.modifiers.contains(KeyModifiers::CONTROL));
        let down = matches!(key.code, KeyCode::Down)
            || (style == Keys::Vim && key.code == KeyCode::Char('j'))
            || (style == Keys::Emacs
                && key.code == KeyCode::Char('n')
                && key.modifiers.contains(KeyModifiers::CONTROL));
        self.notice = None;
        match key.code {
            // The lists wrap: the address list is as long as the houses a
            // human has heard of, and a cursor that stops at the last row
            // makes the bottom of it the most expensive row to reach.
            _ if up => self.picker = Some(if at == 0 { rows - 1 } else { at - 1 }),
            _ if down => self.picker = Some((at + 1) % rows),
            KeyCode::Enter => {
                let said = match self.pick_kind {
                    Pick::Model => self.settings.choose(at + 1).map(|_| String::new()),
                    Pick::Effort => {
                        let row = self.picker_rows().get(at).cloned().unwrap_or_default();
                        let word = row.split_whitespace().next().unwrap_or("auto");
                        self.settings.apply(&format!("effort {word}"))
                    }
                    Pick::Window => {
                        let size = Settings::windows().get(at).copied().unwrap_or(0);
                        self.settings.apply(&format!("window {size}"))
                    }
                    Pick::Endpoint(row) => {
                        // Choosing an address moves to the id, and the last
                        // row is the one address the list cannot name.
                        let choices = self.endpoint_choices();
                        self.picker = None;
                        return match choices.get(at) {
                            Some(endpoint) => self.open_model_stage(row, endpoint.clone()),
                            None => self.open_endpoint_stage(row),
                        };
                    }
                };
                if let Err(why) = said {
                    self.notice = Some(why);
                }
                self.picker = None;
            }
            KeyCode::Char('d') if self.pick_kind == Pick::Model => {
                let said = self.settings.apply(&format!("remove {}", at + 1));
                self.notice = Some(match said {
                    Ok(s) | Err(s) => s,
                });
                // The list stays open -- dropping several rows is one sitting
                // -- but its cursor cannot point past what is left.
                let left = self.settings.candidates().len();
                self.picker = Some(at.min(left.saturating_sub(1)));
            }
            KeyCode::Char('a') if self.pick_kind == Pick::Model => {
                // One thing on the screen at a time: a list drawn over the
                // typing line ate every letter the human pressed next, which
                // is what "a does nothing" looked like.
                // A row is chosen in two stages: the address first, from the
                // ones already in use or typed, then the id against it.
                self.open_picker(Pick::Endpoint(None));
            }
            KeyCode::Char('e') if self.pick_kind == Pick::Model => {
                self.open_picker(Pick::Endpoint(Some(at)));
            }
            KeyCode::Esc | KeyCode::Char('q') => self.picker = None,
            KeyCode::Char('M') if self.pick_kind == Pick::Model => self.picker = None,
            KeyCode::Char('E') if self.pick_kind == Pick::Effort => self.picker = None,
            KeyCode::Char('W') if self.pick_kind == Pick::Window => self.picker = None,
            _ => {}
        }
    }

    /// The second stage of a candidate row: the id, typed by hand, against
    /// the address just chosen. An empty address is the launch endpoint.
    fn open_model_stage(&mut self, row: Option<usize>, endpoint: String) {
        let model = row
            .and_then(|n| self.settings.candidates().get(n).map(|c| c.model.clone()))
            .unwrap_or_default();
        let wire;
        let where_ = if endpoint.is_empty() {
            "the launch endpoint"
        } else {
            wire = pearl_core::catalog::wire_url(&endpoint);
            wire.as_str()
        };
        self.notice = Some(match row {
            Some(_) => format!("model id for {where_}"),
            None => format!("model id {where_} serves"),
        });
        self.mode = Mode::Input(Input::new(InputKind::ModelOf { row, endpoint }, model));
    }

    /// The first stage, typed: an address the list did not have.
    fn open_endpoint_stage(&mut self, row: Option<usize>) {
        let endpoint = row
            .and_then(|n| {
                self.settings
                    .candidates()
                    .get(n)
                    .map(|c| c.endpoint.clone())
            })
            .unwrap_or_default();
        self.notice = Some(String::from(
            "the address this row sends requests to -- two examples:",
        ));
        self.mode = Mode::Input(Input::new(InputKind::Endpoint(row), endpoint));
    }

    fn prompt(&mut self, kind: InputKind) {
        // One draft at a time: a second one would replace words the human may
        // still want, so the surface says where they are instead.
        if matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from(
                "a draft is open: Tab back to it, or ␛ to drop it",
            ));
            return;
        }
        let buffer = match &kind {
            InputKind::EditHand => self.hand_title().unwrap_or_default(),
            // Rewriting starts from what the task says now: an edit of one
            // clause is not worth an empty line.
            InputKind::Redirect(id) => self
                .queue
                .get(*id)
                .map(|n| n.title.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.mode = Mode::Input(Input::new(kind, buffer));
    }

    /// Hold a refused sentence -- as a task of its own, if the row has settled.
    ///
    /// A row that finishes while the words are being typed is the one refusal
    /// with no useful second try: the aim cannot come back, and typing the
    /// sentence again is the human paying for a race they did not run. The
    /// words were worth saying, so they become a task a `Tab` and an `Enter`
    /// away, and the notice says so -- a kept sentence with no way home is a
    /// lost one.
    fn keep_aimed_draft(&mut self, kind: InputKind, aim: NodeId, text: String) {
        let settled = self.queue.get(aim).map(|n| n.is_settled()).unwrap_or(true);
        if !settled {
            self.keep_draft(kind, text);
            return;
        }
        self.keep_draft_saying(
            InputKind::Append,
            text,
            "the words are kept as a new task: Tab back, Enter adds it",
        );
    }

    /// Put words back on the line, put down, after the queue refused them.
    ///
    /// A refusal that eats the sentence makes the human type it twice to learn
    /// something once; kept, the words are there for a retry or a different
    /// task, and `␛` still lets them go.
    fn keep_draft(&mut self, kind: InputKind, text: String) {
        self.keep_draft_saying(kind, text, "the words are kept: Tab back to them");
    }

    fn keep_draft_saying(&mut self, kind: InputKind, text: String, said: &str) {
        // A refusal of nothing took nothing: there is no sentence to put back
        // on the line, and the refusal's own words are the whole of the news.
        if text.trim().is_empty() {
            return;
        }
        let pictures = match &self.mode {
            Mode::Input(old) => old.pictures.clone(),
            Mode::Normal => Vec::new(),
        };
        let mut input = Input::new(kind, text);
        input.pictures = pictures;
        input.focused = false;
        self.mode = Mode::Input(input);
        if let Some(notice) = &self.notice {
            self.notice = Some(format!("{notice} -- {said}"));
        }
    }

    /// Copy staged pictures into the row's scratch and attach them. Returns
    /// how many made it: a failed copy must not silently drop a picture the
    /// human can no longer see in the draft.
    fn attach_staged(&mut self, id: NodeId, pictures: Vec<StagedImage>) -> usize {
        let mut attached = Vec::new();
        for staged in pictures {
            let path = std::env::temp_dir().join(format!(
                "pearl-image-{}-{}-{}",
                std::process::id(),
                id,
                staged.reference.label
            ));
            if std::fs::write(&path, &staged.bytes).is_ok() {
                let mut reference = staged.reference;
                reference.path = path;
                attached.push(reference);
            }
        }
        if attached.is_empty() {
            return 0;
        }
        let count = attached.len();
        let outcome = self.queue.attach_images(id, attached);
        if self.did("attach", outcome).is_some() {
            count
        } else {
            0
        }
    }

    fn commit_input(&mut self) {
        self.completion = None;
        self.picture_picker = false;
        // `did` clears the notice on a successful verb. A repeated picture is
        // a fact about the bytes, not about the last key, so carry it past
        // the commit instead of letting the ordinary attachment line bury it.
        let repeat_notice = self
            .notice
            .clone()
            .filter(|said| said.contains("earlier row"));
        let Mode::Input(input) = std::mem::replace(&mut self.mode, Mode::Normal) else {
            return;
        };
        let aim = input.kind.aim();
        let pictures = input.pictures.clone();
        let answering = matches!(input.kind, InputKind::Answer(_));
        // An answer wakes the runner. Attach before that wake, or the round
        // can ask for the picture in the same breath the human supplied it.
        let early = if answering {
            aim.map(|id| self.attach_staged(id, pictures.clone()))
                .unwrap_or(0)
        } else {
            0
        };
        let mut text = input.draft.into_text();
        if answering && text.trim().is_empty() && !pictures.is_empty() {
            let names = pictures
                .iter()
                .map(|p| format!("图{} {}", p.reference.label, p.reference.name))
                .collect::<Vec<_>>()
                .join(", ");
            text = format!("here is the picture: {names}");
        }
        match input.kind {
            InputKind::Topic => {
                // A line of work starts at the root, whatever level the words
                // beside it would land on: `A` is not another way to add a
                // part, it is the key that starts a new one.
                self.place_in_view("topic", Request::topic(text), Position::Root);
            }
            InputKind::Append => {
                // The row under the cursor is the place: this is the row after
                // that one, standing on the level that row stands on. Inside a
                // topic that is a part after the cursor's part; at the root it
                // is a row after the cursor's row.
                self.place_in_view("append", Request::task(text), Position::After);
            }
            InputKind::InsertNow => {
                // One place with two ends: `i` is the front of the level the
                // cursor's row stands on, `a` the back of that same row -- so
                // inside a topic both land among its parts, one at the front
                // and one just after the part under the cursor.
                self.place_in_view("insert", Request::task(text), Position::Now);
            }
            InputKind::Steer(id) => {
                let outcome = self.queue.steer(id, text.clone());
                if self.did("steer", outcome).is_none() {
                    // The task changed while the words were being typed: the
                    // refusal is the news, not a reason to eat the sentence.
                    self.keep_aimed_draft(InputKind::Steer(id), id, text);
                }
            }
            InputKind::Answer(id) => {
                // Answering ends the refusal: the next question this task
                // asks is a new one, and refusing it too would be silencing
                // a conversation the human just joined.
                self.declined.retain(|held| *held != id);
                let outcome = self.queue.answer(id, text.clone());
                if self.did("answer", outcome).is_none() {
                    // The row moved while the answer was being written. Undo
                    // the early attachment and put the whole draft back: a
                    // human who pasted a picture must not have to find it
                    // again on disk.
                    if early > 0 {
                        for staged in &pictures {
                            let _ = self.queue.detach_image(id, &staged.reference.label);
                        }
                    }
                    if !pictures.is_empty() {
                        let mut input = Input::new(InputKind::Answer(id), text);
                        input.pictures = pictures.clone();
                        input.focused = false;
                        self.mode = Mode::Input(input);
                    }
                }
            }
            InputKind::Nest(id) => {
                let outcome = self
                    .queue
                    .add_child(id, text.clone())
                    .map(|(_, events)| events);
                if self.did("nest", outcome).is_none() {
                    self.keep_draft(InputKind::Nest(id), text);
                }
            }
            InputKind::Redirect(id) => {
                let outcome = self.queue.redirect(id, text.clone());
                if self.did("rewrite", outcome).is_none() {
                    self.keep_aimed_draft(InputKind::Redirect(id), id, text);
                }
            }
            InputKind::EditHand => {
                // The node is in the tree while it is in the hand, so editing
                // its words is renaming it -- which is also what `r` does to a
                // topic: a topic is a label, and naming it is the edit.
                if let Some(id) = self.hand {
                    let outcome = self.queue.retitle(id, text);
                    self.did("edit", outcome);
                }
            }
            InputKind::Aside => {
                // One aside at a time. A second slot for a question still out
                // would be a queue in disguise, and the aside is the one move
                // on this surface that promises it is never a queue.
                if self.aside.as_ref().is_some_and(|a| a.is_asking()) {
                    self.notice = Some(String::from(
                        "still waiting on the last one -- Esc drops it",
                    ));
                    self.keep_draft(InputKind::Aside, text);
                } else {
                    self.aside = Some(Aside::new(text));
                }
            }
            InputKind::Config => match self.settings.apply(&text) {
                Ok(said) => self.notice = Some(said),
                Err(why) => self.notice = Some(why),
            },
            InputKind::Scope => {
                if text.trim().is_empty() {
                    self.notice = Some(String::from("scope needs a path"));
                } else {
                    self.notice = Some(match self.scope.include(text.trim()) {
                        Ok(said) => said,
                        Err(why) => why,
                    });
                }
            }
            InputKind::Endpoint(row) if text.trim().is_empty() || text.trim() == "-" => {
                // Nothing typed is the launch endpoint: the second stage must
                // still be reachable, because a model id alone is the row a
                // human adds most often.
                self.open_model_stage(row, String::new());
            }
            InputKind::Endpoint(row) => {
                // The address is read, not parsed: a whole request URL, a
                // missing scheme, or another API's path all name a base, and
                // the human is told what it became. Only an address pearl
                // cannot speak to at all sends them back to the list.
                match pearl_core::catalog::complete_endpoint(text.trim()) {
                    Err(why) => {
                        self.notice = Some(why);
                        self.open_picker(Pick::Endpoint(row));
                    }
                    Ok(done) => match pearl_core::catalog::protocol_complaint(&done.endpoint) {
                        Some(why) => {
                            self.notice = Some(why);
                            self.open_picker(Pick::Endpoint(row));
                        }
                        None => {
                            let note = done.note;
                            self.open_model_stage(row, done.endpoint);
                            if let Some(note) = note {
                                let asked = self.notice.take().unwrap_or_default();
                                self.notice = Some(format!("{note}; {asked}"));
                            }
                        }
                    },
                }
            }
            InputKind::ModelOf { row, endpoint } => {
                if text.trim().is_empty() {
                    self.notice = Some(String::from("a candidate needs a model id"));
                    return;
                }
                let line = match row {
                    Some(n) => format!("edit {} {} {}", n + 1, dash(&endpoint), text.trim()),
                    None => format!("add {} {}", dash(&endpoint), text.trim()),
                };
                match self.settings.apply(&line) {
                    // The notice names the resolved row -- `openai/gpt-4o`
                    // -- so the human sees what the endpoint made of it. A row
                    // just added is the row the human meant to use: it becomes
                    // the choice here, because the alternative is a second
                    // trip through a list whose new row is at the bottom.
                    Ok(said) => {
                        self.notice = Some(match row {
                            None => {
                                let added = self.settings.candidates().len();
                                match self.settings.choose(added) {
                                    Ok(_) => format!("{said}, now in use"),
                                    Err(_) => said,
                                }
                            }
                            Some(_) => said,
                        });
                    }
                    Err(why) => self.notice = Some(why),
                }
            }
        }
        // Staged pictures become row facts only when the words land. A row
        // that refused the steering kept its draft, so its pictures stay in
        // memory with the words rather than being copied to disk somewhere
        // the human cannot see. An answer attached them before the wake and
        // is counted already.
        let attached = if early > 0 {
            early
        } else if !pictures.is_empty()
            && matches!(self.mode, Mode::Normal)
            && let Some(id) = aim
        {
            self.attach_staged(id, pictures)
        } else {
            0
        };
        if attached > 0 {
            self.notice = Some(format!("attached {attached} picture(s) to this row"));
        }
        if let Some(said) = repeat_notice {
            self.notice = Some(said);
        }
    }

    /// Put a task where the act says, and look at it. The human named this
    /// task, so it is the one in front of them: the list puts it where the act
    /// says and the cursor goes with it. Leaving the cursor behind meant the
    /// report beside the list described the task before the one just typed.
    fn place_in_view(&mut self, verb: &str, request: Request, position: Position) {
        // Read before the row lands: `place` clears what the level was said
        // for, and the sentence below is about the place it landed in.
        let level = match position {
            Position::Root => None,
            _ => self.queue.level(),
        };
        // Words typed here are the human's to start. A task lands waiting, so a
        // list can be composed before any of it is paid for; a topic is a place
        // and has no round to start, so it lands like a place.
        let outcome = if request.form == Form::Task {
            self.queue.place_held(request, position)
        } else {
            self.queue.place(request, position)
        };
        // Whether the row waits is the tree's answer, not the form's: a task
        // typed anywhere waits for `␠`, and a topic is a place with no round
        // to start.
        let landed = outcome.as_ref().ok().map(|(id, _)| *id);
        if let Some(id) = landed {
            let _ = self.queue.focus_on(id);
        }
        let waits = landed.and_then(|id| self.queue.get(id)).is_some_and(|n| {
            n.state == NodeState::Paused
                || (n.state == NodeState::Queued && n.held)
                || n.state == NodeState::AwaitingInput
        });
        let said = match verb {
            "append" => "added",
            "insert" => "inserted",
            "topic" => "started",
            other => other,
        };
        if self.did(verb, outcome).is_some() {
            self.notice = Some(self.landed(said, level, waits));
        }
    }

    /// `a`/`i` with a task in the hand: put it where the level says.
    ///
    /// The level is the one the row would be typed on -- the row under the
    /// cursor, or the one a step out named -- and the act is the end of it or
    /// its front. A topic in the hand over a topic is not a place but a merge,
    /// and a merge takes a name off the list, so it is asked for twice.
    fn place_hand(&mut self, position: Position) {
        let Some(id) = self.hand.take() else {
            self.notice = Some(String::from("place: the hand is empty; take a task first"));
            return;
        };
        let held = self.queue.get(id).map(|n| n.form);
        let empty = self.queue.get(id).is_some_and(|n| n.children.is_empty());
        let host = self.queue.level();
        // A topic is a root: beside the work of another topic it would be a
        // topic inside a topic, which is not a place. Only a topic is a place
        // two topics can be dropped onto as a merge; every other level is a
        // list the hand can land on, and the key that fixes it is the one that
        // says the level, with the hand kept where it is.
        let host_topic = host.filter(|h| self.queue.get(*h).is_some_and(|n| n.form == Form::Topic));
        if let (Some(Form::Topic), Some(host)) = (held, host_topic) {
            if empty {
                self.notice = Some(String::from(
                    "a topic is a root: u steps out of it, then a puts it beside the work",
                ));
                self.hand = Some(id);
                return;
            }
            if self.merge_asked != Some((id, host)) {
                self.merge_asked = Some((id, host));
                self.notice = Some(format!(
                    "a here merges \"{}\" into \"{}\": {} part(s) move in and its name goes; a again",
                    self.title_of(id),
                    self.title_of(host),
                    self.queue.get(id).map(|n| n.children.len()).unwrap_or(0)
                ));
                self.hand = Some(id);
                return;
            }
            let held_title = self.title_of(id);
            let outcome = self.queue.place_node(id, Position::Into(host));
            if self.did("merge", outcome).is_some() {
                self.merge_asked = None;
                self.notice = Some(format!(
                    "merged \"{held_title}\" into \"{}\"",
                    self.title_of(host)
                ));
            } else {
                self.hand = Some(id);
            }
            return;
        }
        // Read before the move: a settled row dropped into a line is an
        // answer the human is filing, and the line says so.
        let settled = self.queue.get(id).is_some_and(|n| n.is_settled());
        let outcome = self.queue.place_node(id, position);
        match self.did("place", outcome) {
            // A refused placement must not swallow the hand: the node stays
            // lifted, and it is still theirs to put somewhere else.
            None => self.hand = Some(id),
            Some(_) => {
                // A move is a place change: the row keeps whatever it was
                // doing, so the line says where it went and nothing about
                // starting or stopping it.
                let mut line = self.landed("placed", host, false);
                if settled {
                    line.push_str("; the row had already finished");
                }
                if self.queue.can_undo_move() {
                    line.push_str("; Z undoes the move");
                }
                self.notice = Some(line);
            }
        }
    }

    /// The words of the thing in the hand, read from the tree: the hand holds
    /// a node, so the footer always shows what the node says now.
    /// The form of the row in the hand, or nothing when the hand is empty.
    pub fn hand_form(&self) -> Option<Form> {
        self.hand.and_then(|id| self.queue.get(id)).map(|n| n.form)
    }

    pub fn hand_title(&self) -> Option<String> {
        self.hand
            .and_then(|id| self.queue.get(id))
            .map(|n| n.title.clone())
    }

    /// How many rows a runner is working in this instant: a row in flight,
    /// and nothing else. A row that stopped on a question, was set aside by
    /// the human, or settled is a row no runner is holding: quitting leaves
    /// the queue as it stands, and a row that is not moving is still there to
    /// be started or resumed next time. Only a call in flight would be walked
    /// out on, and that is what the refusal is for.
    /// `q` and `C-c` read this so neither can walk out on a runner that is
    /// working.
    fn running_tasks(&self) -> usize {
        self.queue
            .view()
            .iter()
            .filter(|n| n.state == NodeState::Running)
            .count()
    }

    /// Refuse to leave while a runner is still working: a surface that quits
    /// takes the runner with it, and the rows are the human's to cancel, not
    /// the terminal's to abandon. The way out is one key per row, and then
    /// `q` and `C-c` mean what they say.
    ///
    /// The sentence is written once. `q` and `C-c` are two doors into the same
    /// refusal, and two copies of a sentence about the same state are two
    /// sentences that drift apart. Answers whether it refused.
    fn quit_refused(&mut self) -> bool {
        let live = self.running_tasks();
        if live == 0 {
            return false;
        }
        self.notice = Some(format!(
            "quit: {live} {} still running; c cancels the row under the cursor, and q or C-c quits once nothing is running",
            if live == 1 { "task is" } else { "tasks are" }
        ));
        true
    }

    /// What is in force, in one line. A knob nobody can read is a knob nobody
    /// trusts: the human has to see the model and the window they are on.
    /// The status row as whole items, most important first, so a narrow
    /// window drops readings rather than cutting them in half.
    /// The one header line: the name, what it is talking to, where it stands,
    /// and what it has cost. Most important first, so a narrow window drops
    /// readings rather than cutting them.
    pub fn header_items(&self) -> Vec<String> {
        let mut items = vec![wordmark().to_string()];
        let s = self.settings_items();
        // model, ctx, think and the keyboard lead; the ground follows the
        // settings, because the keys a person reaches for while the window is
        // on their mind matter more than the directory they read once a day.
        items.extend(s.iter().take(4).cloned());
        items.extend(self.place_items());
        items.extend(s.iter().skip(4).cloned());
        items
    }

    /// What `c` does to the row at hand, chosen by the queue's own table.
    ///
    /// One key, three readings, and the row names the one this row takes: a
    /// place nobody has touched is taken apart and its parts stand where it
    /// stood, a line under way is stopped whole, and a settled row leaves the
    /// list. Dissolve comes first because it is the reading that keeps the
    /// work: where two would be taken -- a topic with nothing in it is both
    /// dissolvable and cancellable -- the one that leaves the parts on the
    /// list is the one a hand can still take back, and the other is one
    /// keystroke away when the parts have started.
    ///
    /// The row and the key both ask this, so a row that says `c dissolve` is a
    /// key that dissolves: written twice, the two answers drifted into a line
    /// that promised to stop a topic it went on to take apart.
    fn c_verb(&self, id: NodeId) -> Option<pearl_core::Verb> {
        [
            pearl_core::Verb::Dissolve,
            pearl_core::Verb::Cancel,
            pearl_core::Verb::Drop,
        ]
        .into_iter()
        .find(|verb| self.queue.can(id, *verb))
    }

    /// Whether `A` would make a new topic here: a topic is a root, so the key
    /// is refused inside one. The same question is asked by `handle_key` when
    /// it refuses, so the row cannot print a key the key would turn down.
    /// (With a row in the hand `A` means something else -- see
    /// `Queue::can_promote` -- and `row_label` answers that in its own branch.)
    fn can_make_topic(&self) -> bool {
        self.queue.scope().is_none()
            && self
                .focused()
                .and_then(|id| self.queue.get(id))
                .is_none_or(|n| n.parent.is_none())
    }

    /// What the row calls this key, given the task the cursor is on.
    ///
    /// The row is the keyboard of one task: a key that the queue would refuse
    /// is not offered, and a key whose work depends on the state is called what
    /// it does to this one. The table in `pearl-core` decides whether a verb
    /// would be taken, so the row cannot promise what the queue would refuse;
    /// the words are the surface's own, because "steer" and "answer" are two
    /// readings of one key and only the screen knows which reading applies.
    ///
    /// With nothing focused there is no task to describe, so the row falls back
    /// to what a queued task offers -- the shape the human meets first.
    fn row_label(&self, verb: &Verb) -> Option<String> {
        use pearl_core::{NodeState, Verb as Act};
        let Some(row) = verb.row else { return None };
        let key = styled_key(verb, self.settings.keys());
        let spell = |said: &str| -> String {
            if key == verb.keys {
                String::from(said)
            } else {
                said.replacen(verb.keys, key, 1)
            }
        };
        // A row in the hand is a different keyboard. Every key below is
        // refused while the move is half made, so the row offers the ones that
        // finish it -- and calls them what they do to the held row, because `r`
        // retypes the row in the hand and not the row under the cursor.
        if self.hand.is_some() {
            let held_topic = self.hand_form() == Some(Form::Topic);
            let over_topic = self
                .queue
                .level()
                .is_some_and(|id| self.queue.get(id).is_some_and(|n| n.form == Form::Topic));
            return match verb.keys {
                // A topic over a topic is a merge only when it has parts to
                // merge; an empty one has no place here and the row says so
                // with the words it prints for `a`.
                "a" if held_topic && over_topic => None,
                "a" => Some(String::from("a place")),
                // A topic cannot stand inside a topic, so a first part is not
                // an answer over one either.
                "i" if held_topic && over_topic => None,
                "i" => Some(String::from("i first")),
                // `A` turns the held row into a topic. The queue says whether
                // that row can take it: a topic already is one, and work in
                // flight has to settle first. Both the key and this row ask
                // the same question, so the row cannot promise a refusal.
                "A" => self.hand.and_then(|id| {
                    self.queue
                        .can_promote(id)
                        .then_some(String::from("A topic"))
                }),
                "r" if self.hand_renameable() => Some(String::from("r rename")),
                "r" => None,
                "␛" => Some(String::from("␛ put back")),
                // Over a topic there is nothing to step into: the key that
                // answers is the step out.
                "⏎|u" if held_topic && over_topic => Some(String::from("u steps out")),
                "⏎|u" => Some(String::from(row)),
                _ => None,
            };
        }
        let Some(id) = self.focused() else {
            // Nothing is under the cursor, so the row is the keys that need no
            // row: the two that make one, the one that puts it first, the way
            // out of a level, and the ones that change the screen or the
            // settings. Every other word would answer "nothing is focused",
            // and a row is a keyboard, not a preview of one.
            return match verb.keys {
                "a" | "i" | "/" | "T" | "S" | ":" | "1|2|3" => Some(spell(row)),
                // A topic is a root: the row keeps the key that makes roots
                // only where one can be made. The key says the same thing.
                "A" if self.can_make_topic() => Some(spell(row)),
                "Z" => self.queue.can_undo_move().then(|| spell(row)),
                // `u` leaves a level and `⏎` needs a row to go into; the pair
                // is one label, so it is shown only while the step out is a
                // real move.
                "⏎|u" if self.queue.scope().is_some() => Some(String::from("u out")),
                _ => None,
            };
        };
        let found = self.queue.get(id);
        let is_topic = found.as_ref().is_some_and(|n| n.form == Form::Topic);
        let label = match verb.keys {
            // The hand's own key: with nothing in it, `␛` closes something and
            // is not one of the row's words.
            "␛" => None,
            // `A` on a row (no hand) makes a new root topic. Inside one, the
            // key answers "a topic is a root" and the row must not print it.
            "A" => self.can_make_topic().then_some(row),
            "t" => self.queue.can(id, Act::Take).then_some(row),
            "s" => match found.map(|n| n.state) {
                Some(NodeState::AwaitingInput) => Some("s answer"),
                _ if self.queue.can(id, Act::Steer) => Some("s steer"),
                _ => None,
            },
            "r" => self.queue.can(id, Act::Rewrite).then_some("r rewrite"),
            "c" => match self.c_verb(id) {
                Some(Act::Dissolve) => Some("c dissolve"),
                Some(Act::Drop) => Some("c drop"),
                Some(_) => Some("c cancel"),
                None => None,
            },
            "␠" if is_topic => {
                // A place has no state of its own: the word is about its
                // parts, and the same key says it for all of them.
                if self.queue.parts_can_run(id) {
                    Some("␠ run")
                } else if self.queue.parts_can_pause(id) {
                    Some("␠ pause")
                } else {
                    None
                }
            }
            "␠" => {
                // Run first: a stopped task is one key from going on, and a
                // held queued task is stopped too -- hold would be a no-op.
                if self.queue.can(id, Act::Run) {
                    Some("␠ run")
                } else if self.queue.can(id, Act::Hold) {
                    Some("␠ pause")
                } else {
                    None
                }
            }
            // A worktree is a topic's second ground. The row prints the one
            // key that would be taken now: `o` cuts a tree when there is none,
            // `O` lands one when there is. They used to be printed together,
            // which meant one of them always promised a refusal. The help
            // still teaches them as one pair; only the keyboard splits them.
            "o|O" => {
                if !is_topic || !self.in_repo() {
                    None
                } else if found.as_ref().is_some_and(|n| n.worktree.is_some()) {
                    Some("O land")
                } else {
                    Some("o worktree")
                }
            }
            "R" => self.queue.can(id, Act::Retry).then_some(row),
            "!" => self.queue.can(id, Act::Start).then_some(row),
            // A row is only offered the key that takes a move back when there
            // is a move to take back: the row is a keyboard, and a key it
            // would refuse is not on it.
            "Z" => self.queue.can_undo_move().then_some(row),
            // The level keys are the row's only while a move is half made:
            // the rest of the time the prompt says where the words land, and
            // two more words on the row would be furniture.
            "⏎|u" => None,
            _ => Some(row),
        };
        label.map(spell)
    }

    /// The keys in the order a hand reaches for them, grouped by what the hand
    /// is doing. The order is the row's own (`ROW_GROUPS`), not the table's:
    /// the row is fitted from its end, so the group that rides last is the
    /// group a narrow window yields first.
    ///
    /// The knobs M, E and W are not here. The header already prints each with
    /// its key beside the reading it changes, which is a better place to learn
    /// it than a list of letters.
    pub fn key_groups(&self) -> Vec<(&'static str, Vec<String>)> {
        let mut groups: Vec<(&'static str, Vec<String>)> = Vec::new();
        for group in ROW_GROUPS {
            // The row carries what acts on the queue; what moves a window is
            // written on that window's own rule, so the look seat here is only
            // whatever verbs the row has room for (today, the panes key).
            let items: Vec<String> = VERBS
                .iter()
                .filter(|verb| !verb.tail && verb.group == group)
                .filter_map(|verb| self.row_label(verb))
                .collect();
            if !items.is_empty() {
                groups.push((group, items));
            }
        }
        groups
    }

    /// The two keys the row keeps at its end: the way to the whole table and
    /// the way out. They are words the row is not allowed to drop, so a narrow
    /// window loses readings before it loses the exit.
    pub fn tail_items(&self) -> Vec<String> {
        // The way in is the one key the table cannot teach, because the table
        // is what it opens; the way out is a row like any other.
        let mut items = vec![String::from("? keys")];
        // Quitting with a task in the hand is refused -- the words would be
        // lost -- and quitting over a runner that is still working is refused
        // too, so the row offers `q` only when the key would be taken: a row
        // that shows a quit it will turn down is a row that lies.
        if self.hand.is_none() && self.running_tasks() == 0 {
            items.extend(
                VERBS
                    .iter()
                    .filter(|v| v.tail)
                    .filter_map(|v| v.row.map(String::from)),
            );
        }
        items
    }

    /// The same groups as the row, in the table's order, each key given the
    /// sentence that says what it does -- in both languages, because the
    /// screen can be read in either and a translation invented at draw time
    /// is a translation that drifts. The order is the table's and not the
    /// row's (`ROW_GROUPS`) because here a group is a page, and a page is
    /// found by scrolling rather than by being early.
    ///
    /// The English is written for someone who has never read this repository,
    /// and the Chinese is written for someone who has never read it in
    /// English: neither is the other's shadow. A word this project invented --
    /// the hand, level, steer, nest -- is explained where it is used, because
    /// a glossary the reader has to open first is a key they never press.
    /// The report's page, as this terminal can send it.
    fn emacs_page(&self) -> (&'static str, &'static str) {
        emacs_page(self.keys_capable)
    }

    /// The report's ends, as this terminal can send them.
    fn emacs_ends(&self) -> (&'static str, &'static str) {
        emacs_ends(self.keys_capable)
    }

    pub fn help_groups(&self) -> Vec<(&'static str, &'static str, Vec<HelpRow>)> {
        let row = |k: &str, en: &str, zh: &str| HelpRow {
            keys: String::from(k),
            en: String::from(en),
            zh: String::from(zh),
        };
        // One line per window, in the order a hand uses them: a line, a page,
        // the ends. The style's own list, not a second copy of it -- the same
        // rules `offered_keys` reads, so a key the screen prints and a key the
        // usage report knows cannot part company.
        let rules = motions(self.settings.keys(), self.keys_capable);
        let mut look: Vec<HelpRow> = Vec::new();
        for window in ["queue", "report", "level"] {
            let line = |said: fn(&Motion) -> &'static str| -> String {
                rules
                    .iter()
                    .filter(|rule| rule.window == window)
                    .map(|rule| format!("{} {}", rule.keys, said(rule)))
                    .collect::<Vec<_>>()
                    .join(pearl_core::FIELD_SEP)
            };
            look.push(HelpRow {
                keys: String::from(window),
                en: line(|rule| rule.en),
                zh: format!("{}  {}", window_names(window), line(|rule| rule.zh)),
            });
        }
        // The editor's keys are the editor's: `pearl-text`, `pearl-emacs` and
        // `pearl-vim` each carry a help of their own, and this screen names the
        // keys this surface answers. A row repeating them was a second copy
        // that went stale the moment a table changed.
        let mut groups: Vec<(&'static str, &'static str, Vec<HelpRow>)> = Vec::new();
        for verb in VERBS {
            let (en, zh) = group_names(verb.group);
            let keys = verb_keys(verb, self.settings.keys());
            match groups.iter_mut().find(|(name, _, _)| *name == en) {
                Some((_, _, rows)) => rows.push(row(&keys, verb.en, verb.zh)),
                None => {
                    let mut rows = if en == "look" {
                        look.clone()
                    } else {
                        Vec::new()
                    };
                    rows.push(row(&keys, verb.en, verb.zh));
                    groups.push((en, zh, rows));
                }
            }
        }
        // Three words the screen uses everywhere and explains nowhere. On the
        // card they are one line each: what it is, and whether it runs. The
        // keys stay in the groups below, where the table owns them.
        groups.push((
            "model",
            "模型",
            vec![
                row(
                    "task",
                    "one thing, run once; `a` adds one where the cursor is",
                    "task：一件事，跑一次；`a` 在光标处新增",
                ),
                row(
                    "topic",
                    "a line of work that holds tasks and never runs; `A` makes one",
                    "topic：一条工作线，只收 task、自己从不运行；`A` 新建",
                ),
                row(
                    "at a topic",
                    "`⏎` steps into it: `a` then adds a task after the part under the cursor, `i` at the front of its parts, and `A` starts a topic of its own",
                    "在标题上：`⏎` 先进去；进去后 `a` 加在光标那一项后面，`i` 加到最前面；`A` 另起一条工作线",
                ),
                row(
                    "hand",
                    "the row being moved: `a` places it after this row, `i` first on this level, `⏎` goes into a topic, `␛` puts it back",
                    "hand：正在搬动的那一行；`a` 放在这一行之后，`i` 放到本层最前，`⏎` 进入 topic，`␛` 丢弃",
                ),
            ],
        ));
        groups
    }

    /// How many lines the key screen has, so scrolling knows where it ends.
    pub fn help_len(&self) -> usize {
        let groups: usize = self.help_groups().iter().map(|(_, _, e)| 1 + e.len()).sum();
        1 + groups + self.place_items().len()
    }

    /// Move through the key screen. True when the key was a movement, so the
    /// caller knows the human is still reading rather than leaving.
    /// The request in front of the cursor, which is what the queue row cuts.
    pub fn request_text(&self) -> String {
        self.queue
            .focus()
            .and_then(|id| self.queue.get(id))
            .map(|node| node.title)
            .unwrap_or_default()
    }

    /// How far the request screen may move. The wrapped height is only known
    /// where the width is, so this counts whole characters as a floor: the
    /// screen clamps to its own lines when it draws.
    pub fn scroll_read(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let line = match key.code {
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && !alt => 1,
            KeyCode::Char('k') if style == Keys::Vim && !alt => -1,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl => 10,
            KeyCode::Char('v') if style == Keys::Emacs && alt => -10,
            // The screen `f` opens is a document, so it pages the way the
            // style pages one: a vim hand's `f`|`b` here rather than the
            // screen closing under the key it expected to move it.
            KeyCode::Char('f') if style == Keys::Vim && !alt && !ctrl => 10,
            KeyCode::Char('b') if style == Keys::Vim && !alt && !ctrl => -10,
            _ => return false,
        };
        let at = self.read_at as isize + line;
        self.read_at = at.max(0) as usize;
        true
    }

    fn scroll_help(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let line = match key.code {
            KeyCode::Tab => {
                self.help_lang = match self.help_lang {
                    Lang::En => Lang::Zh,
                    Lang::Zh => Lang::En,
                };
                return true;
            }
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && !alt => 1,
            KeyCode::Char('k') if style == Keys::Vim && !alt => -1,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl => 10,
            KeyCode::Char('v') if style == Keys::Emacs && alt => -10,
            _ => return false,
        };
        // Clamped to the screen's own length: an offset that runs past the
        // end is a scroll that has to be walked back before anything moves.
        let last = self.help_len().saturating_sub(1);
        self.help_at = ((self.help_at as isize + line).max(0) as usize).min(last);
        true
    }

    /// Whether the bottom row belongs to the human's typing rather than to
    /// the legend: an open prompt, or a request held in the hand.
    pub fn is_prompting(&self) -> bool {
        matches!(self.mode, Mode::Input(_))
    }

    /// The shape the terminal's caret wears while a prompt is open. Only vim
    /// has modes to read a shape from; plain and emacs are always writing, so
    /// they keep a bar. A draft that is not open has no shape to name -- the
    /// surface hides the cursor and parks it instead.
    pub fn caret_shape(&self) -> pearl_vim::CursorShape {
        if self.settings.keys() == pearl_core::Keys::Vim {
            self.vim.cursor_shape()
        } else {
            pearl_vim::CursorShape::Bar
        }
    }

    /// Put one picture into the aimed draft, under its next label. Every
    /// route in -- a pasted path and the system clipboard -- meets here, so
    /// the byte guard, the row's budget and the two repetition questions are
    /// asked once. The same bytes on the same draft are one picture; bytes
    /// already sent on a row get staged but are named as a repeat, because
    /// sending them again is billable and the human should know (ADR 113).
    fn stage_picture_bytes(
        &mut self,
        bytes: Vec<u8>,
        path: std::path::PathBuf,
        scaled: bool,
    ) -> String {
        let Mode::Input(input) = &self.mode else {
            return String::from("no draft open: press s on the row first");
        };
        if input.pictures.len() >= pearl_image::MAX_PER_ROW {
            return String::from("a row carries at most four pictures");
        }
        let used = input.pictures.iter().fold(0usize, |sum, picture| {
            sum.saturating_add(picture.bytes.len())
        });
        if used.saturating_add(bytes.len()) > pearl_image::MAX_BYTES_PER_ROW {
            return String::from("a row carries at most ten megabytes of pictures");
        }
        let label = (input.pictures.len() + 1).to_string();
        let Some(reference) = pearl_image::ImageRef::new(&label, &path, &bytes) else {
            return String::from("that is not a picture PEARL can read");
        };
        let repeated = self
            .queue
            .image_origin(reference.fingerprint, reference.size)
            .is_some();
        let name = reference.name.clone();
        let Mode::Input(input) = &mut self.mode else {
            unreachable!()
        };
        if input.pictures.iter().any(|p| p.reference.matches(&bytes)) {
            return String::from("that picture is already on this draft");
        }
        input.pictures.push(StagedImage { reference, bytes });
        let base = if scaled {
            format!("scaled {name} to fit the row's guard")
        } else {
            format!("attached {name} to this draft")
        };
        if repeated {
            format!("{base}; this picture was already attached to an earlier row")
        } else {
            base
        }
    }

    /// Take pasted text as text. One break is one break: `\r\n` is how
    /// Windows writes it, and turning a break into a Return would commit the
    /// prompt and leave the rest of the paste to be read as keys. With no
    /// prompt open there is nothing a paste is an answer to, so it places
    /// nothing.
    pub fn paste(&mut self, text: &str) {
        if !matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from("no draft open: press s on the row first"));
            return;
        }
        // The breaks are the text's own now -- a draft may hold a paragraph.
        // A tab has no column to mean anything in, so it becomes one space.
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', " ");
        let path = text.trim().to_string();
        let is_file = !path.is_empty() && std::path::Path::new(&path).is_file();
        let house = self.house_for_selection();
        let model = self.settings.model();
        let vision = self
            .card_for(&house, &model)
            .is_some_and(|card| card.vision);
        let mut notice = None;
        let mut staged = None;
        {
            let Mode::Input(input) = &mut self.mode else {
                unreachable!()
            };
            if !is_file {
                input.draft.insert(&text);
            } else if input.kind.aim().is_none() {
                notice = Some(String::from("pictures need a row: press s on it first"));
            } else if !vision {
                notice = Some(format!(
                    "{model} cannot read pictures; choose a model with image input"
                ));
            } else if input.pictures.len() >= pearl_image::MAX_PER_ROW {
                notice = Some(String::from("a row carries at most four pictures"));
            } else {
                let used = input.pictures.iter().fold(0usize, |sum, picture| {
                    sum.saturating_add(picture.bytes.len())
                });
                let room = pearl_image::MAX_BYTES_PER_ROW.saturating_sub(used).max(1);
                match std::fs::read(&path) {
                    Ok(bytes) if bytes.len() <= room => {
                        staged = Some((bytes, std::path::PathBuf::from(&path), false));
                    }
                    Ok(bytes) => match pearl_image::shrink_to_fit(&bytes, room) {
                        Some(fit) => {
                            let png = std::path::Path::new(&path).with_extension("png");
                            staged = Some((fit.bytes, png, true));
                        }
                        None => {
                            notice = Some(String::from(
                                "that file is not a picture PEARL can read or fit",
                            ));
                        }
                    },
                    Err(why) => {
                        notice = Some(format!("could not read that picture: {why}"));
                    }
                }
            }
        }
        if let Some((bytes, path, scaled)) = staged {
            self.notice = Some(self.stage_picture_bytes(bytes, path, scaled));
        }
        if notice.is_some() {
            self.notice = notice;
        }
    }

    /// Read a picture off the system clipboard on the human's key and stage
    /// it in the aimed draft. The checks are the ones a pasted path gets: a
    /// draft must be open and aimed, the model must take images, and the row's
    /// picture budget must have room. The bytes have no path of their own, so
    /// a stable synthetic name carries the MIME to `ImageRef`; the bytes land
    /// in scratch only on `Enter` (ADR 108).
    pub fn paste_picture(&mut self) {
        if !matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from("no draft open: press s on the row first"));
            return;
        }
        let house = self.house_for_selection();
        let model = self.settings.model();
        let vision = self
            .card_for(&house, &model)
            .is_some_and(|card| card.vision);
        // Read only after the cheap refusals: a text-only model or a draft
        // with no row must not fork a platform command for a picture it will
        // throw away.
        let aim = match &self.mode {
            Mode::Input(input) => input.kind.aim(),
            _ => None,
        };
        let notice = if aim.is_none() {
            Some(String::from("pictures need a row: press s on it first"))
        } else if !vision {
            Some(format!(
                "{model} cannot read pictures; choose a model with image input"
            ))
        } else {
            let clipboard = self.clipboard.clone();
            match clipboard.and_then(|handle| (handle.0).read_picture()) {
                None => Some(String::from("no picture on the clipboard")),
                Some(clip) => Some(self.stage_clipboard_picture(clip)),
            }
        };
        if let Some(said) = notice {
            self.notice = Some(said);
        }
    }

    /// Stage a picture the shared clipboard just offered, under the aimed
    /// draft's next label. The checks are the ones a pasted path gets; the
    /// caller has already refused a closed or unaimed draft and a text-only
    /// model, so this only decides whether the bytes fit (ADR 108, ADR 110).
    fn stage_clipboard_picture(&mut self, clip: pearl_clipboard::ClipboardPicture) -> String {
        let name = clip.name().to_string();
        if clip.bytes.len() > pearl_clipboard::MAX_CLIPBOARD_BYTES {
            let room = match &self.mode {
                Mode::Input(input) => pearl_image::MAX_BYTES_PER_ROW.saturating_sub(
                    input.pictures.iter().fold(0usize, |sum, picture| {
                        sum.saturating_add(picture.bytes.len())
                    }),
                ),
                _ => pearl_image::MAX_BYTES_PER_ROW,
            }
            .max(1);
            return match pearl_image::shrink_to_fit(&clip.bytes, room) {
                Some(fit) => self.stage_picture_bytes(
                    fit.bytes,
                    std::path::PathBuf::from("clipboard.png"),
                    true,
                ),
                None => String::from("that picture is over ten megabytes and cannot be fitted"),
            };
        }
        self.stage_picture_bytes(clip.bytes, std::path::PathBuf::from(name), false)
    }

    /// Before the editors see a paste key, ask the shared clipboard. A picture
    /// is staged and the key consumed; words are fed into the style's own
    /// register so its native paste key still puts them where that editor
    /// would. Vim's `p` and `P` both read that register, as emacs's `C-y`
    /// reads its ring. Returns true only when the key was consumed. A
    /// clipboard with neither, or no clipboard installed, leaves the key to
    /// the editor as before (ADR 110).
    fn try_clipboard_paste(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let vim_mode = self.vim.mode();
        let is_vim_paste = style == Keys::Vim
            && matches!(&self.mode, Mode::Input(_))
            && matches!(
                vim_mode,
                pearl_vim::Mode::Normal
                    | pearl_vim::Mode::Visual
                    | pearl_vim::Mode::VisualLine
                    | pearl_vim::Mode::VisualBlock
            )
            && self.vim.named_register().is_none()
            && matches!(key.code, KeyCode::Char('p' | 'P'))
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        let is_emacs_y = style == Keys::Emacs
            && key.code == KeyCode::Char('y')
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        let is_plain_v = style == Keys::Plain
            && matches!(&self.mode, Mode::Input(_))
            && key.code == KeyCode::Char('v')
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        if !is_vim_paste && !is_emacs_y && !is_plain_v {
            return false;
        }
        let Some(handle) = self.clipboard.clone() else {
            return false;
        };
        // A picture beats words: a screenshot copy puts pixels on the
        // clipboard, and there is no text paste to fall back to for it.
        if let Some(clip) = (handle.0).read_picture() {
            let aim = match &self.mode {
                Mode::Input(input) => input.kind.aim(),
                _ => None,
            };
            let house = self.house_for_selection();
            let model = self.settings.model();
            let vision = self
                .card_for(&house, &model)
                .is_some_and(|card| card.vision);
            if aim.is_none() {
                self.notice = Some(String::from("pictures need a row: press s on it first"));
            } else if !vision {
                self.notice = Some(format!(
                    "{model} cannot read pictures; choose a model with image input"
                ));
            } else {
                self.notice = Some(self.stage_clipboard_picture(clip));
            }
            return true;
        }
        if let Some(words) = (handle.0).read_text() {
            if is_vim_paste {
                self.vim.feed_words(&words, words.ends_with('\n'));
            } else if is_emacs_y {
                self.emacs.feed_words(&words);
            } else if let Mode::Input(input) = &mut self.mode {
                // `C-v` is the plain field's yank. Filling its kill string
                // here makes one key paste words copied outside PEARL, the
                // same bargain vim's `p` and emacs's `C-y` already have.
                input.killed = words;
            }
        }
        false
    }

    /// Mirror a yank the editor just made out to the shared clipboard, so an
    /// internal `yy`/`C-w` and an external copy land in one pool. Only a value
    /// that changed is written: most keys leave the register alone, and a
    /// rewrite would overwrite whatever the human copied outside PEARL.
    fn mirror_yank_to_clipboard(&mut self, style: Keys) {
        let Some(handle) = self.clipboard.clone() else {
            return;
        };
        let current = match style {
            Keys::Plain => match &self.mode {
                Mode::Input(input) => Some(input.killed.clone()),
                _ => None,
            },
            Keys::Emacs => {
                let killed = self.emacs.killed();
                (!killed.is_empty()).then(|| killed.to_string())
            }
            Keys::Vim => self
                .vim
                .registers()
                .get(&'"')
                .and_then(pearl_vim::Register::text)
                .map(str::to_string),
        };
        let Some(words) = current.filter(|w| !w.is_empty()) else {
            return;
        };
        // Remembering the value alone is not enough: someone outside PEARL
        // may have replaced it since. Check the clipboard still holds these
        // words before treating a repeated yank as already mirrored.
        let still_shared = (handle.0).read_text().is_some_and(|on| {
            on.trim_end_matches(['\n', '\r']) == words.trim_end_matches(['\n', '\r'])
        });
        if self.last_mirrored_yank.as_deref() == Some(words.as_str()) && still_shared {
            return;
        }
        if (handle.0).write_text(&words) {
            self.last_mirrored_yank = Some(words);
        }
    }

    /// Take the last picture back off a focused draft on the human's key.
    /// The last is the one just attached, so a mistaken attach is undone
    /// without a picture picker; repeated keys peel the rest in reverse. Only
    /// the picture goes -- the words stay, and nothing has reached the row,
    /// so no scratch file has been written to clean up (ADR 109).
    pub fn drop_picture(&mut self) {
        if !matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from("no draft open: press s on the row first"));
            return;
        }
        let Mode::Input(input) = &mut self.mode else {
            unreachable!()
        };
        let said = match input.pictures.pop() {
            Some(_) => {
                let left = input.pictures.len();
                if left == 0 {
                    format!("removed 1 picture from this draft")
                } else {
                    format!("removed 1 picture from this draft ({left} left)")
                }
            }
            None => String::from("no picture on this draft to remove"),
        };
        self.notice = Some(said);
    }

    /// Take the picture whose label the human just chose. The labels are the
    /// order the pictures were staged in; after one goes, the rest close the
    /// gap so the number on the screen is always the number the next key
    /// means (ADR 113).
    fn take_numbered_picture(&mut self, number: usize) {
        self.picture_picker = false;
        let said = match &mut self.mode {
            Mode::Input(input) if number > 0 && number <= input.pictures.len() => {
                input.pictures.remove(number - 1);
                for (index, picture) in input.pictures.iter_mut().enumerate() {
                    picture.reference.label = (index + 1).to_string();
                }
                let left = input.pictures.len();
                format!("removed picture {number} from this draft ({left} left)")
            }
            Mode::Input(_) => format!("no picture {number} on this draft"),
            _ => String::from("no draft open: press s on the row first"),
        };
        self.notice = Some(said);
    }

    /// The single line of keys: the groups flattened in their own order.
    pub fn key_items(&self) -> Vec<String> {
        // A request in hand is a move half made: the row stops being the
        // queue's keyboard and becomes the hand's, because the one thing the
        // human needs to know is how to put it down again. It keeps the same
        // order as every other row -- the groups, then the table's order
        // within them -- so the hand's keys are read where the plain row
        // taught them, and the held row's name and aim stand in front.
        if let Some(title) = self.hand_title() {
            // A topic in the hand says so with the mark the list uses for
            // one, because `A` changed what the row means and a screen that
            // looked the same is a key with no answer.
            let mark = match self.hand_form() {
                Some(Form::Topic) => "✚ ",
                _ => "",
            };
            // The held row's words are the human's, and can be a paragraph:
            // the row names them in a fixed span so the keys that finish the
            // move are never pushed off the screen.
            // The held row and where it would land are one sentence, so they
            // are one field. `⋮` marks the start of another key; putting one
            // before the arrow made `→` read as something the human could
            // press.
            let held = format!("in hand: {mark}{}", short(&title, 20));
            let level = self.queue.level();
            // A topic with nothing in it has nothing to merge, and a topic
            // cannot stand inside a topic: the only level that is left is the
            // root, and the aim says so instead of naming a place `a` refuses.
            let empty_topic = self.hand.is_some_and(|id| {
                self.queue
                    .get(id)
                    .is_some_and(|n| n.form == Form::Topic && n.children.is_empty())
            });
            let host_topic =
                level.filter(|id| self.queue.get(*id).is_some_and(|n| n.form == Form::Topic));
            let aim = if host_topic.is_some() && empty_topic {
                format!("{held}, a topic is a root")
            } else {
                // Where it is going, in the words the prompt uses, because a
                // lift is a move half made and the half that is missing is the
                // place. A topic dropped on a topic is a merge rather than a
                // level, and the row says which of the two `a` will be.
                let where_to = match level {
                    Some(id) => {
                        let arrow = if self.hand_form() == Some(Form::Topic) {
                            "→ into"
                        } else {
                            "→ in"
                        };
                        format!("{arrow} \"{}\"", short(&self.title_of(id), 16))
                    }
                    None => String::from("→ at the root"),
                };
                format!("{held} {where_to}")
            };
            let mut items = vec![aim];
            items.extend(self.key_groups().into_iter().flat_map(|(_, items)| items));
            return items;
        }
        self.key_groups()
            .into_iter()
            .flat_map(|(_, items)| items)
            .collect()
    }

    /// Whether the held row can still be renamed: a task that is running or
    /// waiting for an answer is being written to, so its words are not the
    /// human's to change.
    fn hand_renameable(&self) -> bool {
        self.hand
            .and_then(|id| self.queue.get(id))
            .map(|n| {
                !matches!(
                    n.state,
                    pearl_core::NodeState::Running | pearl_core::NodeState::AwaitingInput
                )
            })
            .unwrap_or(false)
    }

    /// The model as the header names it. A candidate that names its own
    /// endpoint names its own house: the launch credential is not the house
    /// the request went to once the human has chosen somewhere else.
    fn model_label(&self) -> String {
        let c = self.settings.chosen();
        if !c.endpoint.is_empty() {
            return c.label();
        }
        match &self.provider {
            Some(house) => format!("{house}/{}", c.model),
            None => c.model,
        }
    }

    /// What the header says about discovery: the default rule and the paths
    /// the human put back into it. An exception nobody can see is an
    /// invisible widening of what the agent may read.
    pub fn scope_items(&self) -> Vec<String> {
        // The default needs no furniture: it is the exceptions that change
        // what the agent may find, and those are what a reader has to see.
        let n = self.scope.exceptions().len();
        if n == 0 {
            Vec::new()
        } else {
            vec![format!("scope+{n}")]
        }
    }

    pub fn settings_items(&self) -> Vec<String> {
        let effort = self.settings.effort().map(|e| e.as_str()).unwrap_or("auto");
        let model = self.model_label();
        // One spelling for every key on every row: alternate keys are joined
        // by `|`, inside the parentheses that mark a key hint. `/` stays a
        // path and a window name, `⋮` stays a field separator, so neither is
        // asked to say "press one of these".
        let mut items = vec![
            format!("{model} (m|M)"),
            match self.settings.stated_dialect() {
                // A dialect that was stated or learned is worth the width: it
                // is why the ladder is the length it is. It is a second word
                // in the same reading, not another key, so it takes a space.
                Some(d) => format!("{effort} {} (e|E)", d.as_str()),
                None => format!("{effort} (e|E)"),
            },
            // The climb, the ceiling it is measured against and the share it
            // folds at are one reading: `22k/128k` alone answers "how full"
            // and quietly says "plenty of room" when the page folds at three
            // eighths of that. The share rides on the ceiling rather than on
            // the fill, so a person who presses `w` sees which of the two
            // numbers moved.
            format!(
                "{} (w|W)",
                self.gauge
                    .fill_and_fold(self.settings.window(), self.settings.fold_at())
            ),
            format!("{}(\\)", self.settings.keys().as_str()),
        ];
        // The window's other readings come after the keys: `w` and `W` change
        // the window, and a hint beside a number it does not change is a lie
        // once that number moves.
        items.extend(self.gauge.beside(self.focused()));
        if let Some(mem) = &self.footprint {
            items.push(format!("mem {mem}"));
        }
        if let Some(balance) = self.balance_item_at(now_millis()) {
            items.push(balance);
        }
        if let Some(money) = self.money() {
            items.push(money);
        }
        items
    }

    /// The second status row: the last few minutes of spend, as money. A
    /// balance is a single state of the selected house and stays on the first
    /// row beside the other always-on readings; three windows are a table and
    /// get a row of their own only when at least one can be priced. Tokens
    /// belong to the total on the first row and are not said twice here.
    pub fn meter_items(&self) -> Vec<String> {
        self.spend_items_at(now_millis())
    }

    pub fn meter_line(&self) -> Option<String> {
        let items = self.meter_items();
        (!items.is_empty()).then(|| items.join(pearl_core::FIELD_SEP))
    }

    /// What this launch has cost so far, in the same spelling a task's row
    /// uses. `None` until something has been billed.
    pub fn money(&self) -> Option<String> {
        let total = self.gauge.cost();
        (!total.is_empty()).then(|| total.describe())
    }

    /// The action legend without the motions: what the hands do to the work.
    pub fn action_items(&self) -> Vec<String> {
        self.key_groups()
            .into_iter()
            .filter(|(name, _)| *name != "look")
            .flat_map(|(_, items)| items)
            .collect()
    }

    /// The ground row as whole items: where, under what, on which branch.
    pub fn place_items(&self) -> Vec<String> {
        self.place
            .as_deref()
            .unwrap_or("")
            .split("  ")
            .map(String::from)
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// The one-line spelling, used where there is no column budget to fit
    /// whole items. It follows the same grammar as the drawn rows: fields
    /// separated by `⋮ `, alternate keys inside parentheses joined by `|`.
    pub fn settings_line(&self) -> String {
        let sep = pearl_core::FIELD_SEP;
        let effort = self.settings.effort().map(|e| e.as_str()).unwrap_or("auto");
        let model = self.model_label();
        let mem = self.footprint.as_deref().unwrap_or("-");
        let balance = match self.balance_item_at(now_millis()) {
            Some(balance) => format!("{sep}{balance}"),
            None => String::new(),
        };
        let total = match self.money() {
            Some(money) => format!("{sep}{money}"),
            None => String::new(),
        };
        let mut beside = String::new();
        for part in self.gauge.beside(self.focused()) {
            beside = format!("{beside}{sep}{part}");
        }
        // The carry is written by the model the row is talking to, so the
        // window names one model and one price.
        format!(
            "{model} (m|M){sep}{effort} (e|E){sep}{} (w|W){sep}{}(\\){beside}{sep}mem {mem}{balance}{total}",
            self.gauge
                .fill_and_fold(self.settings.window(), self.settings.fold_at()),
            self.settings.keys().as_str()
        )
    }

    /// What moves each window, in the style the human chose. The queue's rule
    /// names the keys that move the cursor through the tree; the report's rule
    /// names the keys that move the window down the answer. The row stopped
    /// naming them for the same reason it stopped naming the knobs: a key
    /// printed on the window it moves is learned where the eye already is, and
    /// the row's width goes back to the operations that need it.
    /// How this style spells "up and down a list", for the first line of a
    /// screen that is a list. The arrows work in every style; a line that
    /// named only them would teach a hand the keys it does not use.
    pub fn list_motion(&self) -> &'static str {
        match self.settings.keys() {
            Keys::Plain => "⇧⇩",
            Keys::Vim => "j|k",
            Keys::Emacs => "C-n|C-p",
        }
    }

    /// How this style moves a screen that is one long document -- the files
    /// `f` lists and the request `v` shows. Both halves are here rather than
    /// in the caller, because the line beside them is one line: a header that
    /// named a key `scroll_read` ignores would send a hand after a key that
    /// closes the screen.
    ///
    /// The arrows and `PgUp`|`PgDn` answer in every style and are named only
    /// by the one that has nothing else, for the same reason the pane rules
    /// leave them out: a key written on the window it moves is learned where
    /// the eye already is, and a rule that lists what every hand can press
    /// buries what this hand presses.
    pub fn read_motion(&self) -> &'static str {
        match self.settings.keys() {
            Keys::Plain => "⇧⇩|PgUp|PgDn",
            Keys::Vim => "j|k|f|b",
            Keys::Emacs => "C-n|C-p|C-v|M-v",
        }
    }

    pub fn motion_hints(&self) -> (String, String) {
        match self.settings.keys() {
            Keys::Plain => (
                String::from("⇧⇩ task⋮ PgUp|PgDn screen⋮ Home|End ends⋮ ⇦⇨ level"),
                String::from("Alt+⇧⇩ line⋮ Alt+PgUp|PgDn screen⋮ Alt+Home|End ends"),
            ),
            Keys::Vim => (
                String::from("j|k task⋮ f|b screen⋮ C-d|C-u half⋮ gg|G ends⋮ h|l level"),
                String::from("M-j|M-k line⋮ M-f|M-b screen⋮ M-C-d|M-C-u half⋮ M-gg|M-G ends"),
            ),
            Keys::Emacs => {
                let (page_down, page_up) = self.emacs_page();
                let (oldest, newest) = self.emacs_ends();
                (
                    String::from("C-n|C-p task⋮ C-v|M-v screen⋮ M-/|M-\\ ends⋮ ^|⏎ level"),
                    // `C-l` is not named here: on a terminal that can send
                    // `C-M-v`, this hint is already the widest thing the rule
                    // has to hold, and one key more pushed the whole of it off
                    // an eighty-column screen. `?` keeps it with its sentence,
                    // and the rule's rule is whole or nothing.
                    format!("M-n|M-p line⋮ {page_down}|{page_up} screen⋮ {oldest}|{newest} ends"),
                )
            }
        }
    }

    /// The aside line: the side question and its answer, or its asking state.
    /// `None` when no aside is held. The caller settles the aside through
    /// `App::aside` once the model answers; the surface only shows it.
    pub fn aside_line(&self) -> Option<String> {
        let aside = self.aside.as_ref()?;
        Some(match &aside.answer {
            // A side question is asked with the same ground as a task, so its
            // answer may end with the moves' block -- and a side question has
            // no queue entry, no report and no keys, so there is nothing the
            // keys could take. The words are the whole of what can be shown;
            // the block would be a fence the human reads and cannot press.
            // The bill is the aside's only ledger entry: it entered no log, so
            // the line that shows the answer is the one place the money can be
            // read as money. Without it the total holds a charge with no story.
            Some(text) => match &aside.cost {
                Some(cost) => format!(
                    "btw: {} -- {} {}",
                    aside.question,
                    pearl_core::next::split(text).0,
                    cost.describe()
                ),
                None => format!(
                    "btw: {} -- {}",
                    aside.question,
                    pearl_core::next::split(text).0
                ),
            },
            // The count is the proof the surface is still turning: a line
            // that only says `asking` looks the same as one that froze.
            None => match aside.elapsed() {
                Some(elapsed) => {
                    format!("btw: {} (asking...) {}s", aside.question, elapsed.as_secs())
                }
                None => format!("btw: {} (asking...)", aside.question),
            },
        })
    }

    /// The two addresses the endpoint stage teaches, split where the human's
    /// part begins and ends: the scheme, the base to type, and the path the
    /// provider appends. `None` unless that stage is open.
    #[allow(clippy::type_complexity)]
    pub fn endpoint_examples(&self) -> Option<[(&'static str, &'static str, &'static str); 2]> {
        match &self.mode {
            Mode::Input(input) if matches!(&input.kind, InputKind::Endpoint(_)) => Some([
                ("https://", "openrouter.ai/api/v1", "/chat/completions"),
                ("http://", "localhost:11434/v1", "/chat/completions"),
            ]),
            _ => None,
        }
    }

    /// The footer prompt: what the human is typing, or what is in the hand.
    pub fn prompt_line(&self) -> String {
        let (label, body) = self.prompt_parts();
        format!("{label}{body}")
    }

    /// The prompt split where a narrow window may cut it: the label says which
    /// act is being typed and survives, and the body is what the human is
    /// typing and yields from the front.
    pub fn prompt_parts(&self) -> (String, String) {
        match &self.mode {
            Mode::Input(input) => {
                let body = input.draft.text().to_string();
                let mut label = match &input.kind {
                    // The level is the one thing a human cannot read off the
                    // words they are typing, so the line that asks for them
                    // names it. Read now rather than when the line opened: the
                    // same reading `place` will use, so the label cannot
                    // promise a level the row will not land on.
                    InputKind::Append => format!("append {}: ", self.level_said()),
                    InputKind::InsertNow => format!("insert first {}: ", self.level_said()),
                    InputKind::Topic => String::from("new topic: "),
                    InputKind::Steer(_) => String::from("steer: "),
                    InputKind::Answer(_) => String::from("answer: "),
                    InputKind::Nest(id) => {
                        let parent = self.queue.get(*id);
                        let title = parent
                            .as_ref()
                            .map(|n| n.title.clone())
                            .unwrap_or_else(|| String::from("this task"));
                        // Say what nesting does, not just where it goes: under
                        // a task the part runs first and the whole reads what
                        // it found; under a topic there is nothing to run
                        // first, the part simply joins the line of work.
                        let topic = parent
                            .map(|n| n.form == pearl_core::Form::Topic)
                            .unwrap_or(false);
                        if topic {
                            format!("part of \"{title}\": ")
                        } else {
                            format!("part of \"{title}\" (runs before it): ")
                        }
                    }
                    InputKind::Redirect(_) => String::from("rewrite: "),
                    InputKind::EditHand => String::from("in hand: "),
                    InputKind::Aside => String::from("btw: "),
                    InputKind::Config => String::from("set: "),
                    InputKind::Scope => String::from("scope: "),
                    InputKind::Endpoint(None) => {
                        String::from("new model: address (underlined part only) ")
                    }
                    InputKind::Endpoint(Some(n)) => {
                        format!("edit model {}: address (underlined part only) ", n + 1)
                    }
                    InputKind::ModelOf { row: None, .. } => String::from("new model: model id "),
                    InputKind::ModelOf { row: Some(n), .. } => {
                        format!("edit model {}: model id ", n + 1)
                    }
                };
                if !input.pictures.is_empty() {
                    // The keys travel with the count they act on: a picture
                    // the human can take back need not be memorised as a
                    // chord. Shown only while a picture is actually staged,
                    // so an ordinary draft keeps its clean prompt (ADR 109).
                    label.push_str(&format!(
                        "{} attached · C-M-i add · C-M-k drop · ",
                        input.pictures.len()
                    ));
                }
                (label, body)
            }
            Mode::Normal => {
                let sep = pearl_core::FIELD_SEP;
                let tail = self.tail_items().join(sep);
                (
                    String::new(),
                    format!("{}{sep}{tail}", self.key_items().join(sep)),
                )
            }
        }
    }
}

/// The first `room` cells of a line, with `…` when there is more.
fn short(line: &str, room: usize) -> String {
    if line.chars().count() <= room {
        return line.to_string();
    }
    let mut out: String = line.chars().take(room.saturating_sub(1)).collect();
    out.push('…');
    out
}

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
/// look at it. Without this, `Shift+/` opened an aside instead of the help and
/// `Shift+G` started a `g` that was waiting for its second letter.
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

/// The moves' keys: `M-1`, `M-2`, `M-3` -- the same three digits that choose a
/// pane, wearing the modifier that says "about the answer" rather than "about
/// the screen". A digit with a control on it is a chord somewhere else.
fn move_key(key: KeyEvent) -> Option<usize> {
    if !meta(key.modifiers) || key.modifiers.contains(KeyModifiers::CONTROL) {
        return None;
    }
    match key.code {
        KeyCode::Char('1') => Some(1),
        KeyCode::Char('2') => Some(2),
        KeyCode::Char('3') => Some(3),
        _ => None,
    }
}

/// Whether a line already open is one a move can be appended to.
///
/// A line is one of two things: words for the model, or the answer to a
/// question the surface asked (`: e high` bills a knob, `s` to an endpoint row
/// bills an address). A move is the first kind, so it goes in a line the model
/// will read and not in one that is filling in a field -- a sentence about what
/// to do next pasted into a model id is an answer to nothing.
fn takes_a_move(kind: &InputKind) -> bool {
    matches!(
        kind,
        InputKind::Append
            | InputKind::InsertNow
            | InputKind::Topic
            | InputKind::Steer(_)
            | InputKind::Answer(_)
            | InputKind::Nest(_)
            | InputKind::Redirect(_)
            | InputKind::Aside
    )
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
    Request {
        title: title.into(),
        form: Form::Steering,
        target: Some(target),
    }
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
            QueueError::NothingToPutBack => {
                String::from("no row has been moved since the last one stayed")
            }
            QueueError::TooManyImages => String::from("a row carries at most four pictures"),
            QueueError::ImageBytes => {
                String::from("a row carries at most ten megabytes of pictures")
            }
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
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn speak(key: &Key) -> String {
    let mut said = String::new();
    if key.ctrl {
        said.push_str("C-");
    }
    if key.alt {
        said.push_str("M-");
    }
    if key.shift && !matches!(key.code, Code::Char(_)) {
        said.push_str("S-");
    }
    said.push_str(&match key.code {
        Code::Char(character) => character.to_string(),
        Code::Backspace => String::from("⌫"),
        Code::Delete => String::from("Del"),
        Code::Left => String::from("⇦"),
        Code::Right => String::from("⇨"),
        Code::Up => String::from("⇧"),
        Code::Down => String::from("⇩"),
        Code::Home => String::from("Home"),
        Code::End => String::from("End"),
        Code::Enter => String::from("⏎"),
        Code::Tab => String::from("Tab"),
        Code::Escape => String::from("␛"),
        // A key `pearl-text` has not named yet: it draws as the same question
        // mark `Code::Other` does, because a binding it cannot spell is a
        // binding the help screen cannot promise either.
        _ => String::from("?"),
    });
    said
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
    // Shift is kept for the keys whose identity it changes -- `⇧⏎` is a
    // different keystroke from `⏎`, `⇧Tab` from `Tab`. For a character it is
    // already in the character: a terminal sends `M->` as `>` wearing Shift,
    // and asking the table to know that would make every shifted letter its
    // own entry.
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
