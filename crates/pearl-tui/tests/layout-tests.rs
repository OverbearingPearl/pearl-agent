//! Stories for where the screen's space goes.
//!
//! Two panes in boxes spend four columns and four rows on furniture, and a
//! list that grows past its pane simply loses its tail -- including the task
//! the cursor is on. The space belongs to what the human is looking at.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{
    App, Aside, AsideState, Panes, cell_style, key, report_lines, report_offset, row_style, screen,
};
use rstest::rstest;

/// The rendered text without whitespace: a wide character takes two cells and
/// leaves the second blank, which is invisible but breaks every substring.
fn squash(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn app_with(tasks: usize) -> App {
    let queue = Queue::new();
    for i in 0..tasks {
        let _ = queue.append(format!("task number {i}"));
    }
    let mut app = App::new(queue);
    for _ in 1..tasks {
        app.handle_key(key(KeyCode::Char('j')));
    }
    app
}

/// A surface whose cursor sits on a topic with one part in it, and the topic.
fn topic_with_one_part() -> (App, pearl_core::NodeId) {
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    queue.add_child(topic, "lexer").unwrap();
    (App::new(queue), topic)
}

/// The row text inside the queue's rounded frame, with the frame's border
/// and its one cell of air removed. Stories about what a row says read here;
/// stories about the frame itself read the whole line.
fn in_queue(line: &str) -> &str {
    let line = line
        .strip_prefix(" │ ")
        .or_else(|| line.strip_prefix(" │"))
        .unwrap_or(line);
    line.trim_end()
        .strip_suffix('│')
        .unwrap_or(line.trim_end())
        .trim_end()
}

#[rstest]
fn given_emacs_keys_at_eighty_columns_when_the_frame_is_drawn_then_the_report_rule_still_names_its_keys()
 {
    // The rule keeps its hint whole or drops it whole, and the emacs report
    // hint is the widest there is: on a terminal that can send `C-M-S-v` it
    // needed eighty-three columns, so at the width a terminal really is the
    // keys that page the report were simply not drawn -- and a reader with no
    // paging keys has a window that appears not to move.
    let queue = Queue::new();
    queue.append("a task");
    let settings = pearl_core::Settings::new("m");
    settings.apply("keys emacs").unwrap();
    let mut app = App::new(queue).with_settings(settings);
    app.keys_capable = true;

    let (_, hint) = app.motion_hints();
    let frame = screen(&app, 80, 20);
    let rule = frame
        .lines()
        .find(|l| l.contains(" report ") && l.contains('─'))
        .unwrap_or_default()
        .trim_end()
        .to_string();
    assert!(
        rule.ends_with(&format!("{hint} ──")),
        "the report's rule dropped its keys at eighty columns: {rule}"
    );
    // What the rule could not hold is still in `?`, not lost: the rule is the
    // short list, the help is the whole one.
    let help = app
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .find(|row| row.keys == "report")
        .map(|row| row.en.clone())
        .unwrap_or_default();
    assert!(
        help.contains("C-l"),
        "the dropped key left the help too: {help}"
    );
}

#[rstest]
fn given_any_surface_when_it_is_drawn_then_only_the_queue_is_boxed() {
    let app = app_with(3);
    let screen = screen(&app, 60, 20);
    assert!(
        screen.contains("╭─ queue "),
        "the queue has no rounded frame:\n{screen}"
    );
    assert!(
        !screen.contains('┌'),
        "a square box is still on the screen:\n{screen}"
    );
    // The report stays unboxed so a pointer can select across its lines: no
    // vertical border follows the queue's bottom edge.
    let after = screen
        .lines()
        .skip_while(|line| !line.contains('╰'))
        .skip(1);
    assert!(
        after.into_iter().all(|line| !line.contains('│')),
        "the report is boxed too:\n{screen}"
    );
}

#[rstest]
fn given_more_tasks_than_rows_when_the_cursor_is_on_the_last_then_it_is_on_screen() {
    let app = app_with(40);
    let focused = app.queue.focus().and_then(|id| app.queue.get(id)).unwrap();
    let screen = screen(&app, 60, 20);
    assert!(
        screen.contains(&focused.title),
        "the focused task scrolled out of sight:\n{screen}"
    );
}

#[rstest]
fn given_more_tasks_than_rows_when_the_list_is_shown_then_it_says_how_many_there_are() {
    let app = app_with(40);
    let screen = screen(&app, 60, 20);
    assert!(
        screen.contains("40"),
        "the list hid how much work there is:\n{screen}"
    );
}

#[rstest]
fn given_a_long_answer_when_the_report_is_shown_then_it_starts_at_its_first_line() {
    // The answer is what the task was for. A window that opens on its last
    // line opens in the middle of the reading, and the rounds above are the
    // way there, not the thing to show first.
    let queue = Queue::new();
    let (id, _) = queue.append("a long answer");
    queue.start(id).unwrap();
    let body: String = (0..200).map(|i| format!("line {i}\n")).collect();
    queue.complete(id, body).unwrap();
    let app = App::new(queue);
    let screen = screen(&app, 60, 20);
    assert!(
        screen.contains("line 0"),
        "the answer did not start in front:\n{screen}"
    );
    assert!(
        !screen.contains("line 199"),
        "the window rested on the end of the answer:\n{screen}"
    );
}

#[rstest]
fn given_a_long_report_when_the_human_scrolls_back_then_earlier_lines_appear() {
    let queue = Queue::new();
    let (id, _) = queue.append("a long answer");
    queue.start(id).unwrap();
    let body: String = (0..200).map(|i| format!("line {i}\n")).collect();
    queue.complete(id, body).unwrap();
    let mut app = App::new(queue);
    for _ in 0..40 {
        app.scroll_report(-1);
    }
    let screen = screen(&app, 60, 20);
    assert!(
        !screen.contains("line 199"),
        "scrolling back did not move the report:\n{screen}"
    );
    assert!(
        screen.contains("line 1"),
        "the earlier lines never came into view:\n{screen}"
    );
}

#[rstest]
fn given_a_split_surface_when_the_report_is_expanded_then_it_gets_the_rows() {
    let mut app = app_with(40);
    let split = screen(&app, 60, 20);
    app.panes = Panes::Report;
    let full = screen(&app, 60, 20);
    let count = |s: &str| s.lines().filter(|l| l.contains("task number")).count();
    assert!(
        count(&full) < count(&split),
        "the report did not take the queue's rows"
    );
}

#[rstest]
fn given_a_split_surface_when_the_queue_is_expanded_then_more_tasks_are_visible() {
    let mut app = app_with(40);
    let split = screen(&app, 60, 20);
    app.panes = Panes::Queue;
    let full = screen(&app, 60, 20);
    let count = |s: &str| s.lines().filter(|l| l.contains("task number")).count();
    assert!(
        count(&full) > count(&split),
        "the queue did not take the report's rows"
    );
}

#[rstest]
fn given_a_split_surface_when_a_layout_key_is_pressed_then_that_window_is_taken() {
    let mut app = app_with(3);
    assert_eq!(app.panes, Panes::Split);
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.panes, Panes::Report);
    app.handle_key(key(KeyCode::Char('1')));
    assert_eq!(app.panes, Panes::Queue);
    app.handle_key(key(KeyCode::Char('3')));
    assert_eq!(app.panes, Panes::Split);
}

#[rstest]
fn given_the_keys_the_surface_answers_when_help_is_opened_then_each_is_named() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('?')));
    // Wide enough that a long sentence is not wrapped through the middle of
    // the key it names.
    let screen = whole_help(&mut app, 140, 40);
    for named in [
        "take this row's writes back",
        "⇧⇩ one task",
        "close whatever is open",
        "Alt+⇧⇩ one line",
        "name a setting directly",
        "beside the work",
        "split the focused task",
        "save these settings",
        "reasoning",
        "1|2|3",
    ] {
        assert!(
            screen.contains(named),
            "a key nobody can find is a key nobody presses: {named}"
        );
    }
}

#[rstest]
fn given_the_bottom_row_when_help_is_opened_then_every_action_on_it_has_a_row() {
    let app = app_with(2);
    let help: Vec<String> = app
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .flat_map(|row| row.keys.split('|').map(String::from).collect::<Vec<_>>())
        .collect();
    let mut actions = app.action_items();
    actions.extend(app.key_items().into_iter().filter(|i| i.starts_with('v')));
    actions.extend(app.tail_items());
    for item in actions {
        let keys = item.split_whitespace().next().unwrap_or_default();
        for token in keys.split('/') {
            // The way into help is the one key its own table cannot teach;
            // the header says how to leave, and this row says how to arrive.
            if token == "?" || token.is_empty() {
                continue;
            }
            assert!(
                help.iter().any(|k| k == token),
                "the row names {token} and help has no row for it: {help:?}"
            );
        }
    }
}

#[rstest]
fn given_a_very_long_task_in_hand_when_the_row_is_read_then_the_keys_are_still_there() {
    let mut app = app_with(1);
    let long = "a".repeat(200);
    app.queue.append(&long);
    let id = app.queue.view()[1].id;
    app.queue.focus_on(id).unwrap();
    app.handle_key(key(KeyCode::Char('t')));

    let row = app.key_items().join("⋮ ");
    let held = row.split(" → at the root").next().unwrap_or_default();
    assert!(
        held.chars().count() <= 33,
        "the held words were not cut: {held:?}"
    );
    assert!(
        held.ends_with('…'),
        "the cut does not say it is one: {held:?}"
    );
    assert!(
        row.contains("␛ put back"),
        "the keys were pushed off the row: {row}"
    );
    let screen = screen(&app, 120, 20);
    assert!(
        screen.contains("␛ put back"),
        "the screen lost the keys: {screen:?}"
    );
}

#[rstest]
fn given_a_task_in_hand_when_the_row_is_read_then_the_aim_is_not_a_key_field() {
    // `⋮` separates keys on this row. Putting one before the arrow made `→`
    // read as a key the human could press, and spent a column on a separator
    // between two halves of one sentence. The held row and where it lands are
    // one field: no key begins with an arrow.
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('t')));

    let items = app.key_items();

    assert!(
        items[0].contains("in hand:") && items[0].contains("→ at the root"),
        "the held row and its aim were split into fields: {items:?}"
    );
    assert!(
        !items.iter().skip(1).any(|item| item.starts_with('→')),
        "the arrow was offered as a key: {items:?}"
    );
}

#[rstest]
fn given_an_empty_topic_in_hand_over_a_topic_when_the_row_is_read_then_the_rule_is_not_a_key_field()
{
    // The other reading of the aim says a topic is a root. It is the same
    // sentence continuing, so it belongs in the held row's field too.
    let mut app = app_with(0);
    let (empty, _) = app.queue.topic("empty").unwrap();
    let (host, _) = app.queue.topic("host").unwrap();
    app.queue.focus_on(empty).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(host).unwrap();

    let items = app.key_items();

    assert!(
        items[0].contains("in hand:") && items[0].contains("a topic is a root"),
        "the held row and its rule were split into fields: {items:?}"
    );
}

