//! Stories for the three keyboards.
//!
//! A style owns motion; the product's actions keep their letters. Each style
//! has to be the real thing -- a vim user's C-d and an emacs user's C-v are not
//! decorations -- and none of them may need a key a laptop does not have.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{Queue};
use pearl_settings::{Keys};
use pearl_tui::{App, Panes, screen};
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn chord(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, mods)
}

fn ctrl(c: char) -> KeyEvent {
    chord(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn alt(code: KeyCode) -> KeyEvent {
    chord(code, KeyModifiers::ALT)
}

/// An app whose focused task has a long answer, so scrolling has something to
/// hold back: a pane with two lines in it cannot scroll, and a story that
/// pretends otherwise tests nothing.
fn reading_app(style: Keys) -> App {
    let queue = Queue::new();
    let (id, _) = queue.append("a long answer");
    queue.start(id).unwrap();
    queue
        .complete(
            id,
            (0..200).map(|i| format!("line {i}\n")).collect::<String>(),
        )
        .unwrap();
    let settings = pearl_settings::Settings::new("m");
    settings.apply(&format!("keys {}", style.as_str())).unwrap();
    App::new(queue).with_settings(settings)
}

/// The same app on a terminal that answered the enhanced-keyboard query, so
/// Shift survives beside Ctrl and Meta. The answer is a field the surface
/// sets once at startup, so a story that asks for the enhanced spelling has
/// to say the terminal gave it.
fn capable_app(style: Keys) -> App {
    let mut app = reading_app(style);
    app.keys_capable = true;
    app
}

fn app_with(tasks: usize, style: Keys) -> App {
    let queue = Queue::new();
    for i in 0..tasks {
        let _ = queue.append(format!("task {i}"));
    }
    let settings = pearl_settings::Settings::new("m");
    settings.apply(&format!("keys {}", style.as_str())).unwrap();
    App::new(queue).with_settings(settings)
}

fn focused(app: &App) -> String {
    app.queue
        .focus()
        .and_then(|id| app.queue.get(id))
        .map(|n| n.title)
        .unwrap_or_default()
}

/// The first numbered row the report shows, so a story can tell one line of
/// travel from a jump to the end of a two-hundred-line answer.
fn first_line(screen: &str) -> Option<usize> {
    screen
        .lines()
        .filter_map(|row| row.trim().strip_prefix("line "))
        .filter_map(|n| n.parse().ok())
        .next()
}

#[rstest]
fn given_any_style_when_the_motion_hints_are_read_then_each_window_has_its_own_keys() {
    for style in [Keys::Plain, Keys::Vim, Keys::Emacs] {
        let app = app_with(2, style);
        let (queue, report) = app.motion_hints();
        // Each rule is drawn on the window it moves, so the hint never has to
        // say which window: two lists that had to repeat their names cost the
        // row the width its operations needed.
        assert!(
            queue.contains("level"),
            "{style:?}: the queue rule names no level key: {queue}"
        );
        assert!(
            !report.contains("level"),
            "{style:?}: the report rule names level keys: {report}"
        );
        assert!(
            !queue.contains("report"),
            "{style:?}: the queue rule names the report: {queue}"
        );
        assert!(
            !queue.contains("pane cycle"),
            "{style:?}: a pane cycle implies a focus we do not have"
        );
        assert!(
            !queue.is_empty() && !report.is_empty(),
            "{style:?}: a window rule names nothing"
        );
    }
}

#[rstest]
fn given_a_key_from_authinfo_when_the_status_is_read_then_the_house_is_named_with_the_model() {
    let app = app_with(2, Keys::Plain).with_provider("deepseek");
    let screen = screen(&app, 120, 20);
    assert!(
        screen.contains("deepseek/m"),
        "the provider was not named: {screen}"
    );
}

#[rstest]
fn given_a_running_process_when_the_status_is_read_then_its_footprint_is_shown() {
    let mut app = app_with(2, Keys::Plain);
    app.footprint = Some(String::from("42M"));
    let screen = screen(&app, 130, 22);
    assert!(
        screen.contains("mem 42M"),
        "the footprint was not shown: {screen}"
    );
}

#[rstest]
fn given_a_task_that_cost_something_when_the_queue_is_read_then_its_bill_is_on_its_row() {
    let queue = Queue::new();
    let (id, _) = queue.append("work");
    queue.start(id).unwrap();
    queue.charge(id, pearl_cost::Cost::round(1234, 340, 2400));
    let app = App::new(queue);
    let screen = screen(&app, 110, 22);
    assert!(
        screen.contains("↑1.2k+0 ↓340 2.4s"),
        "the task's bill was not on its row:\n{screen}"
    );
}

#[rstest]
fn given_a_task_that_never_ran_when_the_queue_is_read_then_no_bill_is_claimed() {
    let queue = Queue::new();
    let _ = queue.append("work");
    let app = App::new(queue);
    let screen = screen(&app, 110, 22);
    assert!(
        !screen.contains("↑0"),
        "an unrun task claimed a zero cost:\n{screen}"
    );
}

#[rstest]
fn given_a_log_that_cost_something_when_the_status_is_read_then_the_total_is_there() {
    let gauge = pearl_gauge::Gauge::new();
    gauge.charge(pearl_cost::Cost::round(2000, 400, 3000));
    let app = App::new(Queue::new()).with_gauge(gauge);
    let screen = screen(&app, 130, 22);
    assert!(
        screen.contains("↑2.0k+0 ↓400 3.0s"),
        "the directory total was missing:\n{screen}"
    );
}

#[rstest]
fn given_a_task_of_two_rounds_when_its_report_is_read_then_each_round_is_costed() {
    let queue = Queue::new();
    let (id, _) = queue.append("work");
    queue.start(id).unwrap();
    queue.charge(id, pearl_cost::Cost::round(1000, 100, 500));
    queue.charge(id, pearl_cost::Cost::round(500, 50, 250));
    queue.complete(id, "the answer").unwrap();
    let app = App::new(queue);
    let screen = screen(&app, 110, 24);
    assert!(
        screen.contains("round 1"),
        "the rounds were not itemised:\n{screen}"
    );
    assert!(
        screen.contains("round 2"),
        "the second round was missing:\n{screen}"
    );
    assert!(
        screen.contains("the answer"),
        "the answer was pushed out by the bills"
    );
}

#[rstest]
fn given_a_task_of_two_rounds_when_its_report_is_read_then_each_round_names_its_work() {
    let queue = Queue::new();
    let (id, _) = queue.append("work");
    queue.start(id).unwrap();
    queue.charge(
        id,
        pearl_cost::Bill::doing(pearl_cost::Cost::round(1000, 100, 500), "read crates/x.rs"),
    );
    queue.charge(
        id,
        pearl_cost::Bill::doing(pearl_cost::Cost::round(500, 50, 250), "answer"),
    );
    queue.complete(id, "the answer").unwrap();
    let app = App::new(queue);
    let screen = screen(&app, 120, 24);
    // The work leads and the bill stands in one column at the right, whichever
    // note is beside it: a column of numbers that starts wherever the note
    // ended cannot be read down a list of rounds.
    for (round, note, cost) in [
        ("round 1", "read crates/x.rs", "↑1.0k+0 ↓100 0.5s"),
        ("round 2", "answer", "↑500+0 ↓50 0.2s"),
    ] {
        let row = screen
            .lines()
            .find(|l| l.contains(round))
            .unwrap_or_else(|| panic!("{round} is missing:\n{screen}"));
        assert!(
            row.contains(note),
            "{round} does not name its work: {row:?}"
        );
        assert!(
            row.trim_end().ends_with(cost),
            "{round} does not end with its bill: {row:?}"
        );
    }
}

#[rstest]
fn given_a_place_when_the_surface_is_read_then_the_ground_is_named() {
    let mut app = app_with(2, Keys::Plain);
    app.place = Some(String::from("~/proj  git:trunk*2  sandbox:workspace-write"));
    let screen = screen(&app, 120, 22);
    assert!(
        screen.contains("~/proj"),
        "the directory was not shown:\n{screen}"
    );
    assert!(
        screen.contains("git:trunk*2"),
        "the branch was not shown:\n{screen}"
    );
    assert!(
        screen.contains("sandbox:workspace-write"),
        "the sandbox was not shown:\n{screen}"
    );
}

// A launch that may reach the world says so on the header, beside the write
// boundary: a shell with a network can send what it read, and the one line a
// person reads before walking away is the one that has to carry the fact.
#[rstest]
fn given_a_launch_that_may_reach_the_network_when_the_header_is_read_then_it_says_net_on() {
    let mut app = app_with(2, Keys::Plain);
    app.place = Some(
        pearl_tools::place::Place::read(
            std::path::Path::new("."),
            pearl_sandbox::Policy::WorkspaceWrite,
            pearl_sandbox::Network::Any,
            false,
        )
        .describe(),
    );

    let screen = screen(&app, 150, 22);

    assert!(
        screen.contains("net:on"),
        "the header does not say this launch may reach the network:\n{screen}"
    );
    assert!(
        screen.contains("write:"),
        "the write boundary left the header with it:\n{screen}"
    );
}

#[rstest]
fn given_a_launch_that_may_not_when_the_header_is_read_then_it_says_nothing_about_the_network() {
    let mut app = app_with(2, Keys::Plain);
    app.place = Some(
        pearl_tools::place::Place::read(
            std::path::Path::new("."),
            pearl_sandbox::Policy::WorkspaceWrite,
            pearl_sandbox::Network::Loopback,
            false,
        )
        .describe(),
    );

    let screen = screen(&app, 150, 22);

    assert!(
        !screen.contains("net:"),
        "a launch nobody opened says it may reach the network:\n{screen}"
    );
}

#[rstest]
fn given_a_place_and_a_bill_when_the_header_is_read_then_both_are_on_the_first_line() {
    let queue = Queue::new();
    let (id, _) = queue.append("work");
    queue.start(id).unwrap();
    queue.charge(id, pearl_cost::Cost::round(2000, 400, 3000));
    let gauge = pearl_gauge::Gauge::new();
    gauge.charge(pearl_cost::Cost::round(2000, 400, 3000));
    let mut app = App::new(queue).with_gauge(gauge);
    app.place = Some(String::from("write:~/proj  git:trunk*2"));
    app.footprint = Some(String::from("16M"));
    let screen = screen(&app, 150, 22);
    let first = screen.lines().next().unwrap_or_default();
    assert!(
        first.contains("write:~/proj"),
        "the ground was not on the first line: {first}"
    );
    assert!(
        first.contains("↑2.0k"),
        "the bill was not on the first line: {first}"
    );
    assert!(
        first.contains(pearl_tui::wordmark()),
        "the name did not lead: {first}"
    );
}

/// The eight motions every style owes the human: a line, a page and the two
/// ends of each window, and the level in and out. A style that offers seven
/// of them is a style with a hole in it, and the hole is always the same one
/// -- the far end of the report, which nobody remembers to bind.

#[rstest]
fn given_emacs_keys_when_the_legend_is_read_then_it_names_only_keys_the_terminal_can_send() {
    let legacy = reading_app(Keys::Emacs).motion_hints().1;
    assert!(
        legacy.contains("C-M-v|M-P"),
        "the fallback page is not named: {legacy}"
    );
    assert!(
        !legacy.contains("C-M-S-v"),
        "a terminal without the encoding was promised Shift: {legacy}"
    );
    let capable = capable_app(Keys::Emacs).motion_hints().1;
    assert!(
        capable.contains("C-M-v|C-M-S-v"),
        "a capable terminal lost its own page: {capable}"
    );
    assert!(
        !capable.contains("M-P"),
        "a capable terminal was also offered the fallback: {capable}"
    );
}

#[rstest]
fn given_emacs_keys_on_a_terminal_without_the_encoding_when_the_help_is_read_then_the_report_row_names_the_page_it_can_send()
 {
    let app = reading_app(Keys::Emacs);
    let row = app
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .find(|row| row.keys == "report")
        .expect("no report row in the help");
    assert!(
        row.en.contains("C-M-v|M-P"),
        "the help promised a key this terminal cannot send: {}",
        row.en
    );
}

#[rstest]
#[case(Keys::Emacs, true)]
#[case(Keys::Emacs, false)]
fn given_a_look_when_the_help_is_read_then_every_row_names_a_key(
    #[case] style: Keys,
    #[case] capable: bool,
) {
    // The help is a table of keys: what the terminal can send was never a key,
    // and a row about it reads like a binding that can be pressed.
    let mut app = reading_app(style);
    app.keys_capable = capable;
    for (_, _, rows) in app.help_groups() {
        for row in rows {
            assert!(
                !row.keys.is_empty() && !row.keys.starts_with("this terminal"),
                "the help grew a row that is not a key: {:?} {:?}",
                row.keys,
                row.en
            );
        }
    }
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_style_when_its_legend_is_read_then_it_names_the_ends_of_both_windows(
    #[case] style: Keys,
) {
    let app = app_with(2, style);
    let (q, r) = app.motion_hints();
    // The ends are the pair that crosses the window, and each rule names its
    // own: the queue's last task / first task, the report's oldest / newest.
    let (queue, report) = match style {
        Keys::Plain => ("Home|End ends", "Alt+Home|End ends"),
        Keys::Vim => ("gg|G ends", "M-gg|M-G ends"),
        Keys::Emacs => ("M-/|M-\\ ends", "M-<|M-> ends"),
    };
    assert!(
        q.contains(queue),
        "{style:?} queue legend does not name its ends: {q}"
    );
    assert!(
        r.contains(report),
        "{style:?} report legend does not name its ends: {r}"
    );
}

/// The key screen, whole. Every row is a sentence, so the screen is taller
/// than a terminal and a story about what it teaches has to read all of it.
fn help_text(app: &mut App) -> String {
    app.handle_key(key(KeyCode::Char('?')));
    let mut all = String::new();
    let mut last = usize::MAX;
    while app.help_at != last {
        last = app.help_at;
        all.push_str(&screen(app, 140, 45));
        app.handle_key(key(KeyCode::PageDown));
    }
    all.push_str(&screen(app, 140, 45));
    all
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_keyboard_when_help_is_read_then_it_teaches_that_keyboards_motions_and_no_other(
    #[case] style: Keys,
) {
    let mut app = app_with(2, style);
    let help = help_text(&mut app);
    let (own, another) = match style {
        Keys::Plain => ("⇧⇩ one task", "j|k one task"),
        Keys::Vim => ("j|k one task", "C-n|C-p one task"),
        Keys::Emacs => ("C-n|C-p one task", "j|k one task"),
    };
    assert!(
        help.contains(own),
        "{style:?} help does not teach its own queue motion"
    );
    assert!(
        !help.contains(another),
        "{style:?} help teaches another keyboard's motion"
    );
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_keyboard_when_the_queue_rule_is_read_then_it_shows_that_keyboards_motions(
    #[case] style: Keys,
) {
    let app = app_with(2, style);
    let frame = screen(&app, 200, 12);
    let rule = frame
        .lines()
        .find(|l| l.contains(" queue "))
        .unwrap_or_default()
        .to_string();
    let (own, another) = match style {
        Keys::Plain => ("⇧⇩ task", "j|k task"),
        Keys::Vim => ("j|k task", "⇧⇩ task"),
        Keys::Emacs => ("C-n|C-p task", "j|k task"),
    };
    assert!(
        rule.contains(own),
        "{style:?} queue rule does not show its own motions: {rule}"
    );
    assert!(
        !rule.contains(another),
        "{style:?} queue rule shows another keyboard's motions: {rule}"
    );
    // And the row has stopped paying for them: what moves a window is written
    // on the window, so the row's width is the queue's own verbs.
    let row = frame.lines().last().unwrap_or_default().to_string();
    assert!(
        !row.contains("queue "),
        "{style:?} row still names the queue's motions: {row}"
    );
    assert!(
        !rule.contains("panes"),
        "{style:?} queue rule still carries the panes keys: {rule}"
    );
    assert!(
        row.contains("1|2|3 panes"),
        "{style:?} row does not name the panes keys: {row}"
    );
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_keyboard_when_help_is_read_then_the_key_that_enters_a_task_is_named(
    #[case] style: Keys,
) {
    // Enter walks in from every keyboard -- emacs has no other in-key -- so
    // every keyboard has to print it, and the hand line overrides it only
    // while a request is held.
    let mut app = app_with(2, style);
    let help = help_text(&mut app);
    assert!(
        help.contains("in a level: the words go inside the row"),
        "{style:?} help does not say how to go into a task"
    );
}

#[rstest]
fn given_emacs_keys_when_help_is_read_then_the_report_ends_are_two_keys_not_one_word() {
    // `M-</M->` is a key nobody can press: the slash that separates the pair
    // is the same slash that is part of `M-/` next door. The bar is not in
    // either name, so it is the one separator these keys can share.
    let mut app = app_with(2, Keys::Emacs);
    let help = help_text(&mut app);
    assert!(
        help.contains("M-<|M->"),
        "the report's ends print as one token:
{help}"
    );
    assert!(
        !help.contains("M-</M->"),
        "the ambiguous spelling came back:
{help}"
    );
    assert!(
        help.contains("M-/|M-\\"),
        "the queue's ends print as one token:
{help}"
    );
}

// A terminal that speaks the kitty encoding names the key and the modifiers
// apart, so Shift arrives as a bit rather than as the capital or the symbol it
// makes on a keyboard. Every arm below spells what the legacy encoding puts on
// the wire -- the capital, the question mark, the bracket -- because that is
// the spelling the help offers and the one a terminal without the encoding
// sends. The two spellings have to be one press before anything looks at it,
// or a key that is printed in the help is a key that cannot be pressed.

/// A screen that is a list names the motions in the style the human chose,
/// not the arrows alone: a first line that teaches keys the hand does not use
/// is a line about another keyboard.

/// The read screen follows the style like every other screen that scrolls:
/// an emacs hand has C-n and C-v here, not only j and k.

/// Under vim `f` is the queue's page key. The files key needs a spelling the
/// hand can actually press, and the key the hand presses is the key the row
/// and the help have to name.

#[rstest]
fn given_vim_keys_when_the_queue_is_drawn_then_the_row_names_capital_f() {
    let app = app_with(1, Keys::Vim);

    let drawn = screen(&app, 140, 20);
    assert!(
        drawn.contains("F files"),
        "the vim row did not name F:\n{drawn}"
    );
    assert!(
        !drawn
            .lines()
            .any(|line| line.trim_start().starts_with("f files")),
        "the vim row still offers the page key for files:\n{drawn}"
    );
}

// The usage report names the keys a hand never pressed, so it has to know every
// key the screen offers -- and the windows' motion keys live on rules written
// for a hand ("Alt+⇧⇩", "PgUp|PgDn", "gg"), not for the counter, which writes
// what the terminal sent ("M-⇧", "PgUp", "g"). A report that never told the two
// spellings apart would call a key nobody pressed one the row does not have.

/// The names `pearl --usage` would know this style offers.
fn offered(style: Keys, capable: bool) -> Vec<String> {
    pearl_tui::offered_keys(style, capable)
        .into_iter()
        .map(|(_, key)| key)
        .collect()
}

#[rstest]
fn given_the_plain_style_when_the_windows_keys_are_offered_then_they_are_named_as_the_counter_writes_them()
 {
    let keys = offered(Keys::Plain, false);
    for name in ["M-⇧", "M-⇩", "M-PgUp", "M-PgDn", "PgUp", "Home", "⇦", "⏎"] {
        assert!(
            keys.iter().any(|key| key == name),
            "`{name}` was not offered: {keys:?}"
        );
    }
}

#[rstest]
fn given_the_vim_style_when_the_windows_keys_are_offered_then_a_chord_is_offered_as_its_letter() {
    let keys = offered(Keys::Vim, false);
    assert!(
        keys.iter().any(|key| key == "g"),
        "the `gg` rule offered no `g`: {keys:?}"
    );
    assert!(
        !keys.iter().any(|key| key == "gg"),
        "a chord was offered as one key the counter can never write: {keys:?}"
    );
    assert!(
        keys.iter().any(|key| key == "C-M-d"),
        "the half page was offered in the vim spelling, not the counter's: {keys:?}"
    );
}

#[rstest]
fn given_the_emacs_style_when_the_terminal_sends_shift_with_control_then_the_shifted_page_is_offered()
 {
    let capable = offered(Keys::Emacs, true);
    for name in ["C-M-S-v", "C-M-<", "C-M->"] {
        assert!(
            capable.iter().any(|key| key == name),
            "`{name}` was not offered on a terminal that can send it: {capable:?}"
        );
    }
    let legacy = offered(Keys::Emacs, false);
    // The arrows are not on any rule's list and move every window anyway.
    for name in ["M-P", "M-<", "M->", "⇧", "⇩"] {
        assert!(
            legacy.iter().any(|key| key == name),
            "`{name}` was not offered on a terminal that cannot: {legacy:?}"
        );
    }
}

#[rstest]
fn given_the_row_when_its_keys_are_offered_then_each_one_carries_the_group_the_screen_prints() {
    let offered = pearl_tui::offered_keys(Keys::Plain, false);
    for (group, key) in [
        ("start", "a"),
        ("look", "1"),
        ("work", "Tab"),
        ("record", "y"),
        ("ask", "T"),
        ("set", "C-c"),
    ] {
        assert!(
            offered
                .iter()
                .any(|(seat, name)| *seat == group && name == key),
            "`{key}` was not offered in its own group `{group}`: {offered:?}"
        );
    }
}

#[rstest]
fn given_the_verbs_when_the_keys_are_offered_then_the_moves_are_offered_under_the_names_the_log_counts()
 {
    // `pearl --usage` reads the log, and the log counts `M-1`; the help screen
    // writes `Alt+1` for the same key. One table, both spellings, so a key can
    // never be offered in one and missing from the other.
    let offered = pearl_tui::offered_keys(pearl_settings::Keys::Plain, true);
    for name in ["M-1", "M-2", "M-3"] {
        assert!(
            offered
                .iter()
                .any(|(group, key)| *group == "work" && key == name),
            "{name} is not offered: {offered:?}"
        );
    }
}

#[rstest]
#[case::plain(Keys::Plain, "Alt+1|2|3")]
#[case::vim(Keys::Vim, "M-1|M-2|M-3")]
#[case::emacs(Keys::Emacs, "M-1|M-2|M-3")]
fn given_a_style_when_the_help_is_read_then_the_moves_row_is_spelled_the_way_that_hand_reads_meta(
    #[case] style: Keys,
    #[case] spelled: &str,
) {
    // The help and the report have to agree about a key, and the two editors
    // write meta as `M-` while a plain keyboard has no such key written on it.
    // One code all the same: what is pressed does not change with the spelling.
    let app = reading_app(style);
    let row = app
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .find(|row| row.keys == spelled)
        .unwrap_or_else(|| panic!("the help does not name {spelled}"));
    assert!(
        row.en.contains("line you send from"),
        "the row does not say where the move lands: {}",
        row.en
    );
    assert!(
        row.zh.contains("待发送"),
        "the row says nothing in Chinese: {}",
        row.zh
    );
}

#[rstest]
fn given_a_task_that_writes_an_answer_when_it_settles_then_the_cursor_stays_on_it() {
    // The moment an answer lands is the moment there is something to read, so
    // the cursor does not walk away from it. Work waiting below is reached by
    // a key, not by the queue deciding where the eye goes.
    let mut app = App::new(Queue::new());
    let (first, _) = app.queue.append("first");
    let _ = app.queue.append("second");
    app.queue.focus_on(first).unwrap();
    app.follow();
    app.queue.start(first).unwrap();
    app.follow();
    app.queue.complete(first, "an answer").unwrap();
    app.follow();
    assert_eq!(
        app.queue.focus(),
        Some(first),
        "the cursor left the answer it had just written"
    );
}

