//! Stories for where the screen's space goes.
//!
//! Two panes in boxes spend four columns and four rows on furniture, and a
//! list that grows past its pane simply loses its tail -- including the task
//! the cursor is on. The space belongs to what the human is looking at.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_ui::{App, Panes, cell_style, key, report_lines, report_offset, screen};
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
    let settings = pearl_settings::Settings::new("m");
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
        "copy the focused task",
        "⇧⇩ one task",
        "close whatever is open",
        "Alt+⇧⇩ one line",
        "name a setting directly",
        "beside the work",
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
fn given_a_narrow_queue_when_a_row_is_read_then_the_bill_stays_and_the_title_admits_the_cut() {
    let queue = Queue::new();
    let (id, _) = queue.append("fix the parser");
    queue.start(id).unwrap();
    queue.charge(id, pearl_cost::Cost::round(1234, 340, 2400));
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
        "r rewrite",
        "s steer",
        "␠ pause",
        "c cancel",
        "y copy",
        "T reason",
        "? keys",
        "q quit",
    ] {
        assert!(
            row.contains(named),
            "the row spent itself before {named}: {row}"
        );
    }
    assert!(
        !row.contains("z undo") && !row.contains("Z undo move"),
        "the row still offers a removed undo key: {row}"
    );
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
        !queue_hint.contains("level"),
        "the queue rule still names a removed level pair: {queue_hint}"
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
        screen.contains("append:"),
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
    // Two facts, two lines: the queue and the report. A list per motion kind
    // said "page" twice and spent the screen on topics. Then the keys the row
    // cannot carry: the panes key moves the whole screen, so no window's rule
    // owns it; `d` opens the telemetry dashboard; `v` reads a request in full;
    // and `X` puts a git-ignored path back into discovery, which is also not a
    // row's act. The draft's keys are not here: they live in the editor's own
    // crate and its own help; `f`, `y` and `z` act on the focused row and are
    // in `record`.
    assert_eq!(
        look.len(),
        6,
        "the look group is {} lines, not six",
        look.len()
    );
    assert!(
        !look[1].en.contains("1|2|3"),
        "the report line still carries the panes keys: {}",
        look[1].en
    );
    assert_eq!(
        look[2].keys, "1|2|3",
        "the panes keys are not the third look line"
    );
    assert_eq!(
        look[3].keys, "d",
        "the telemetry key is not the fourth look line"
    );
    assert_eq!(look[4].keys, "v", "the read key is not the fifth look line");
    assert_eq!(look[5].keys, "X", "the scope key is not the last look line");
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
        !zh.contains("add a task after the focused row"),
        "an English sentence survived the switch:\n{zh}"
    );
    app.handle_key(key(KeyCode::Tab));
    assert!(
        screen(&app, 100, 40).contains("add a task after the focused row"),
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
        .find("add a task after the focused row")
        .unwrap_or(usize::MAX);
    let look = screen.find("⇧⇩ one task").unwrap_or(0);
    let work = screen
        .find("put a task at the front of the list")
        .unwrap_or(0);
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
        for (fg, bg) in pearl_ui::cell_colours(&app, 100, 30) {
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
    pearl_ui::App::new(q).key_items().join("  ")
}

#[rstest]
#[case::queued("queued", &["r rewrite", "s steer", "␠ pause", "c cancel"], &["R retry", "c drop", "s answer"])]
#[case::held("held", &["r rewrite", "s steer", "␠ run", "c cancel"], &["␠ pause"])]
#[case::running("running", &["r rewrite", "s steer", "␠ pause", "c cancel"], &["R retry", "c drop"])]
#[case::awaiting("awaiting", &["s answer", "r rewrite", "c cancel"], &["␠ pause", "R retry"])]
#[case::paused("paused", &["r rewrite", "s steer", "␠ run", "c cancel"], &["␠ pause"])]
#[case::done("done", &["R retry", "c drop"], &["r rewrite", "s steer", "␠ pause"])]
#[case::failed("failed", &["R retry", "c drop"], &["r rewrite", "s steer", "␠ pause"])]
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
    let app = pearl_ui::App::new(q);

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
fn given_the_start_group_when_help_is_read_then_both_ways_into_a_line_of_work_are_named() {
    let queue = Queue::new();
    let mut app = App::new(queue);
    app.handle_key(key(KeyCode::Char('?')));
    let screen = screen(&app, 200, 60);

    // Help prints the keys column, not the row's short label: the sentence is
    // what names the job, and it must be the one the key does.
    let start = screen.find(" start").expect("no start group");
    let body = &screen[start..];
    assert!(
        body.contains("add a task after the focused row"),
        "help does not name the way to add a task: {body}"
    );
    assert!(
        body.contains("waits for ␠"),
        "help does not say a new row waits for ␠: {body}"
    );
}
#[rstest]
fn given_the_help_when_it_is_read_then_the_model_words_are_explained() {
    let app = app_with(1);
    let model = app
        .help_groups()
        .into_iter()
        .find(|(en, _, _)| *en == "model")
        .map(|(_, zh, rows)| (zh, rows))
        .expect("help has no model group");
    assert!(!model.0.is_empty(), "the model card has no Chinese name");
    let row = |key: &str| {
        model
            .1
            .iter()
            .find(|r| r.keys == key)
            .unwrap_or_else(|| panic!("help does not explain `{key}`"))
    };
    assert!(row("task").en.contains("run once"));
    assert!(row("task").zh.contains("跑一次"));
    assert!(
        row("line").en.contains("git worktree"),
        "line: {}",
        row("line").en
    );
    assert!(
        row("line").en.contains("plain git"),
        "line: {}",
        row("line").en
    );
    assert!(row("line").zh.contains("工作线"));
    assert!(
        row("⋄ waiting").en.contains("waits for `␠`"),
        "waiting: {}",
        row("⋄ waiting").en
    );
    assert!(row("steer").en.contains("without stopping it"));
    for r in &model.1 {
        assert!(
            !r.en.is_empty() && !r.zh.is_empty(),
            "{} lacks a language",
            r.keys
        );
    }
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
        pearl_cost::Bill::doing(pearl_cost::Cost::round(1200, 40, 0), "bash"),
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
            pearl_cost::Bill::doing(pearl_cost::Cost::round(1200, 340, 2400), "bash"),
        );
        queue.complete(id, "done").unwrap();
    }

    let lines = pearl_ui::list_lines(&queue, 40);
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
        pearl_cost::Bill::doing(pearl_cost::Cost::round(84_600, 334, 2500), "bash ls"),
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
            pearl_cost::Bill::doing(
                pearl_cost::Cost::round(1200, 40, 0),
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
            pearl_cost::Bill::doing(
                pearl_cost::Cost::round(1200, 40, 0),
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