#[rstest]
fn given_a_task_in_hand_when_a_queue_key_arrives_then_nothing_happens_and_the_roads_are_named() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('t')));
    let before = app.queue.view().len();

    for pressed in ['z', '/', 's', 'n', 'c', 'T'] {
        app.handle_key(key(KeyCode::Char(pressed)));
        let notice = app.notice.clone().unwrap_or_default();
        assert!(
            notice.contains("a places it") && notice.contains("␛ puts it back"),
            "`{pressed}` was not refused with the three roads: {notice:?}"
        );
        assert!(
            !app.is_prompting(),
            "`{pressed}` opened a line while a task was in hand"
        );
    }
    assert_eq!(
        app.queue.view().len(),
        before,
        "a queue key changed the list"
    );
    assert!(app.hand.is_some(), "a queue key let the hand go");

    // The three roads still answer.
    app.handle_key(key(KeyCode::Char('a')));
    assert!(app.hand.is_none(), "a did not put the task down");
}

#[rstest]
fn given_a_task_in_hand_when_the_bottom_row_is_read_then_it_says_how_to_put_it_back() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('t')));
    // A move half made has its own keyboard: the row stops being the queue's
    // and says the three things that finish or undo the move.
    let row = app.key_items().join("⋮ ");
    assert!(
        row.contains("→ at the root"),
        "the row does not say where it goes: {row}"
    );
    assert!(
        row.contains("i first"),
        "the row does not say how to lead: {row}"
    );
    assert!(
        row.contains("␛ put back"),
        "the row does not say how to let it go: {row}"
    );
    assert!(
        !row.contains("a add"),
        "the queue's keys are still on the row: {row}"
    );
    assert!(
        !app.tail_items().join("⋮ ").contains("q quit"),
        "the row offers a quit it will refuse"
    );
    // What is held is a state, drawn above the row, not a key.
    assert_eq!(app.hand_title().as_deref(), Some("task number 0"));

    let screen = screen(&app, 120, 20);
    assert!(
        screen.contains("in hand: task number 0"),
        "the screen does not say what is held: {screen:?}"
    );
    assert!(
        screen.contains("→ at the root"),
        "the screen does not say where it goes"
    );
}

#[rstest]
fn given_a_key_the_row_has_no_room_for_when_help_is_read_then_it_is_taught_anyway() {
    // The row drops these on purpose: a knob's reading is in the header, and
    // the place keys are dead without a hand. Help is the list of every key, so
    // it is the one screen a human can read to find what the row never says.
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('?')));
    let help = whole_help(&mut app, 140, 45);
    for named in ["m|M", "e|E", "w|W", "\\", "v", "p|P"] {
        assert!(help.contains(named), "help does not teach {named}:\n{help}");
    }
    // And the knob keys are still beside their readings in the header, so the
    // two screens agree about which key changes which number.
    let header = screen(&app_with(2), 140, 12);
    for named in ["(m|M)", "(e|E)", "(w|W)", "(\\)"] {
        assert!(
            header.contains(named),
            "the header stopped naming {named}:\n{header}"
        );
    }
}

#[rstest]
fn given_any_width_when_the_action_row_is_read_then_help_and_quit_survive() {
    let app = app_with(2);
    for width in [30u16, 40, 60, 100, 140] {
        let screen = screen(&app, width, 20);
        assert!(
            screen.contains("? keys"),
            "at {width} there was no way to find the rest"
        );
        assert!(
            screen.contains("q quit"),
            "at {width} there was no way to leave"
        );
    }
}

#[rstest]
fn given_a_window_with_no_columns_when_the_row_is_drawn_then_the_surface_stays_up() {
    // A pty that has not been sized yet reports zero columns. The caret was
    // computed as `width - 1`, so the first frame panicked before drawing
    // anything; a window with nowhere to write is still a window to survive.
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('a')));
    let _ = screen(&app, 0, 12);
}

#[rstest]
fn given_a_narrow_window_when_a_row_is_read_then_it_drops_whole_items_and_says_so() {
    let mut app = app_with(2);
    app.footprint = Some(String::from("16M"));
    let screen = screen(&app, 46, 20);
    assert!(
        screen.contains('…'),
        "a shortened row claimed to be whole:\n{screen}"
    );
    assert!(
        !screen.contains("mem 1"),
        "half a reading was shown:\n{screen}"
    );
    assert!(
        !screen.contains("| ctx"),
        "a label without its value was shown:\n{screen}"
    );
}

#[rstest]
fn given_a_short_window_when_the_surface_is_drawn_then_the_answer_keeps_its_rows() {
    let queue = Queue::new();
    let (id, _) = queue.append("work");
    queue.start(id).unwrap();
    queue.complete(id, "the answer").unwrap();
    let mut app = App::new(queue);
    app.place = Some(String::from("~/proj  sandbox:workspace-write  git:main"));
    let screen = screen(&app, 50, 7);
    assert!(
        screen.contains("the answer"),
        "the furniture ate the answer:\n{screen}"
    );
}

#[rstest]
fn given_help_is_open_when_any_key_is_pressed_then_it_closes() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('?')));
    assert!(app.help);
    app.handle_key(key(KeyCode::Char('j')));
    assert!(!app.help, "help swallowed the next key as well");
}

#[rstest]
fn given_a_focused_task_when_a_part_is_nested_then_it_becomes_its_child() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
    let mut app = app_with(1);
    let parent = app.queue.focus().unwrap();
    app.handle_key(key(KeyCode::Char('n')));
    for c in "inspect the parser".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
    let node = app.queue.get(parent).unwrap();
    assert_eq!(
        node.children.len(),
        1,
        "nesting did nothing: {:?}",
        app.notice
    );
    assert_eq!(
        app.queue.next_queued(),
        Some(node.children[0]),
        "the part would never run"
    );
}

#[rstest]
fn given_a_narrow_queue_when_a_row_is_read_then_the_bill_stays_and_the_title_admits_the_cut() {
    let queue = Queue::new();
    let (id, _) = queue.append("fix the parser");
    queue.start(id).unwrap();
    queue.charge(id, pearl_core::Cost::round(1234, 340, 2400));
    let app = App::new(queue);
    let screen = screen(&app, 36, 12);
    let row = screen.lines().find(|l| l.contains('◉')).unwrap_or_default();
    // The bill is the reading; the title is the thing with a rest of it, and a
    // rest the human can ask for again is worth less than what the task cost.
    assert!(
        row.contains("↑1.2k"),
        "the bill was dropped from a narrow row: {row}"
    );
    assert!(
        row.contains('…'),
        "the title was cut without saying so: {row}"
    );
}

#[rstest]
fn given_a_narrowed_queue_when_the_topic_is_read_then_it_names_where_you_are() {
    let queue = Queue::new();
    let (parent, _) = queue.append("fix the parser");
    let _ = queue.add_child(parent, "read the grammar").unwrap();
    let _ = queue.add_child(parent, "write the test").unwrap();
    queue.narrow(parent).unwrap();
    let app = App::new(queue);
    let screen = screen(&app, 90, 20);
    let head = screen
        .lines()
        .find(|l| l.contains("queue "))
        .unwrap_or_default();
    assert!(
        head.contains("fix the parser"),
        "the topic did not say whose parts these are: {head}"
    );
    assert!(
        head.contains('2'),
        "the topic did not say how many parts: {head}"
    );
}

#[rstest]
fn given_a_narrowed_queue_when_the_level_key_is_pressed_then_it_comes_back_out() {
    let queue = Queue::new();
    let (parent, _) = queue.append("fix the parser");
    let _ = queue.add_child(parent, "read the grammar").unwrap();
    queue.narrow(parent).unwrap();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Left));
    assert!(
        app.queue.scope().is_none(),
        "the level key did not come back out"
    );
}

#[rstest]
fn given_a_plain_legend_when_it_is_read_then_it_offers_no_vim_letters() {
    let app = app_with(2);
    let (queue, report) = app.motion_hints();
    let legend = format!("{queue}  {report}");
    assert!(
        !legend.contains("j|k"),
        "vim keys in a plain legend: {legend}"
    );
    assert!(
        legend.contains("PgUp|PgDn"),
        "plain paging is not the page keys: {legend}"
    );
}

#[rstest]
fn given_one_key_row_when_it_is_read_then_every_action_is_named() {
    // Every action on one line, in the `·` the windows' rules use, so the two
    // places a key is met read the same way. The motions are gone from this
    // row -- they are on the windows -- and what is left needs this width.
    let app = app_with(2);
    let screen = screen(&app, 192, 12);
    let row = screen.lines().last().unwrap_or_default();
    for named in [
        "a add",
        "1|2|3 panes",
        "i first",
        "t take",
        "r rewrite",
        "s steer",
        "␠ pause",
        "c cancel",
        "z undo",
        "y copy",
        "/ btw",
        "T reason",
        "? keys",
        "q quit",
    ] {
        assert!(
            row.contains(named),
            "the row spent itself before {named}: {row}"
        );
    }
    for moved in ["queue ", "report ", "level "] {
        assert!(!row.contains(moved), "the row still names {moved}: {row}");
    }
}

#[rstest]
fn given_a_window_when_its_rule_is_read_then_its_own_keys_sit_at_the_rules_end() {
    // The keys that move a window are written on that window's own rule, so the
    // eye that found the window has already found them: what this is on the
    // left, what moves it on the right.
    let app = app_with(2);
    let frame = screen(&app, 200, 20);
    let (queue_hint, report_hint) = app.motion_hints();
    let rule = |name: &str| {
        frame
            .lines()
            .find(|l| l.contains(name) && l.contains('─'))
            .unwrap_or_default()
            .trim_end()
            .to_string()
    };
    let queue_rule = rule(" queue ");
    let report_rule = rule(" report ");
    // The hint is padded by a space at each end and closed by two characters of
    // rule, so it ends the line instead of running into the corner.
    assert!(
        queue_rule.ends_with(&format!("{queue_hint} ──╮")),
        "the queue's frame does not end at its keys: {queue_rule}"
    );
    assert!(
        report_rule.ends_with(&format!("{report_hint} ──")),
        "the report's rule does not end at its keys: {report_rule}"
    );
}

#[rstest]
fn given_a_window_when_its_rule_is_read_then_air_stands_between_the_keys_and_the_rule() {
    // The hint is not a continuation of the rule: a name, then rule, then two
    // cells of air, then the keys. One cell is not enough -- the rule's glyph
    // bleeds into the cell beside it -- and without the gap the last dash
    // reads as part of the first key.
    let app = app_with(2);
    let frame = screen(&app, 200, 20);
    for name in [" queue ", " report "] {
        let rule = frame
            .lines()
            .find(|l| l.contains(name) && l.contains('─'))
            .unwrap_or_default()
            .to_string();
        let prefix = if rule.contains("Alt+⇧⇩") {
            "Alt+⇧⇩"
        } else {
            "⇧⇩"
        };
        let bytes = rule.find(prefix).expect("the rule names no keys");
        let at: Vec<char> = rule[..bytes].chars().collect();
        let cell = |back: usize| at.get(at.len() - back).copied().unwrap_or_default();
        assert_eq!(cell(1), ' ', "the keys touch the rule: {rule}");
        assert_eq!(
            cell(2),
            ' ',
            "the gap is one cell, which the rule's glyph eats: {rule}"
        );
        assert_eq!(cell(3), '─', "the rule does not run up to the gap: {rule}");
    }
}

#[rstest]
fn given_a_window_when_its_rule_is_read_then_a_short_rule_opens_its_title() {
    // Both ends of a rule carry a dash group: one before the name, one after
    // the keys. A name that starts flush against the pane's edge reads as a
    // line the terminal cut short, the same way a hint running into the far
    // corner did. The stub is drawn dim like the rule it belongs to, so it
    // frames the name instead of competing with it.
    let app = app_with(2);
    let frame = screen(&app, 200, 20);
    for name in ["queue ", "report "] {
        let rule = frame
            .lines()
            .find(|l| l.contains(name) && l.contains('─'))
            .unwrap_or_default()
            .to_string();
        let expected = if name == "queue " {
            " ╭─ "
        } else {
            " ── "
        };
        assert!(
            rule.starts_with(expected),
            "the rule does not open with its dash group: {rule}"
        );
    }
}

#[rstest]
fn given_a_report_when_the_frame_is_read_then_its_body_keeps_one_column_of_air() {
    // The report's words and the bottom row's keys sit one column inside the
    // pane, the way the rule's name does. Text flush against the edge reads as
    // a page the terminal cropped; the margin says the pane has a left edge
    // that the words respect.
    let app = app_with(2);
    let frame = screen(&app, 100, 24);
    let body = frame
        .lines()
        .find(|l| l.contains("no report yet"))
        .unwrap_or_default()
        .to_string();
    assert!(
        body.starts_with(" no report yet"),
        "the report body hugs the left edge: {body:?}"
    );
    let row = frame.lines().last().unwrap_or_default().to_string();
    assert!(
        row.starts_with(" a add"),
        "the bottom row lost its margin: {row:?}"
    );
}

#[rstest]
fn given_a_notice_when_the_frame_is_read_then_it_keeps_one_column_of_air() {
    // The notice is the same kind of sentence as the report's words and the
    // bottom row's keys: a line the human reads at the edge of the pane. It
    // sits flush against the edge while everything around it is inset, so it
    // reads as a page the terminal cropped rather than a message on the pane.
    let mut app = app_with(2);
    app.notice = Some(String::from(
        "restored 1 task(s) from the last run; none of them run until you say so",
    ));
    let frame = screen(&app, 100, 24);
    let row = frame
        .lines()
        .find(|l| l.contains("restored 1 task(s)"))
        .unwrap_or_default()
        .to_string();
    assert!(
        row.starts_with(" restored"),
        "the notice hugs the left edge: {row:?}"
    );
}

#[rstest]
fn given_an_aside_when_the_frame_is_read_then_it_keeps_one_column_of_air() {
    // The aside shares the notice's row, so it keeps the notice's margin: a
    // page with two one-line messages, one inset and one not, reads as two
    // different surfaces laid over each other.
    let mut app = app_with(2);
    let mut aside = Aside::new("why does it borrow?");
    aside.answer = Some(String::from("because the loan ends with the round"));
    aside.state = AsideState::Answered;
    app.aside = Some(aside);
    let frame = screen(&app, 100, 24);
    let row = frame
        .lines()
        .find(|l| l.contains("because the loan ends"))
        .unwrap_or_default()
        .to_string();
    assert!(
        row.starts_with(" btw:"),
        "the aside hugs the left edge: {row:?}"
    );
}

#[rstest]
fn given_a_long_btw_question_on_a_narrow_screen_when_the_frame_is_read_then_the_answer_is_drawn() {
    // The question comes first in the line, but the answer is what the human
    // asked to see: at sixty columns a long question must yield, not push the
    // answer past the right edge where it is silently clipped.
    let mut app = app_with(2);
    let mut aside = Aside::new(
        "why does the borrow checker complain about this value being moved into the closure here",
    );
    aside.answer = Some(String::from("THE ANSWER"));
    aside.state = AsideState::Answered;
    app.aside = Some(aside);
    let frame = screen(&app, 60, 24);
    assert!(
        frame.contains("THE ANSWER"),
        "the answer was clipped off the narrow frame: {frame}"
    );
}

#[rstest]
fn given_a_full_surface_when_every_row_is_read_then_each_keeps_one_column_of_air() {
    // The left edge belongs to the surface, not to each line's author. The
    // queue's rows were the last text flush against it: their cursor sat in
    // column 0 while the rule above, the report below and the keys at the
    // bottom all began one cell in. A frame whose rows start at different
    // columns reads as several surfaces laid on top of each other.
    let mut app = app_with(2);
    app.notice = Some(String::from("restored 1 task(s) from the last run"));
    let frame = screen(&app, 100, 24);
    let rows: Vec<&str> = frame.lines().collect();

    let header = rows.first().copied().unwrap_or_default();
    let cursor = rows
        .iter()
        .find(|r| r.contains("task number"))
        .copied()
        .unwrap_or_default();
    let notice = rows
        .iter()
        .find(|r| r.contains("restored"))
        .copied()
        .unwrap_or_default();
    let keys = rows.last().copied().unwrap_or_default();

    for (name, row) in [
        ("header", header),
        ("queue row", cursor),
        ("notice", notice),
        ("keys", keys),
    ] {
        assert!(
            row.starts_with(' ') && !row.starts_with("  "),
            "{name} does not keep the surface's one column: {row:?}"
        );
    }
}

#[rstest]
fn given_the_arrows_when_the_row_and_the_rules_are_read_then_they_go_up_then_down_and_left_then_right()
 {
    // The pair is written the way an arrow cluster is printed -- up above
    // down, left beside right -- so a hand that knows the keys finds the glyph
    // where it already looks. The glyphs are also drawn without the bar the
    // named pairs need: a pair of glyphs is one sign, not two names.
    let app = app_with(2);
    let (queue_hint, report_hint) = app.motion_hints();
    let row = screen(&app, 200, 20)
        .lines()
        .last()
        .unwrap_or_default()
        .to_string();
    for legend in [&queue_hint, &report_hint, &row] {
        assert!(
            !legend.contains("⇧|⇩"),
            "the arrows are written up-then-down: {legend}"
        );
        assert!(
            !legend.contains("⇦|⇨"),
            "the level is written left-then-right: {legend}"
        );
    }
    assert!(
        queue_hint.contains("⇧⇩ task"),
        "the queue lost its up-then-down pair: {queue_hint}"
    );
    assert!(
        report_hint.contains("Alt+⇧⇩ line"),
        "the report lost its up-then-down pair: {report_hint}"
    );
    assert!(
        queue_hint.contains("⇦⇨ level"),
        "the level lost its left-then-right pair: {queue_hint}"
    );
}

#[rstest]
fn given_any_width_when_the_frame_is_read_then_the_header_and_the_row_start_one_column_in() {
    // Both rows of furniture sit inside the work rather than on the edge:
    // the same margin at the top and the bottom is what makes them a frame.
    let app = app_with(2);
    for width in [40u16, 80, 120, 200] {
        let frame = screen(&app, width, 12);
        let lines: Vec<&str> = frame.lines().collect();
        for line in [
            lines.first().copied().unwrap_or_default(),
            lines.last().copied().unwrap_or_default(),
        ] {
            assert!(
                line.starts_with(' '),
                "at {width} a row starts on the edge: {line:?}"
            );
            assert!(
                !line.starts_with("  "),
                "at {width} a row starts two columns in: {line:?}"
            );
        }
    }
}

#[rstest]
fn given_a_window_too_narrow_for_its_keys_when_the_rule_is_read_then_the_hint_is_dropped_whole() {
    // Half a hint is a key nobody presses, so a rule that cannot hold the
    // whole line keeps its name and lets help carry the keys.
    let app = app_with(2);
    let frame = screen(&app, 60, 20);
    let queue_rule = frame
        .lines()
        .find(|l| l.contains(" queue "))
        .unwrap_or_default()
        .to_string();
    assert!(
        queue_rule.contains(" queue "),
        "the rule lost the window's name:
{frame}"
    );
    assert!(
        !queue_rule.contains("task"),
        "the rule cut a hint in the middle instead of dropping it: {queue_rule}"
    );
}

#[rstest]
fn given_an_open_prompt_when_the_bottom_row_is_read_then_it_is_the_prompt_not_the_legend() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('a')));
    let screen = screen(&app, 70, 20);
    assert!(
        screen.contains("append "),
        "the legend ate the input:\n{screen}"
    );
    assert!(
        !screen.contains("? keys"),
        "the legend is still competing with the prompt"
    );
}

/// Every line the key screen can show, gathered by scrolling it. Help is
/// taller than a terminal now that each key carries its sentence, so a story
/// about what it names has to read all of it rather than the first page.
fn whole_help(app: &mut App, w: u16, h: u16) -> String {
    let mut all = String::new();
    let mut last = usize::MAX;
    while app.help_at != last {
        last = app.help_at;
        all.push_str(&screen(app, w, h));
        app.handle_key(key(KeyCode::PageDown));
    }
    all.push_str(&screen(app, w, h));
    all
}

#[rstest]
fn given_the_look_group_when_help_is_read_then_a_style_costs_three_lines_and_the_rest_three() {
    let app = app_with(2);
    let look = app
        .help_groups()
        .into_iter()
        .find(|(en, _, _)| *en == "look")
        .map(|(_, _, rows)| rows)
        .expect("help has no look group");
    // Three facts, three lines: the queue, the report, the level. A list per
    // motion kind said "page" twice and spent the screen on topics. Then the
    // keys the row cannot carry: the panes key moves the whole screen, so no
    // window's rule owns it; `d` opens the telemetry dashboard; `v` reads a
    // request in full; and `X` puts a git-ignored path back into discovery,
    // which is also not a row's act. The draft's keys are not here: they live
    // in the editor's own crate and its own help; `f`, `y` and `z` act on the
    // focused row and are in `record`.
    assert_eq!(
        look.len(),
        7,
        "the look group is {} lines, not seven",
        look.len()
    );
    assert!(
        !look[2].en.contains("1|2|3"),
        "the level line still carries the panes keys: {}",
        look[2].en
    );
    assert_eq!(
        look[3].keys, "1|2|3",
        "the panes keys are not the fourth look line"
    );
    assert_eq!(
        look[4].keys, "d",
        "the telemetry key is not the fifth look line"
    );
    assert_eq!(look[5].keys, "v", "the read key is not the sixth look line");
    assert_eq!(look[6].keys, "X", "the scope key is not the last look line");
}

#[rstest]
fn given_help_in_english_when_tab_is_pressed_then_the_screen_speaks_chinese() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('?')));
    let en = screen(&app, 100, 40);
    assert!(
        en.contains("Tab Eng|中"),
        "the header does not name the toggle:\n{en}"
    );
    app.handle_key(key(KeyCode::Tab));
    // A wide character occupies two cells and the buffer keeps the second
    // empty, so the rendered text reads with gaps; the words are what matter.
    let zh = squash(&screen(&app, 100, 60));
    assert!(app.help, "Tab closed the screen instead of translating it");
    assert!(zh.contains("按键"), "the header stayed English:\n{zh}");
    assert!(zh.contains("队列"), "the rows stayed English:\n{zh}");
    assert!(
        !zh.contains("add a task at the cursor"),
        "an English sentence survived the switch:\n{zh}"
    );
    app.handle_key(key(KeyCode::Tab));
    assert!(
        screen(&app, 100, 40).contains("add a task at the cursor"),
        "Tab did not translate back"
    );
}

#[rstest]
fn given_the_help_table_when_it_is_read_then_no_row_exists_in_one_language_only() {
    let app = app_with(2);
    let cjk = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    for (en, zh, rows) in app.help_groups() {
        assert!(
            !en.is_empty() && !zh.is_empty(),
            "a group has no name in one language"
        );
        assert!(cjk(zh), "the group {en} is not translated: {zh}");
        for row in rows {
            assert!(
                !row.en.is_empty() && !row.zh.is_empty(),
                "{} is not said in both languages",
                row.keys
            );
            // A Chinese row that is the English row with the letters left in
            // is a row nobody wrote; the reader is getting a caption, not an
            // explanation.
            assert!(cjk(&row.zh), "{} is not translated: {}", row.keys, row.zh);
            assert_ne!(row.en, row.zh, "{} says the same thing twice", row.keys);
        }
    }
}

#[rstest]
fn given_help_when_it_is_read_then_the_keys_are_grouped_in_the_rows_order() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('?')));
    let screen = whole_help(&mut app, 60, 40);
    for group in ["start", "look", "work", "record", "ask", "set"] {
        assert!(
            screen.contains(group),
            "help is an unlabelled pile: missing {group}"
        );
    }
    assert!(
        !screen.contains("readings"),
        "help repeats the header's readings on a second list:\n{screen}"
    );
    let row = app.key_items();
    let start = screen
        .find("add a task at the cursor")
        .unwrap_or(usize::MAX);
    let look = screen.find("⇧⇩ one task").unwrap_or(0);
    let work = screen.find("put a task at the front").unwrap_or(0);
    assert!(
        start < look && look < work,
        "help orders the keys differently from the row"
    );
    assert_eq!(row.first().map(String::as_str), Some("a add"));
}

#[rstest]
fn given_the_header_names_the_knobs_when_the_key_row_is_read_then_they_are_not_repeated() {
    let app = app_with(2);
    assert!(
        !app.key_items().iter().any(|i| i.contains("M/E/W")),
        "the row repeats what the header already says beside each reading"
    );
}

#[rstest]
fn given_a_window_too_short_for_help_when_it_is_opened_then_it_says_how_much_it_hides() {
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('?')));
    let screen = screen(&app, 46, 12);
    assert!(
        screen.contains("⇧⇩ more"),
        "help cut groups off silently:\n{screen}"
    );
    // And the rest is reachable: a screen that hides work it will not give
    // back is worse than one that never offered it.
    let rest = whole_help(&mut app, 46, 12);
    assert!(
        rest.contains("name a setting"),
        "the hidden groups cannot be scrolled to:\n{rest}"
    );
}

#[rstest]
fn given_the_help_screen_when_it_is_read_then_the_main_legends_tail_is_not_drawn_on_it() {
    // The help screen has a header that says a key closes it and a footer that
    // says which slice of the table is showing. `? keys  q quit` is the main
    // screen's tail, and carried here it is a third voice saying the second
    // one's sentence on a line the table needed.
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('?')));
    // Tall enough that the whole table is on screen: on a short window the
    // table scrolls and the tail is cut off, which would pass this story
    // without the line ever being absent.
    let drawn = screen(&app, 100, 60);
    assert!(
        drawn.contains("keys"),
        "the help screen did not open:\n{drawn}"
    );
    assert!(
        !drawn.contains("? keys  q quit"),
        "the main screen's legend is in help:\n{drawn}"
    );
}

#[rstest]
fn given_every_screen_when_it_is_drawn_then_no_cell_carries_a_colour_of_ours() {
    // PEARL runs in a terminal it cannot see the palette of. `Cyan` on a theme
    // whose background is cyan, a red that means "link" on another: a colour we
    // pick is a guess. Weight, dimness and reverse are not guesses -- the
    // terminal makes them from its own two colours -- so nothing drawn may name
    // one of its own.
    use crossterm::event::{KeyModifiers, MouseButton};
    use ratatui::style::Color;
    let queue = Queue::new();
    let (running, _) = queue.append("running");
    queue.start(running).unwrap();
    queue
        .notice(
            running,
            2,
            "sandbox: a write was refused (Operation not permitted)",
        )
        .unwrap();
    let (done, _) = queue.append("done");
    queue.start(done).unwrap();
    queue
        .complete(done, "# topic\n\ninline `code` and **strong**")
        .unwrap();
    let (failed, _) = queue.append("failed");
    queue.start(failed).unwrap();
    queue.fail(failed, "it broke").unwrap();
    let mut app = App::new(queue);
    for keyed in [
        KeyCode::Char('j'),
        KeyCode::Char('P'),
        KeyCode::Char('/'),
        KeyCode::Char('T'),
        KeyCode::Char('?'),
        KeyCode::Char('m'),
        KeyCode::Char('M'),
        KeyCode::Esc,
    ] {
        app.handle_key(key(keyed));
        for (fg, bg) in pearl_tui::cell_colours(&app, 100, 30) {
            assert_eq!(
                fg,
                Color::Reset,
                "something was painted {fg:?} after {keyed:?}"
            );
            assert_eq!(
                bg,
                Color::Reset,
                "something was painted {bg:?} after {keyed:?}"
            );
        }
    }
    let _ = (MouseButton::Left, KeyModifiers::NONE);
}

#[rstest]
fn given_words_about_the_files_a_task_touched_when_they_are_shown_then_the_screen_reads_them_under_files()
 {
    let mut app = app_with(1);
    app.read_text = Some(String::from("what this task touched\n\nsrc/lib.rs"));
    app.read = true;

    let text = screen(&app, 120, 20);

    assert!(text.contains("files"), "{text}");
    assert!(text.contains("src/lib.rs"), "{text}");
    assert!(
        !text.contains("op 0"),
        "the ledger's id is on the screen: {text}"
    );
}

/// Given a queue holding one task in `state`, focused.
fn row_of(state: &str) -> String {
    use pearl_core::Queue;
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    match state {
        "queued" => {}
        "held" => {
            q.hold(id, "").unwrap();
        }
        "running" => {
            q.start(id).unwrap();
        }
        "awaiting" => {
            q.start(id).unwrap();
            let _ = q.ask(id, "which file?");
        }
        "paused" => {
            q.start(id).unwrap();
            q.hold(id, "").unwrap();
        }
        "done" => {
            q.start(id).unwrap();
            q.complete(id, "done").unwrap();
        }
        "failed" => {
            q.start(id).unwrap();
            q.fail(id, "broke").unwrap();
        }
        other => panic!("{other} is not a state"),
    }
    pearl_tui::App::new(q).key_items().join("  ")
}

#[rstest]
#[case::queued("queued", &["t take", "r rewrite", "s steer", "␠ pause", "c cancel"], &["R retry", "c drop", "s answer"])]
#[case::held("held", &["t take", "r rewrite", "s steer", "␠ run", "c cancel"], &["␠ pause"])]
// A running row offers `t take` like every other row: a lift changes where a
// row stands and nothing else, so the row keeps working in the hand and `space`
// is still the only key that stops it.
#[case::running("running", &["t take", "r rewrite", "s steer", "␠ pause", "c cancel"], &["R retry", "c drop"])]
#[case::awaiting("awaiting", &["t take", "s answer", "r rewrite", "c cancel"], &["␠ pause", "R retry"])]
#[case::paused("paused", &["t take", "r rewrite", "s steer", "␠ run", "c cancel"], &["␠ pause"])]
#[case::done("done", &["t take", "R retry", "c drop"], &["r rewrite", "s steer", "␠ pause"])]
#[case::failed("failed", &["t take", "R retry", "c drop"], &["r rewrite", "s steer", "␠ pause"])]
fn given_a_task_in_a_state_when_the_row_is_read_then_it_names_only_what_that_state_takes(
    #[case] state: &str,
    #[case] offered: &[&str],
    #[case] withheld: &[&str],
) {
    // The row is the keyboard of the task in front of the cursor: a key the
    // queue would refuse is not offered, and a key that changes work is called
    // what it does here. One story per state, because a row that is right for
    // a queued task and wrong for a finished one is the defect this names.
    let row = row_of(state);
    for label in offered {
        assert!(row.contains(label), "a {state} task lost {label}: {row}");
    }
    for label in withheld {
        assert!(
            !row.contains(label),
            "a {state} task was offered {label}: {row}"
        );
    }
}

#[rstest]
fn given_a_finished_task_when_the_frame_is_drawn_then_the_last_line_offers_moving_retry_and_drop() {
    use pearl_core::Queue;
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    q.complete(id, "done").unwrap();
    let app = pearl_tui::App::new(q);

    // The row is built once and drawn once: this reads the drawn cells, so a
    // row that is right in `key_items` and missing from the frame is caught.
    let screen = screen(&app, 140, 12);
    let row = screen.lines().last().unwrap_or_default();
    assert!(
        row.contains("R retry"),
        "a finished row cannot be retried: {row}"
    );
    assert!(
        row.contains("c drop"),
        "a finished row cannot be dropped: {row}"
    );
    // A finished row can still be moved and dropped: the list is the human's
    // to rearrange. What it cannot take is words for work that is over.
    for gone in ["r rewrite", "s steer", "␠ pause"] {
        assert!(
            !row.contains(gone),
            "a finished row still offers {gone}: {row}"
        );
    }
}

#[rstest]
fn given_a_topic_nobody_has_touched_when_the_row_is_read_then_it_offers_to_take_it_apart() {
    // `c` is three readings of one key and the row names the one this row
    // takes. A topic with nothing in it is the case the row got wrong: it said
    // nothing at all, so the only key that takes a line apart was invisible.
    let (surface, topic) = topic_with_one_part();
    let row = surface.key_items().join("  ");
    assert!(
        row.contains("c dissolve"),
        "a queued topic lost the key that takes it apart: {row}"
    );
    // The line has not started, so there is nothing to stop and nothing to
    // drop: two words for one state would be two things to learn.
    for gone in ["c cancel", "c drop"] {
        assert!(
            !row.contains(gone),
            "a queued topic was offered {gone}: {row}"
        );
    }
    assert!(
        surface.queue.get(topic).is_some(),
        "reading the row took the topic apart"
    );
}

#[rstest]
fn given_a_topic_whose_part_has_started_when_the_row_is_read_then_it_offers_to_stop_the_line() {
    // A topic keeps `Queued` while its parts move, so the row has to ask what
    // the work inside is doing rather than what the place says: the table used
    // to answer `dissolve` here, and pressing `c` then refused.
    let (surface, topic) = topic_with_one_part();
    let part = surface.queue.view()[0].children[0];
    surface.queue.start(part).unwrap();

    let row = surface.key_items().join("  ");
    assert!(
        row.contains("c cancel"),
        "a line under way lost the key that stops it: {row}"
    );
    assert!(
        !row.contains("c dissolve"),
        "a line whose part has spoken is offered to be taken apart: {row}"
    );
    assert!(
        surface.queue.get(topic).is_some(),
        "reading the row stopped the line"
    );
}

#[rstest]
fn given_a_finished_topic_when_the_row_is_read_then_it_offers_to_take_the_line_off_the_list() {
    let (surface, topic) = topic_with_one_part();
    let part = surface.queue.view()[0].children[0];
    surface.queue.start(part).unwrap();
    surface.queue.complete(part, "done").unwrap();

    let row = surface.key_items().join("  ");
    assert!(
        row.contains("c drop"),
        "a finished topic cannot be taken off the list: {row}"
    );
    assert!(
        !row.contains("c cancel"),
        "a finished topic offers to stop work that is over: {row}"
    );
    assert!(
        surface.queue.get(topic).is_some(),
        "reading the row dropped the topic"
    );
}

#[rstest]
fn given_a_finished_topic_when_the_key_is_pressed_then_the_line_leaves_the_list() {
    // The key and the row are one answer, so this presses the key the row just
    // named. Before this, `c` went by the form alone: it took the topic apart,
    // which a line with a finished part refuses, so the row said `cancel` and
    // the key said "expected a topic whose parts have not run" -- over a topic
    // that could not be cleared at all.
    let (mut surface, topic) = topic_with_one_part();
    let part = surface.queue.view()[0].children[0];
    surface.queue.start(part).unwrap();
    surface.queue.complete(part, "done").unwrap();

    surface.handle_key(key(KeyCode::Char('c')));

    assert!(
        surface.queue.get(topic).is_none(),
        "the finished line is still on the list: {:?}",
        surface.notice
    );
    let frame = screen(&surface, 100, 16);
    assert!(
        !frame.contains("parser"),
        "the dropped line is still on the screen:\n{frame}"
    );
}

#[rstest]
fn given_a_topic_nobody_has_touched_when_the_key_is_pressed_then_its_parts_stand_where_it_stood() {
    // The reading that keeps the work wins where two would be taken: a topic
    // with nothing in it is both dissolvable and cancellable, and dissolving
    // leaves the parts on the list where cancelling would end them.
    let (mut surface, topic) = topic_with_one_part();

    surface.handle_key(key(KeyCode::Char('c')));

    assert!(
        surface.queue.get(topic).is_none(),
        "the topic is still there: {:?}",
        surface.notice
    );
    let titles: Vec<_> = surface
        .queue
        .view()
        .iter()
        .map(|n| n.title.clone())
        .collect();
    assert_eq!(
        titles,
        ["lexer"],
        "the part did not stand where the topic stood"
    );
}

#[rstest]
fn given_two_topics_at_the_root_when_the_queue_is_read_then_each_says_how_far_it_has_got() {
    let surface = App::new(Queue::new());
    let (parser, _) = surface.queue.topic("parser").unwrap();
    let (a, _) = surface.queue.add_child(parser, "lexer").unwrap();
    surface.queue.add_child(parser, "grammar").unwrap();
    surface.queue.start(a).unwrap();
    surface.queue.complete(a, "done").unwrap();

    let lines = pearl_tui::list_lines(&surface.queue, 80);

    let row = lines
        .iter()
        .find(|l| l.contains("◈ parser"))
        .unwrap_or_else(|| panic!("no topic row: {lines:?}"));
    // The count is a reading and readings stand at the right edge, so it is
    // no longer the word after the title -- it is the last thing on the row.
    assert!(
        row.trim_end().ends_with("1/2"),
        "no progress on the topic's row: {row:?}"
    );
}

#[rstest]
fn given_a_topic_whose_part_finished_when_the_list_is_read_then_the_topic_says_how_far_it_got() {
    let queue = pearl_core::Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    let (part, _) = queue.add_child(topic, "write the lexer").unwrap();
    let (idle, _) = queue.add_child(topic, "write the parser").unwrap();
    queue.start(part).unwrap();
    queue.complete(part, "done").unwrap();

    let app = App::new(queue);
    let screen = pearl_tui::screen(&app, 140, 20);

    // The topic is what the root level shows: the parts are inside it, and
    // the count is the only thing that tells the human how far it got.
    let row = screen
        .lines()
        .find(|l| l.contains("◈ parser"))
        .unwrap_or_else(|| panic!("no topic row:\n{screen}"));
    assert!(
        in_queue(row).ends_with("1/2"),
        "no count on the topic's row: {row:?}"
    );
    assert!(screen.contains("❯ ◈ parser"), "{screen}");
    let _ = idle;
}

#[rstest]
fn given_a_topic_whose_last_part_settled_when_the_list_is_read_then_the_topic_is_done() {
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    let (part, _) = queue.add_child(topic, "write the lexer").unwrap();
    queue.start(part).unwrap();
    queue.complete(part, "done").unwrap();

    let app = App::new(queue);
    let screen = screen(&app, 140, 20);

    let row = screen
        .lines()
        .find(|l| l.contains("◈ parser"))
        .unwrap_or_else(|| panic!("no topic row:\n{screen}"));
    // A topic has no state of its own, so it wears no badge: whether the line
    // closed is said by the count, which is all a place can be.
    assert!(
        !row.contains('✓') && in_queue(row).ends_with("1/1"),
        "the topic's row did not stay a place: {row:?}"
    );
}

#[rstest]
fn given_the_start_group_when_help_is_read_then_both_ways_into_a_line_of_work_are_named() {
    let queue = Queue::new();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('?')));
    let screen = screen(&app, 200, 60);

    // Help prints the keys column, not the row's short label: the sentence is
    // what names the job, and it must be the one the key does.
    let start = screen.find(" start").expect("no start group");
    let line = screen[start..].lines().nth(2).unwrap_or_default();
    let line = line.trim_start().trim_start_matches('│').trim_start();
    assert!(line.starts_with('A'), "`A` is missing from help: {line}");
    assert!(line.contains("name a new topic"), "{line}");
    assert!(line.contains("in your hand"), "{line}");
}

#[rstest]
fn given_a_topic_with_a_part_when_the_queue_is_read_then_the_part_steps_in_under_it() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    q.add_child(topic, "write the lexer").unwrap();

    let app = pearl_tui::App::new(q);
    let screen = screen(&app, 140, 12);
    let rows: Vec<&str> = screen.lines().collect();
    let top = rows
        .iter()
        .position(|r| r.contains("◈ parser"))
        .expect("no topic");
    let below = in_queue(rows[top + 1]);

    // The whole row steps in -- badge, mark and words -- so a part cannot read
    // as a sibling of the topic it belongs to.
    assert!(
        below.starts_with("  ")
            && below.contains("◌ ↳ write the lexer")
            && !below.starts_with("❯  ◌"),
        "the part is not marked as belonging to its topic: {below}"
    );
    assert!(
        top + 1 < rows.len() && rows[top + 2].contains('╰'),
        "the topic's parts did not come straight after it: {rows:?}"
    );
}

/// The hand's mark is one column for the whole list. A row is built as
/// `{cursor}{indent}{badge}`, so the mark a moving hand wears stands in column
/// 0 at every depth: an indent in front of it moved it one column right for
/// every topic over the row, and the eye looking for the hand had to hunt a
/// column that changed as it moved.
#[rstest]
fn given_a_cursor_at_every_depth_when_the_list_is_drawn_then_the_cursor_holds_column_0_at_every_depth()
 {
    let queue = Queue::new();
    let (outer, _) = queue.topic("parser").unwrap();
    let (middle, _) = queue.add_child(outer, "lexer").unwrap();
    let (inner, _) = queue.add_child(middle, "tokens").unwrap();
    queue.append("other");

    for (id, title) in [(outer, "parser"), (middle, "lexer"), (inner, "tokens")] {
        queue.focus_on(id).unwrap();
        let lines = pearl_tui::list_lines(&queue, 80);
        let row = lines
            .iter()
            .find(|line| line.contains(title))
            .unwrap_or_else(|| panic!("the row for {title} left the list: {lines:?}"));
        assert!(
            row.starts_with('❯'),
            "the hand is not in column 0 on `{title}`: {row:?}"
        );
        assert_eq!(
            row.matches('❯').count(),
            1,
            "two hands on one list: {row:?}"
        );
    }

    // The indent still does its work behind the mark: the part steps in under
    // its topic, and the part of a part one column further, so what moved out
    // of the indent is the hand's mark alone. A topic wears no badge now, so
    // the level is read from the first thing on the row -- the mark `◈` or the
    // step `↳` -- which is what the ear of the list draws at that column.
    queue.focus_on(inner).unwrap();
    let lines = pearl_tui::list_lines(&queue, 80);
    let indent = |title: &str| {
        let line = lines
            .iter()
            .find(|line| line.contains(title))
            .unwrap_or_else(|| panic!("no row for {title}: {lines:?}"));
        line.len() - line.trim_start().len()
    };
    assert_eq!(
        indent("lexer"),
        indent("parser") + 2,
        "the part did not step in one level: {lines:?}"
    );
    assert_eq!(
        indent("other"),
        indent("parser"),
        "the row beside the topic did not stay at its level: {lines:?}"
    );
}

/// Type a line as the human does: one key per character, then Return.
fn type_line(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
}

#[rstest]
fn given_a_cursor_on_a_topic_at_the_root_when_a_is_pressed_then_the_task_joins_the_topic() {
    // A topic is a row that holds work, so the cursor on one is the cursor
    // inside it: the words typed there are its parts, which is what the help
    // has always said the key does.
    let mut app = app_with(2);
    let (topic, _) = app.queue.topic("parser").unwrap();
    app.queue.add_child(topic, "the lexer").unwrap();
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('a')));
    type_line(&mut app, "the ast");

    let inside: Vec<String> = app
        .queue
        .get(topic)
        .unwrap()
        .children
        .iter()
        .filter_map(|id| app.queue.get(*id))
        .map(|n| n.title.clone())
        .collect();
    assert_eq!(
        inside,
        ["the lexer", "the ast"],
        "the words went beside the topic instead of into it"
    );
}

#[rstest]
fn given_a_cursor_on_a_topic_at_the_root_when_the_human_steps_out_and_appends_then_the_row_lands_at_the_root()
 {
    // The other half: the level beside the topic is the one the cursor cannot
    // say, so the key that says it is the one that reaches the root.
    let mut app = app_with(2);
    let (topic, _) = app.queue.topic("parser").unwrap();
    app.queue.add_child(topic, "the lexer").unwrap();
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('u')));
    app.handle_key(key(KeyCode::Char('a')));
    type_line(&mut app, "read the notes");

    let roots: Vec<String> = app
        .queue
        .view()
        .iter()
        .filter(|n| n.parent.is_none())
        .map(|n| n.title.clone())
        .collect();
    assert_eq!(
        roots.last().map(String::as_str),
        Some("read the notes"),
        "the row did not land at the end of the root: {roots:?}"
    );
    assert_eq!(
        app.queue.get(topic).unwrap().children.len(),
        1,
        "the row went inside the topic the cursor had stepped out of"
    );
}

#[rstest]
fn given_a_cursor_on_a_topic_at_the_root_when_i_is_pressed_then_the_task_is_its_first_part() {
    let mut app = app_with(0);
    let (topic, _) = app.queue.topic("parser").unwrap();
    app.queue.add_child(topic, "second").unwrap();
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('i')));
    type_line(&mut app, "first");

    // `i` and `a` are two ends of one place, and that place is the topic the
    // cursor names: first inside it, and last inside it.
    let inside: Vec<String> = app
        .queue
        .get(topic)
        .unwrap()
        .children
        .iter()
        .filter_map(|id| app.queue.get(*id))
        .map(|n| n.title.clone())
        .collect();
    assert_eq!(inside, ["first", "second"], "the task landed elsewhere");
    let roots: Vec<String> = app
        .queue
        .view()
        .iter()
        .filter(|n| n.parent.is_none())
        .map(|n| n.title.clone())
        .collect();
    assert_eq!(roots, ["parser"], "the topic left the root");
}

#[rstest]
fn given_a_cursor_on_a_part_drawn_at_the_root_when_a_is_pressed_then_the_task_lands_beside_it_inside_its_topic()
 {
    let mut app = app_with(0);
    app.queue.topic("parser").unwrap();
    let topic = app.queue.view()[0].id;
    app.queue.add_child(topic, "part").unwrap();
    let part = app.queue.get(topic).unwrap().children[0];
    // The root list draws a topic's parts under it, so the cursor can stand on
    // a row that belongs to a topic while the scope is still the root.
    app.queue.focus_on(part).unwrap();

    app.handle_key(key(KeyCode::Char('a')));
    type_line(&mut app, "next");

    let inside: Vec<String> = app
        .queue
        .get(topic)
        .unwrap()
        .children
        .iter()
        .map(|id| app.queue.get(*id).unwrap().title.clone())
        .collect();
    assert_eq!(
        inside,
        vec![String::from("part"), String::from("next")],
        "the task did not land beside the part it was typed on: {inside:?}"
    );
    assert!(
        app.queue
            .view()
            .iter()
            .filter(|n| n.parent.is_none())
            .all(|n| n.title != "next"),
        "the task fell out of the topic to the root's end"
    );
}

/// `A` starts a new line of work at the root, and the root's end is where it
/// lands from anywhere: a cursor on a part of a topic -- drawn under that topic
/// at the root -- is a place the human can press `A` from, and the new topic is
/// a root of its own, not a topic inside the one they were reading.
#[rstest]
fn given_a_cursor_on_a_part_of_a_topic_when_a_capital_a_is_pressed_then_the_new_topic_lands_at_the_root_s_end()
 {
    let mut app = app_with(0);
    let parser = app.queue.topic("parser").unwrap().0;
    let part = app.queue.add_child(parser, "part").unwrap().0;
    app.queue.topic("driver").unwrap();
    // The cursor stands on a row that belongs to a topic while the scope is
    // still the root, and another root follows that topic.
    app.queue.focus_on(part).unwrap();

    app.handle_key(key(KeyCode::Char('A')));
    assert!(app.is_prompting(), "A did not open a line");
    type_line(&mut app, "next");

    let roots: Vec<String> = app
        .queue
        .view()
        .iter()
        .filter(|n| n.parent.is_none())
        .map(|n| n.title.clone())
        .collect();
    assert_eq!(
        roots,
        vec![
            String::from("parser"),
            String::from("driver"),
            String::from("next")
        ],
        "the new topic did not land at the root's end: {roots:?}"
    );
    let next = app
        .queue
        .view()
        .iter()
        .find(|n| n.title == "next")
        .map(|n| n.id)
        .expect("the new topic is not a root");
    assert!(
        app.queue.get(next).unwrap().parent.is_none(),
        "the new topic went inside the topic the cursor was reading"
    );
    assert_eq!(
        app.queue.get(next).unwrap().form,
        pearl_core::Form::Topic,
        "A did not make a topic"
    );
    assert_eq!(
        app.queue.get(parser).unwrap().children.len(),
        1,
        "the new topic became a part of the topic under the cursor"
    );
}

/// The refusal names the two keys that do what the human meant: `t` lifts the
/// row out of the topic, and `A` on the lifted row makes it a topic of its own.
/// The sentence is the whole instruction -- a human who has to guess the way
/// out reads the refusal as a wall.
#[rstest]
fn given_a_part_of_a_topic_when_it_is_lifted_and_a_capital_a_arrives_then_it_is_a_root_topic() {
    let mut app = app_with(0);
    let topic = app.queue.topic("parser").unwrap().0;
    let part = app.queue.add_child(topic, "part").unwrap().0;
    app.queue.focus_on(part).unwrap();

    app.handle_key(key(KeyCode::Char('t')));
    app.handle_key(key(KeyCode::Char('A')));

    assert_eq!(
        app.queue.get(part).unwrap().form,
        pearl_core::Form::Topic,
        "the lifted row did not become a topic"
    );
    assert!(
        app.queue.get(part).unwrap().parent.is_none(),
        "the new topic is still inside the one it came out of"
    );
}

/// The hand reads the same row the typed keys read: put down on a part drawn at
/// the root, it rejoins that part's topic instead of falling to the root's end.
#[rstest]
fn given_a_task_in_hand_and_a_cursor_on_a_part_at_the_root_when_a_arrives_then_it_rejoins_the_topic()
 {
    let mut app = app_with(1);
    let topic = app.queue.topic("parser").unwrap().0;
    app.queue.add_child(topic, "part").unwrap();
    let part = app.queue.get(topic).unwrap().children[0];
    let lifted = app.queue.view()[0].id;

    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(part).unwrap();
    app.handle_key(key(KeyCode::Char('a')));

    assert!(app.hand.is_none(), "the hand was not put down");
    let inside: Vec<String> = app
        .queue
        .get(topic)
        .unwrap()
        .children
        .iter()
        .map(|id| app.queue.get(*id).unwrap().title.clone())
        .collect();
    assert_eq!(
        inside,
        vec![
            String::from("part"),
            app.queue.get(lifted).unwrap().title.clone()
        ],
        "the hand fell out of the topic the cursor was pointing into"
    );
}

/// A row lifted out of a topic keeps its hole where the hand found it: the hole
/// used to be drawn only inside the level the human had stepped into, so at the
/// root the row vanished and the way back had no place on the screen.
#[rstest]
fn given_a_part_lifted_while_looking_at_the_root_when_the_list_is_read_then_the_hole_is_under_its_topic()
 {
    let mut app = app_with(0);
    let topic = app.queue.topic("parser").unwrap().0;
    app.queue.add_child(topic, "lexer").unwrap();
    let part = app.queue.get(topic).unwrap().children[0];
    app.queue.focus_on(part).unwrap();

    app.handle_key(key(KeyCode::Char('t')));

    let frame = screen(&app, 90, 20);
    let lines: Vec<&str> = frame.lines().collect();
    let topic_at = lines
        .iter()
        .position(|l| l.contains("◈ parser") && l.contains('│'))
        .expect("the topic left the list");
    let hole_at = lines
        .iter()
        .position(|l| l.contains("(in hand)"))
        .unwrap_or(usize::MAX);
    assert_eq!(
        hole_at,
        topic_at + 1,
        "the hole is not where the row stood:\n{frame}"
    );
    assert!(
        lines[hole_at].contains("lexer"),
        "the hole does not carry the words it was taken with: {frame}"
    );
}

/// A topic taken in hand from the end of the list left its hole under the row
/// before it -- and that row was another topic, so the hole landed between
/// that topic and its first part, which reads as a part of that topic taken
/// out rather than a row taken from below it. The hole stands after the whole
/// subtree the row above it draws, because that is where the row was.
#[rstest]
fn given_the_last_topic_lifted_when_the_list_is_read_then_its_hole_is_after_the_row_before_it() {
    let mut app = app_with(0);
    app.queue.topic("writer").unwrap();
    let other = app.queue.view()[0].id;
    app.queue.add_child(other, "prose").unwrap();
    app.queue.add_child(other, "poetry").unwrap();
    let topic = app.queue.topic("parser").unwrap().0;
    app.queue.add_child(topic, "lexer").unwrap();
    app.queue.add_child(topic, "grammar").unwrap();
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('t')));
    assert!(app.hand.is_some(), "the lift did not happen");

    let frame = screen(&app, 90, 20);
    let lines: Vec<&str> = frame.lines().collect();
    let hole_at = lines
        .iter()
        .position(|l| l.contains("(in hand)"))
        .expect("the hole left the list");
    // The row before the lifted one is `writer`, and its parts are drawn under
    // it: the hole belongs after them, not between them and their topic.
    let last_part = lines
        .iter()
        .position(|l| l.contains("poetry"))
        .expect("the parts of the row before it left the list");
    assert!(
        hole_at > last_part,
        "the hole stands between the topic above it and that topic's parts:\n{frame}"
    );
    assert!(
        lines[hole_at].contains("parser"),
        "the hole does not carry the words it was taken with:\n{frame}"
    );
}

/// And the other half of the same rule: a root row lifted while the human looks
/// inside a topic has no row of its level on the screen, so no hole -- one at
/// the bottom of someone else's topic would say it came from there.
#[rstest]
fn given_a_root_row_lifted_when_the_human_looks_inside_a_topic_then_no_hole_is_drawn() {
    let mut app = app_with(1);
    let lifted = app.queue.view()[0].id;
    let topic = app.queue.topic("parser").unwrap().0;
    app.queue.add_child(topic, "lexer").unwrap();
    app.queue.focus_on(lifted).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    assert!(app.hand.is_some(), "the lift did not happen");

    app.queue.narrow(topic).unwrap();

    let frame = screen(&app, 90, 20);
    assert!(
        !frame.contains("(in hand)"),
        "a root row's hole was drawn inside another level:\n{frame}"
    );
}

#[rstest]
fn given_a_topic_when_n_is_pressed_then_it_says_the_topic_takes_work_with_a() {
    let mut app = app_with(0);
    app.queue.topic("parser").unwrap();
    let topic = app.queue.view()[0].id;
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('n')));

    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("press a on it"),
        "the refusal says nothing about where to go: {notice}"
    );
    assert!(!app.is_prompting(), "n opened a line on a topic");
}

#[rstest]
fn given_the_help_when_it_is_read_then_the_three_words_of_the_model_are_explained() {
    let mut app = app_with(1);
    app.handle_key(key(KeyCode::Char('?')));
    let text = whole_help(&mut app, 140, 40);

    assert!(text.contains("model"), "the card has no name: {text:?}");
    assert!(
        text.contains("a line of work that holds tasks and never runs"),
        "a topic is not explained"
    );
    assert!(
        text.contains("the row being moved"),
        "the hand is not explained"
    );
    assert!(text.contains("task"), "a task is not explained");
    assert!(
        text.contains("`⏎` steps into it")
            && text.contains("at the front of its parts")
            && text.contains("`A` starts a topic"),
        "the card does not say how work gets into a topic: {text:?}"
    );
}

#[rstest]
fn given_a_task_in_hand_when_the_cursor_moves_then_the_place_it_will_land_is_a_new_one() {
    // A place is chosen on screen. Refusing motion in the hand left the task
    // with exactly one destination: where it already stood.
    let mut app = app_with(3);
    let first = app.queue.view()[0].id;
    app.queue.focus_on(first).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    let before = app.queue.focus();

    app.handle_key(key(KeyCode::Down));
    let moved = app.queue.focus();
    assert_ne!(moved, before, "the cursor did not move with a task in hand");

    app.handle_key(key(KeyCode::Char('a')));
    assert!(app.hand.is_none(), "a did not place the task");
}

#[rstest]
fn given_a_task_in_hand_when_the_window_keys_arrive_then_queue_and_report_still_move() {
    // The row is the general group and it is what a lift rewrites. The two
    // rules are the queue's and the report's own, and a hand changes neither:
    // losing them would leave the human unable to look at where the task is
    // going.
    let mut app = app_with(4);
    app.queue.focus_on(app.queue.view()[0].id).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    let row = app.key_items().join("⋮ ");
    assert!(
        row.contains("→ at the root"),
        "the row is not the hand's: {row}"
    );

    let queue_before = app.queue.focus();
    app.handle_key(key(KeyCode::Down));
    assert_ne!(
        app.queue.focus(),
        queue_before,
        "the queue's own movement stopped"
    );

    // The report's keys are the report's: a refused key would say so, and a
    // motion answers before the hand's notice is written.
    app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::ALT));
    assert!(
        app.notice.is_none(),
        "the report's own movement was refused: {:?}",
        app.notice
    );
    assert!(app.hand.is_some(), "a window key put the task down");
}

#[rstest]
fn given_a_task_in_hand_when_r_arrives_then_the_line_opens_and_enter_still_drills() {
    // `⏎` is the queue's own level key -- go inside this task -- so the hand
    // renames with `r`, and neither key borrows the other's promise.
    let mut app = app_with(2);
    app.queue.focus_on(app.queue.view()[0].id).unwrap();
    app.handle_key(key(KeyCode::Char('t')));

    app.handle_key(key(KeyCode::Enter));
    assert!(
        !app.is_prompting(),
        "⏎ opened a line while a task was in hand"
    );
    assert!(app.hand.is_some(), "⏎ put the task down");

    app.handle_key(key(KeyCode::Char('r')));
    let line = app.prompt_line();
    assert!(
        line.starts_with("in hand:"),
        "r did not open the rename line: {line:?}"
    );
}

#[rstest]
fn given_a_task_in_hand_when_topic_is_pressed_then_the_row_says_it_is_one() {
    // `A` changes what the held row means. A screen that looks the same after
    // it is a key that did nothing.
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('t')));
    assert!(!app.key_items().join("⋮ ").contains('◈'));

    app.handle_key(key(KeyCode::Char('A')));

    assert_eq!(app.hand_form(), Some(pearl_core::Form::Topic));
    let row = app.key_items().join("⋮ ");
    assert!(row.contains("◈"), "the held topic is not marked: {row}");
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("is a topic now"),
        "nothing said what A did: {notice:?}"
    );
    // A lifted row has no cursor on it: the notice must not promise "here",
    // a place the screen is not pointing at.
    assert!(
        !notice.contains("here,"),
        "the notice promises a place it cannot keep: {notice:?}"
    );
    assert!(
        !row.contains("A topic"),
        "the row still offers a key that cannot act: {row}"
    );
    let screen = screen(&app, 120, 24);
    assert!(
        screen.contains("is a topic now"),
        "the news is not on the screen"
    );
}

#[rstest]
fn given_a_task_in_hand_when_the_row_is_read_then_escape_offers_to_put_it_back() {
    // A mis-pressed `t` must not cost a row: the hand's own key is the way
    // back, and it says so in the words the queue uses, not "drop".
    let mut app = app_with(2);
    app.handle_key(key(KeyCode::Char('t')));

    let row = app.key_items().join("⋮ ");
    assert!(
        row.contains("␛ put back"),
        "the row does not offer the way back: {row}"
    );
    assert!(
        !row.contains("drop"),
        "the row still offers a key that costs work: {row}"
    );
}

#[rstest]
fn given_a_lifted_row_when_the_list_is_read_then_its_place_is_marked() {
    // The row left the list but not the screen: the hole it will go back into
    // is drawn, dim, with the words it was taken with, in the place it stood.
    let mut app = app_with(3);
    let before: Vec<String> = app.queue.view().iter().map(|n| n.title.clone()).collect();
    let lifted = app.queue.view()[1].id;
    let title = app.queue.get(lifted).unwrap().title.clone();
    app.queue.focus_on(lifted).unwrap();
    app.handle_key(key(KeyCode::Char('t')));

    let screen = screen(&app, 80, 20);
    // The hint row under the list repeats the words in the hand, so it is not a
    // row of the list: the list is what stands between the queue's two borders.
    let rows: Vec<&str> = screen
        .lines()
        .skip_while(|line| !line.contains("╭─ queue"))
        .skip(1)
        .take_while(|line| !line.contains('╰'))
        .filter(|line| line.contains("task number") || line.contains("(in hand)"))
        .collect();
    assert_eq!(
        rows.len(),
        before.len(),
        "the list did not keep the hole:\n{screen}"
    );
    assert!(
        rows[1].contains(&title),
        "the hole is not where the row stood: {rows:?}"
    );
    assert!(
        rows[1].contains("(in hand)"),
        "the hole does not say where the row is: {rows:?}"
    );
    assert!(rows[0].contains(&before[0]), "order changed: {rows:?}");
}

/// A row at work ends with the same reading a finished row ends with, in the
/// same place and the same shape: the time it has taken so far. Nothing new
/// appears on the row while it runs.
#[test]
fn given_a_task_at_work_when_the_list_is_drawn_then_its_last_reading_is_the_time_so_far() {
    let app = App::new(Queue::new());
    let (id, _) = app.queue.append("read the files");
    app.queue.start(id).unwrap();
    app.queue.charge(
        id,
        pearl_core::Bill::doing(pearl_core::Cost::round(1200, 40, 0), "bash"),
    );
    {
        let tree = app.queue.get(id).unwrap();
        assert_eq!(tree.state, pearl_core::NodeState::Running);
    }
    // The clock is set back by hand so the story does not have to wait.
    app.queue.set_worked(id, std::time::Duration::from_secs(72));

    let screen = screen(&app, 120, 16);
    let row = screen
        .lines()
        .find(|l| l.contains("read the files"))
        .unwrap();

    assert!(
        in_queue(row).ends_with("1m12s"),
        "the row does not end with the time: {row}"
    );
    assert!(row.contains("↑1.2k"), "the bill left the row: {row}");
}

/// A bill that floats after the words is read as part of the sentence, and a
/// bill that touches the edge is read as the edge. It is a column: the same
/// distance in from the right on every row, whatever the title is doing.
#[rstest]
fn given_rows_of_different_lengths_when_the_list_is_drawn_then_their_bills_end_at_one_column() {
    let queue = Queue::new();
    let (long, _) = queue.append("read the files and say what the parser does");
    let (short, _) = queue.append("fix it");
    for id in [long, short] {
        queue.start(id).unwrap();
        queue.charge(
            id,
            pearl_core::Bill::doing(pearl_core::Cost::round(1200, 340, 2400), "bash"),
        );
        queue.complete(id, "done").unwrap();
    }

    let lines = pearl_tui::list_lines(&queue, 40);
    let rows: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("↑1.2k"))
        .map(|l| l)
        .collect();
    assert_eq!(rows.len(), 2, "a row lost its bill: {lines:?}");

    // One margin column at each end, the same frame the header keeps, so no
    // bill is a column further in than its neighbour.
    for row in &rows {
        assert_eq!(
            row.chars().count(),
            38,
            "the row stopped short of the margin: {row:?}"
        );
        assert!(
            row.trim_end().ends_with("↑1.2k+0 ↓340 2.4s"),
            "the bill is not at the right edge: {row:?}"
        );
    }
    // The short title is padded out rather than the bill pulled in.
    let short_row = rows
        .iter()
        .find(|l| l.contains("fix it"))
        .unwrap_or_else(|| panic!("no short row: {rows:?}"));
    assert!(
        short_row.contains("fix it    "),
        "the gap was not put between the words and the bill: {short_row:?}"
    );
}

// A terminal is dragged, not typed: a hand on the window's edge passes through
// every width on the way, so a row that only works at eighty columns works at
// none of them. One of them took the whole screen down -- a row four columns
// wide asked a title for the room left over, and the title said `…`, which is
// one column more than there was.
#[rstest]
fn given_a_window_dragged_narrow_when_the_list_is_drawn_then_no_width_overflows() {
    // The row that failed was a task that had been billed: its readings are the
    // widest thing after the title, and at four columns there is no room for
    // either.
    let queue = Queue::new();
    let (id, _) = queue.append("a title long enough to be cut everywhere");
    queue.start(id).unwrap();
    queue.charge(
        id,
        pearl_core::Bill::doing(pearl_core::Cost::round(84_600, 334, 2500), "bash ls"),
    );
    let app = App::new(queue);
    for width in 1..=40 {
        let drawn = screen(&app, width, 8);
        for row in drawn.lines() {
            assert!(
                row.chars().count() <= usize::from(width),
                "a row is {width} wide and its subject was {width} columns:\n{drawn}"
            );
        }
    }
}

#[rstest]
fn given_a_window_dragged_flat_when_the_list_is_drawn_then_no_height_overflows() {
    let app = app_with(3);
    for height in 1..=6 {
        let _ = screen(&app, 20, height);
    }
}

/// A topic is a root, and the hand obeys the same rule as `A`: put down on a
/// part of another topic, the topic would become a topic inside a topic, so the
/// row refuses and the hand keeps what it took.
#[rstest]
fn given_a_topic_in_hand_and_a_cursor_on_a_part_of_another_topic_when_a_arrives_then_it_is_refused_and_stays_in_hand()
 {
    let mut app = app_with(0);
    let parser = app.queue.topic("parser").unwrap().0;
    let part = app.queue.add_child(parser, "part").unwrap().0;
    let driver = app.queue.topic("driver").unwrap().0;
    app.queue.focus_on(driver).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    assert_eq!(app.hand, Some(driver), "the topic was not taken");
    app.queue.focus_on(part).unwrap();

    app.handle_key(key(KeyCode::Char('a')));

    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("a topic is a root"),
        "the refusal did not say why: {notice}"
    );
    assert_eq!(app.hand, Some(driver), "the refusal swallowed the hand");
    assert!(
        app.queue.get(driver).unwrap().parent.is_none(),
        "the topic went inside another topic"
    );
}

/// One row is the cursor, and it says so with the glyph it opens with and with
/// weight, not with a rule under it and not by swapping the terminal's two
/// colours across the row. A topic is not a heading over the list: it is a row
/// of it, drawn exactly as a task is drawn, and what says it is a topic is the
/// cross it opens with. Drawn heavy it was the same weight as the row the hand
/// stood on, and a slant made it the one row of the list carrying a mark the
/// hand could not account for. An underline belongs to the part of an example
/// the human types, and a line under the row the hand stood on read as a ruled
/// form rather than as a list.
#[rstest]
fn given_a_root_list_with_a_topic_when_it_is_drawn_then_the_cursor_row_is_heavy_and_the_topic_is_plain()
 {
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    let (part, _) = queue.add_child(topic, "lexer").unwrap();
    queue.append("other");
    queue.focus_on(part).unwrap();
    let app = App::new(queue);
    let screen = screen(&app, 80, 10);

    let underlined: Vec<u16> = (0..10)
        .filter(|row| {
            row_style(&app, 80, 10, *row)
                .1
                .contains(ratatui::style::Modifier::UNDERLINED)
        })
        .collect();
    assert!(
        underlined.is_empty(),
        "a row was ruled through: {underlined:?}\n{screen}"
    );
    let reversed: Vec<u16> = (0..10)
        .filter(|row| {
            row_style(&app, 80, 10, *row)
                .1
                .contains(ratatui::style::Modifier::REVERSED)
        })
        .collect();
    assert!(
        reversed.is_empty(),
        "the cursor's row swapped the terminal's colours: {reversed:?}\n{screen}"
    );
    let cursor_row = screen
        .lines()
        .position(|line| line.contains('❯'))
        .unwrap_or_else(|| panic!("the hand is not on the screen:\n{screen}"));
    let at = screen.lines().nth(cursor_row).unwrap_or_default();
    let x = at.chars().position(|c| c == '❯').unwrap_or(0) as u16;
    let weight = pearl_tui::cell_style(&app, 80, 10, (x, cursor_row as u16)).1;
    assert!(
        weight.contains(ratatui::style::Modifier::BOLD),
        "the cursor's row is not the heaviest thing in the pane: {weight:?}\n{screen}"
    );
    assert_eq!(
        screen.matches('❯').count(),
        1,
        "the screen says where the hand is more than once:\n{screen}"
    );
    let topic_row = screen
        .lines()
        .position(|line| line.contains("◈ parser"))
        .expect("the topic left the list");
    assert_ne!(topic_row, cursor_row, "the topic row is not the cursor");
    // The topic stands on its own row, drawn exactly as the task beside it is
    // drawn: no weight to compete with the cursor's, no slant of its own, and
    // no colour. The cross in front of it is what says it is a topic.
    let task_row = screen
        .lines()
        .position(|line| line.contains("other"))
        .expect("the plain task left the list");
    let topic_at = screen.lines().nth(topic_row).unwrap_or_default();
    let topic_x = topic_at.chars().position(|c| c == '◈').unwrap_or(0) as u16;
    let task_at = screen.lines().nth(task_row).unwrap_or_default();
    let task_x = task_at.chars().position(|c| c == '◌').unwrap_or(0) as u16;
    let (topic_fg, topic_style) = pearl_tui::cell_style(&app, 80, 10, (topic_x, topic_row as u16));
    let (task_fg, task_style) = pearl_tui::cell_style(&app, 80, 10, (task_x, task_row as u16));
    assert_eq!(
        topic_fg, task_fg,
        "the topic is painted and the task is not:\n{screen}"
    );
    assert_eq!(
        topic_style, task_style,
        "a topic row is drawn unlike the task row beside it: {topic_style:?} against {task_style:?}\n{screen}"
    );
    assert!(
        !topic_style.contains(ratatui::style::Modifier::BOLD),
        "a topic is drawn as heavy as the cursor's row: {topic_style:?}\n{screen}"
    );
}

/// A topic the hand stands on is the cursor's row and is drawn as the cursor's
/// row: one row cannot wear two of the surface's styles, and the hand's row is
/// the one that weighs. The cross still says what the row is.
#[rstest]
fn given_the_cursor_on_a_topic_when_the_list_is_drawn_then_the_row_is_the_cursor_and_plain() {
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    queue.add_child(topic, "lexer").unwrap();
    queue.focus_on(topic).unwrap();
    let app = App::new(queue);
    let screen = screen(&app, 80, 10);

    let cursor_row = screen
        .lines()
        .position(|line| line.contains('❯'))
        .unwrap_or_else(|| panic!("the hand is not on the screen:\n{screen}"));
    let at = screen.lines().nth(cursor_row).unwrap_or_default();
    let x = at.chars().position(|c| c == '❯').unwrap_or(0) as u16;
    let weight = pearl_tui::cell_style(&app, 80, 10, (x, cursor_row as u16)).1;
    assert!(
        weight.contains(ratatui::style::Modifier::BOLD),
        "the topic under the hand is not the cursor's row: {weight:?}\n{screen}"
    );
    assert!(
        !weight.contains(ratatui::style::Modifier::ITALIC),
        "the cursor's row is slanted: {weight:?}\n{screen}"
    );
}

/// The gutter belongs to the hand, the badge column to the state: a cursor
/// drawn with `◉` said "running" on whatever row it stood on, and a running
/// task under the cursor wore the same mark twice, in two columns that mean
/// different things.
#[rstest]
fn given_a_running_task_and_the_cursor_on_another_when_the_list_is_drawn_then_the_two_marks_are_different_glyphs()
 {
    let queue = Queue::new();
    let (running, _) = queue.append("build the parser");
    queue.start(running).unwrap();
    let (idle, _) = queue.append("write the grammar");
    queue.focus_on(idle).unwrap();
    let app = App::new(queue);
    let screen = screen(&app, 80, 12);

    let busy = screen
        .lines()
        .find(|line| line.contains('◉') && line.contains("build the parser"))
        .unwrap_or_else(|| panic!("the running task lost its badge:\n{screen}"));
    assert!(
        !busy.contains('❯'),
        "the running badge is the cursor's glyph: {busy:?}"
    );
    let cursor = screen
        .lines()
        .find(|line| line.contains('❯') && line.contains("write the grammar"))
        .unwrap_or_else(|| panic!("the hand is not on the row it was put on:\n{screen}"));
    assert!(
        !cursor.contains('◉'),
        "the cursor is the running badge's glyph: {cursor:?}"
    );
}

/// A finished task is read from its answer, not from the end of its history:
/// the rounds and the notes are how the answer was reached, and a window that
/// opens on the last line of a long answer opens in the middle of it.
#[rstest]
fn given_a_finished_task_with_a_long_answer_when_the_report_opens_then_it_starts_at_the_answer() {
    let queue = Queue::new();
    let (id, _) = queue.append("read the files");
    queue.start(id).unwrap();
    for step in 1..=6 {
        queue.charge(
            id,
            pearl_core::Bill::doing(
                pearl_core::Cost::round(1200, 40, 0),
                format!("bash step {step}"),
            ),
        );
    }
    queue
        .complete(id, "the answer begins here. ".repeat(40))
        .unwrap();
    let app = App::new(queue);

    let lines = report_lines(&app, 60);
    let at = report_offset(&app, 12, lines.len());
    let first: String = lines[at].spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(
        first.contains("the answer begins here"),
        "the window opened on {first:?} instead of the answer"
    );
}

/// While a task is running there is no answer yet, and the newest line is the
/// news: the window follows the bottom until the task settles.
#[rstest]
fn given_a_task_still_running_when_the_report_is_read_then_the_window_follows_the_last_line() {
    let queue = Queue::new();
    let (id, _) = queue.append("read the files");
    queue.start(id).unwrap();
    for step in 1..=30 {
        queue.charge(
            id,
            pearl_core::Bill::doing(
                pearl_core::Cost::round(1200, 40, 0),
                format!("bash step {step}"),
            ),
        );
    }
    queue.note(id, "asking the model").unwrap();
    let app = App::new(queue);

    let lines = report_lines(&app, 60);
    let at = report_offset(&app, 12, lines.len());
    assert_eq!(at, lines.len() - 12, "the window left the newest line");
}

/// A correction the runner has not read yet has to be visible, and the reading
/// that says how long the task took has to keep the end of the row: a human
/// who steers a running task and sees nothing changed has no way to tell a
/// kept sentence from a lost one, and says it again.
#[rstest]
fn given_a_correction_not_yet_read_when_the_list_is_drawn_then_the_row_counts_it() {
    let app = App::new(Queue::new());
    let (id, _) = app.queue.append("read the files");
    app.queue.start(id).unwrap();
    app.queue.set_worked(id, std::time::Duration::from_secs(72));
    app.queue.steer(id, "use serde instead").unwrap();

    let drawn = screen(&app, 120, 16);
    let row = drawn
        .lines()
        .find(|l| l.contains("read the files"))
        .unwrap();

    assert!(
        row.contains("1 to read"),
        "the row hides the correction: {row}"
    );
    assert!(
        in_queue(row).ends_with("1m12s"),
        "the time left the end of the row: {row}"
    );

    // Read at the boundary: the count goes, because it was the only proof the
    // words arrived.
    app.queue.drain_steering(id).unwrap();
    let after = screen(&app, 120, 16);
    let row = after
        .lines()
        .find(|l| l.contains("read the files"))
        .unwrap();
    assert!(
        !row.contains("to read"),
        "the count outlived the drain: {row}"
    );

    // The sentence outlives the count. The row has read the words into the
    // conversation, and from that moment it is obeying a sentence that was
    // nowhere on the screen: a human checking whether they said "serde" or
    // "serde_json" could not tell, and said it again.
    let report: String = report_lines(&app, 80)
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        report.contains("you said") && report.contains("use serde instead"),
        "the words the human steered with left the report with the count: {report}"
    );
}

/// A task that ended badly is told apart by its `✗` and its weight, not by
/// swapping the terminal's two colours across the row. The reversed cell was a
/// strap of the terminal's other colour inside a list the human reads line by
/// line, on a row they never walked to; the glyph already separates this state
/// from `Done` in a monochrome terminal, which is the palette the surface must
/// be legible in.
#[rstest]
fn given_a_failed_task_when_the_list_is_drawn_then_no_cell_of_its_row_swaps_the_terminal_colours() {
    use pearl_core::Queue;
    let queue = Queue::new();
    let (failed, _) = queue.append("break the build");
    queue.start(failed).unwrap();
    queue.fail(failed, "it broke").unwrap();
    let app = App::new(queue);

    let screen = screen(&app, 80, 10);
    let row = screen
        .lines()
        .position(|line| line.contains('\u{2717}'))
        .unwrap_or_else(|| panic!("the state is not on any row:\n{screen}")) as u16;
    let reversed: Vec<u16> = (0..80)
        .filter(|x| {
            cell_style(&app, 80, 10, (*x, row))
                .1
                .contains(ratatui::style::Modifier::REVERSED)
        })
        .collect();
    assert!(
        reversed.is_empty(),
        "the failed row swaps the terminal's colours at {reversed:?}\n{screen}"
    );
}

/// A topic taken in hand leaves a hole of its own. The hole used to wear `·`,
/// the badge of a row the runner is about to lift, so a place in the air said
/// it was a queued task -- the one thing a place never is.
#[rstest]
fn given_a_topic_taken_in_hand_when_the_row_is_read_then_the_hole_wears_the_cross_and_no_state() {
    let mut app = app_with(0);
    let topic = app.queue.topic("parser").unwrap().0;
    app.queue.add_child(topic, "lexer").unwrap();
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('t')));

    let frame = screen(&app, 90, 20);
    let hole = frame
        .lines()
        .find(|line| line.contains("(in hand)"))
        .unwrap_or_else(|| panic!("the hole left the list:\n{frame}"));
    assert!(
        hole.contains("◈ parser"),
        "the hole of a place did not wear the cross:\n{frame}"
    );
    assert!(
        !hole.contains('·'),
        "the hole of a place wore a task's badge:\n{frame}"
    );
}
