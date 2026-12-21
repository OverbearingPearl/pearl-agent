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
        let (id, _) = queue.append(format!("task {i}"));
        if i == 0 {
            let _ = queue.add_child(id, "a part");
        }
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

#[rstest]
fn given_plain_keys_when_the_arrows_move_then_the_focus_moves() {
    let mut app = app_with(4, Keys::Plain);
    let first = focused(&app);
    app.handle_key(key(KeyCode::Down));
    assert_ne!(focused(&app), first);
    app.handle_key(key(KeyCode::Up));
    assert_eq!(focused(&app), first);
}

#[rstest]
fn given_plain_keys_on_a_laptop_when_the_report_is_scrolled_then_no_page_key_is_needed() {
    let queue = Queue::new();
    let (id, _) = queue.append("a long answer");
    queue.start(id).unwrap();
    queue
        .complete(
            id,
            (0..200).map(|i| format!("line {i}\n")).collect::<String>(),
        )
        .unwrap();
    let mut app = App::new(queue);
    app.handle_key(alt(KeyCode::Up));
    assert!(
        app.report_back > 0,
        "a MacBook has no PageUp; Alt+Up must scroll"
    );
}

#[rstest]
fn given_vim_keys_when_j_and_k_are_pressed_then_the_focus_moves() {
    let mut app = app_with(4, Keys::Vim);
    let first = focused(&app);
    app.handle_key(key(KeyCode::Char('j')));
    assert_ne!(focused(&app), first);
    app.handle_key(key(KeyCode::Char('k')));
    assert_eq!(focused(&app), first);
}

#[rstest]
fn given_vim_keys_when_f_and_b_are_pressed_then_the_queue_pages_by_name() {
    let mut app = app_with(40, Keys::Vim);
    app.queue_page.set(10);
    let first = app.queue.focus().unwrap();
    app.handle_key(key(KeyCode::Char('f')));
    assert_ne!(
        app.queue.focus().unwrap(),
        first,
        "f did not page the queue"
    );
    app.handle_key(key(KeyCode::Char('b')));
    assert_eq!(app.queue.focus().unwrap(), first, "b did not page back");
    // The old spelling is gone rather than shadowed: two names for one
    // motion, one of which the row cannot print, is a legend that lies.
    app.handle_key(ctrl('f'));
    assert_eq!(
        app.queue.focus().unwrap(),
        first,
        "C-f still pages, so the row is not the truth"
    );
}

#[rstest]
fn given_vim_keys_when_ctrl_u_and_ctrl_d_are_pressed_then_the_queue_pages() {
    let mut app = app_with(40, Keys::Vim);
    app.queue_page.set(10);
    let first = app.queue.focus().unwrap();
    app.handle_key(ctrl('d'));
    assert_ne!(
        app.queue.focus().unwrap(),
        first,
        "C-d did not page the queue"
    );
    app.handle_key(ctrl('u'));
    assert_eq!(app.queue.focus().unwrap(), first, "C-u did not page back");
}

#[rstest]
fn given_vim_keys_when_alt_carries_the_chord_then_the_report_pages_instead() {
    let mut app = reading_app(Keys::Vim);
    app.report_page.set(10);
    app.handle_key(chord(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert!(app.report_back > 0, "Alt+C-u did not page the report back");
    app.handle_key(chord(
        KeyCode::Char('d'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.report_back, 0, "Alt+C-d did not come forward");
}

#[rstest]
fn given_vim_keys_when_gg_and_shift_g_are_pressed_then_the_ends_are_reached() {
    let mut app = app_with(6, Keys::Vim);
    app.handle_key(key(KeyCode::Char('G')));
    let last = focused(&app);
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('g')));
    assert_ne!(focused(&app), last, "gg did not reach the other end");
}

#[rstest]
fn given_vim_keys_when_h_and_l_are_pressed_then_they_move_through_the_levels() {
    let mut app = app_with(3, Keys::Vim);
    // Focus the task that has a part, then drill in and back out.
    while app
        .queue
        .get(app.queue.focus().unwrap())
        .map(|n| n.children.is_empty())
        .unwrap_or(true)
    {
        app.handle_key(key(KeyCode::Char('j')));
    }
    app.handle_key(key(KeyCode::Char('l')));
    assert!(app.queue.scope().is_some(), "l did not drill in");
    app.handle_key(key(KeyCode::Char('h')));
    assert!(app.queue.scope().is_none(), "h did not come back out");
}

#[rstest]
fn given_emacs_keys_when_ctrl_n_and_ctrl_p_are_pressed_then_the_focus_moves() {
    let mut app = app_with(4, Keys::Emacs);
    let first = focused(&app);
    app.handle_key(ctrl('n'));
    assert_ne!(focused(&app), first);
    app.handle_key(ctrl('p'));
    assert_eq!(focused(&app), first);
}

#[rstest]
fn given_emacs_keys_when_ctrl_v_and_alt_v_are_pressed_then_the_queue_pages() {
    let mut app = app_with(40, Keys::Emacs);
    app.queue_page.set(10);
    let first = app.queue.focus().unwrap();
    app.handle_key(ctrl('v'));
    assert_ne!(
        app.queue.focus().unwrap(),
        first,
        "C-v did not page the queue"
    );
    app.handle_key(alt(KeyCode::Char('v')));
    assert_eq!(app.queue.focus().unwrap(), first, "M-v did not page back");
}

#[rstest]
fn given_emacs_keys_when_ctrl_alt_v_are_pressed_then_the_other_window_scrolls() {
    let mut app = capable_app(Keys::Emacs);
    app.report_page.set(10);
    app.handle_key(chord(
        KeyCode::Char('V'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert!(
        app.report_back > 0,
        "C-M-S-v did not scroll the other window back"
    );
    app.handle_key(chord(
        KeyCode::Char('v'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.report_back, 0, "C-M-v did not come forward");
}

#[rstest]
fn given_any_style_when_its_report_line_keys_are_pressed_then_the_report_moves_one_line() {
    // Each style keeps its own letters: arrows in plain, j/k in vim, n/p in
    // emacs. Alt is the report in all three.
    //
    // The distance the window holds is not the promise. A settled task rests
    // at its answer, halfway down a long document, and `report_back` counts
    // from the bottom, which is a place the resting window is not. So the
    // story reads the rows: one line forward leaves the answer's first line
    // on the screen, one row higher, and the key back returns to the row it
    // left.
    let cases = [
        (Keys::Plain, alt(KeyCode::Up), alt(KeyCode::Down)),
        (Keys::Vim, alt(KeyCode::Char('k')), alt(KeyCode::Char('j'))),
        (
            Keys::Emacs,
            alt(KeyCode::Char('p')),
            alt(KeyCode::Char('n')),
        ),
    ];
    for (style, back, forward) in cases {
        let mut app = reading_app(style);
        let rest = screen(&app, 80, 24);
        let first = first_line(&rest);
        assert_eq!(
            first,
            Some(0),
            "{style:?}: the report did not rest at the answer:\n{rest}"
        );
        app.handle_key(forward);
        let down = screen(&app, 80, 24);
        assert_eq!(
            first_line(&down),
            first.map(|n| n + 1),
            "{style:?}: one line forward was not one line:\n{down}"
        );
        app.handle_key(back);
        assert_eq!(
            screen(&app, 80, 24),
            rest,
            "{style:?}: back did not return to the row it left"
        );
    }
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
fn given_plain_keys_when_a_vim_letter_is_pressed_then_it_does_not_move_the_queue() {
    let mut app = app_with(4, Keys::Plain);
    let first = focused(&app);
    app.handle_key(key(KeyCode::Char('j')));
    assert_eq!(focused(&app), first, "a vim key acted in the plain style");
    let (queue, report) = app.motion_hints();
    let legend = format!("{queue}  {report}");
    assert!(
        !legend.contains("j/k"),
        "the plain legend advertised vim keys: {legend}"
    );
}

#[rstest]
fn given_any_style_when_shift_j_is_pressed_then_the_queue_pages_and_the_cursor_stays_in_view() {
    for style in [Keys::Plain, Keys::Vim, Keys::Emacs] {
        let mut app = app_with(40, style);
        app.queue_page.set(8);
        app.handle_key(key(KeyCode::Char('J')));
        let focus = app.queue.focus().unwrap();
        let screen = screen(&app, 60, 20);
        let title = app.queue.get(focus).unwrap().title;
        assert!(
            screen.contains(&title),
            "{style:?}: the cursor left the window: {title}"
        );
    }
}

#[rstest]
fn given_emacs_keys_when_ctrl_g_is_pressed_then_the_prompt_is_put_down_and_kept() {
    // C-g is emacs's way out of a command, and a draft is the one thing on the
    // screen a second keypress cannot bring back: it goes down, not away.
    let mut app = app_with(2, Keys::Emacs);
    app.handle_key(key(KeyCode::Char('a')));
    for c in "half".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(ctrl('g'));
    assert!(app.is_prompting(), "C-g threw the words away");
    assert!(app.prompt_line().contains("half"), "C-g lost the draft");
    let screen = screen(&app, 90, 20);
    assert!(
        screen.contains("append "),
        "the draft is not on the screen:\n{screen}"
    );
}

#[rstest]
fn given_emacs_keys_when_ctrl_x_2_is_pressed_then_the_report_is_taken() {
    let mut app = app_with(2, Keys::Emacs);
    app.handle_key(ctrl('x'));
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(
        app.panes,
        Panes::Report,
        "C-x 2 did not give the screen to the report"
    );
    app.handle_key(ctrl('x'));
    app.handle_key(key(KeyCode::Char('1')));
    assert_eq!(
        app.panes,
        Panes::Queue,
        "C-x 1 did not give the screen to the queue"
    );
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
fn given_any_style_when_the_action_letters_are_pressed_then_the_product_is_the_same() {
    for style in [Keys::Plain, Keys::Vim, Keys::Emacs] {
        let mut app = app_with(2, style);
        app.handle_key(key(KeyCode::Char('a')));
        let screen = screen(&app, 90, 20);
        assert!(screen.contains("append "), "{style:?} lost the append key");
    }
}

#[rstest]
fn given_any_style_when_the_style_key_is_pressed_then_the_next_keyboard_is_taken_and_named() {
    let mut app = app_with(2, Keys::Plain);
    app.handle_key(key(KeyCode::Char('\\')));
    assert_eq!(app.settings.keys(), Keys::Vim);
    let screen = screen(&app, 120, 20);
    assert!(
        screen.contains("vim(\\)"),
        "the style was not named with its key:\n{screen}"
    );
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
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_style_when_the_queue_is_jumped_to_either_end_then_the_focus_lands_there(
    #[case] style: Keys,
) {
    let mut app = app_with(40, style);
    let rows: Vec<String> = app.queue.view().iter().map(|n| n.title.clone()).collect();
    // Home and End are the plain keyboard's keys: the other two reach the same
    // two rows from the letters their hands already rest on.
    let (first, last): (Vec<KeyEvent>, Vec<KeyEvent>) = match style {
        Keys::Plain => (vec![key(KeyCode::Home)], vec![key(KeyCode::End)]),
        Keys::Vim => (
            vec![key(KeyCode::Char('g')), key(KeyCode::Char('g'))],
            vec![key(KeyCode::Char('G'))],
        ),
        Keys::Emacs => (
            vec![chord(KeyCode::Char('/'), KeyModifiers::ALT)],
            vec![chord(KeyCode::Char('\\'), KeyModifiers::ALT)],
        ),
    };
    for k in last {
        app.handle_key(k);
    }
    assert_eq!(
        focused(&app),
        rows[rows.len() - 1],
        "{style:?} could not reach the last row"
    );
    for k in first {
        app.handle_key(k);
    }
    assert_eq!(
        focused(&app),
        rows[0],
        "{style:?} could not reach the first row"
    );
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_style_when_the_report_is_jumped_to_either_end_then_both_ends_are_reachable(
    #[case] style: Keys,
) {
    let mut app = reading_app(style);
    match style {
        Keys::Plain => {
            app.handle_key(alt(KeyCode::Home));
            assert!(
                app.report_back > 100,
                "{style:?} could not reach the oldest line"
            );
            app.handle_key(alt(KeyCode::End));
        }
        Keys::Vim => {
            app.handle_key(alt(KeyCode::Char('g')));
            app.handle_key(alt(KeyCode::Char('g')));
            assert!(
                app.report_back > 100,
                "{style:?} could not reach the oldest line"
            );
            app.handle_key(alt(KeyCode::Char('G')));
        }
        Keys::Emacs => {
            app.handle_key(alt(KeyCode::Char('<')));
            assert!(
                app.report_back > 100,
                "{style:?} could not reach the oldest line"
            );
            app.handle_key(alt(KeyCode::Char('>')));
        }
    }
    assert_eq!(
        app.report_back, 0,
        "{style:?} could not come back to the newest"
    );
}

#[rstest]
fn given_vim_keys_when_alt_gg_is_typed_then_the_report_shows_its_oldest_line() {
    let mut app = reading_app(Keys::Vim);
    app.handle_key(alt(KeyCode::Char('g')));
    app.handle_key(alt(KeyCode::Char('g')));
    assert!(
        app.report_back > 100,
        "Alt+gg did not reach the top of the report"
    );
}

#[rstest]
fn given_emacs_keys_when_the_other_window_is_paged_up_then_the_report_goes_back() {
    let mut app = capable_app(Keys::Emacs);
    app.report_page.set(10);
    app.handle_key(chord(
        KeyCode::Char('V'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.report_back, 10, "C-M-S-v did not page the report back");
}

#[rstest]
fn given_emacs_keys_when_the_other_window_is_jumped_then_the_report_shows_its_ends() {
    let mut app = capable_app(Keys::Emacs);
    app.handle_key(chord(
        KeyCode::Char('<'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert!(
        app.report_back > 100,
        "C-M-< did not reach the top of the report"
    );
    app.handle_key(chord(
        KeyCode::Char('>'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.report_back, 0, "C-M-> did not come back to the newest");
}

#[rstest]
fn given_emacs_keys_on_a_terminal_without_the_encoding_when_alt_shift_p_is_pressed_then_the_report_pages_back()
 {
    // Shift beside Ctrl is what the encoding cannot carry; Shift beside Alt
    // arrives as the capital letter, which is the spelling vim's report page
    // already uses for the same motion.
    let mut app = reading_app(Keys::Emacs);
    app.report_page.set(10);
    app.handle_key(chord(
        KeyCode::Char('P'),
        KeyModifiers::ALT | KeyModifiers::SHIFT,
    ));
    assert_eq!(app.report_back, 10, "M-P did not page the report back");
    app.handle_key(chord(
        KeyCode::Char('v'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.report_back, 0, "C-M-v did not come forward");
}

#[rstest]
fn given_emacs_keys_on_a_terminal_without_the_encoding_when_alt_less_is_pressed_then_the_report_shows_its_ends()
 {
    let mut app = reading_app(Keys::Emacs);
    app.handle_key(alt(KeyCode::Char('<')));
    assert!(
        app.report_back > 100,
        "M-< did not reach the top of the report"
    );
    app.handle_key(alt(KeyCode::Char('>')));
    assert_eq!(app.report_back, 0, "M-> did not come back to the newest");
}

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
fn given_a_terminal_that_sends_command_when_command_n_is_pressed_then_the_report_moves_one_line() {
    // Command arrives as `SUPER` where the encoding names its modifiers, and
    // Meta is a modifier rather than a key: the row prints `M-`, and either
    // Command or Option answers it.
    let mut app = capable_app(Keys::Emacs);
    app.handle_key(chord(KeyCode::Char('p'), KeyModifiers::SUPER));
    assert_eq!(
        app.report_back, 1,
        "Command+p did not scroll the report back"
    );
    app.handle_key(chord(KeyCode::Char('n'), KeyModifiers::SUPER));
    assert_eq!(app.report_back, 0, "Command+n did not come forward");
}

#[rstest]
fn given_a_terminal_that_sends_command_when_command_less_is_pressed_then_the_report_shows_its_ends()
{
    let mut app = capable_app(Keys::Emacs);
    app.handle_key(chord(KeyCode::Char('<'), KeyModifiers::SUPER));
    assert!(
        app.report_back > 100,
        "Command+< did not reach the top of the report"
    );
    app.handle_key(chord(KeyCode::Char('>'), KeyModifiers::SUPER));
    assert_eq!(
        app.report_back, 0,
        "Command+> did not come back to the newest"
    );
}

#[rstest]
fn given_vim_keys_when_command_j_is_pressed_then_the_report_moves_one_line() {
    let mut app = capable_app(Keys::Vim);
    app.handle_key(chord(KeyCode::Char('k'), KeyModifiers::SUPER));
    assert_eq!(
        app.report_back, 1,
        "Command+k did not scroll the vim report back"
    );
    app.handle_key(chord(KeyCode::Char('j'), KeyModifiers::SUPER));
    assert_eq!(app.report_back, 0, "Command+j did not come forward");
}

#[rstest]
fn given_a_prompt_with_no_text_when_return_is_pressed_then_no_task_is_placed() {
    let mut app = App::new(Queue::new());
    app.handle_key(chord(KeyCode::Char('a'), KeyModifiers::NONE));
    app.handle_key(chord(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(app.queue.view().len(), 0, "Enter on nothing made a row");
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("needs a word"),
        "the refusal said nothing useful: {said}"
    );
}

#[rstest]
fn given_a_prompt_when_command_letter_is_pressed_then_no_letter_is_typed() {
    let mut app = capable_app(Keys::Emacs);
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(chord(KeyCode::Char('x'), KeyModifiers::SUPER));
    let screen = screen(&app, 90, 20);
    assert!(
        !screen.contains("append at the root: x"),
        "a Command chord was typed as text:\n{screen}"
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
fn given_any_keyboard_when_a_task_is_in_hand_and_enter_is_pressed_then_the_hand_opens_for_editing(
    #[case] style: Keys,
) {
    let mut app = app_with(2, style);
    app.handle_key(key(KeyCode::Char('t')));
    app.handle_key(key(KeyCode::Enter));
    let line = app.prompt_line();
    assert!(
        line.starts_with("in hand: task 0"),
        "{style:?} sent Enter into a level instead of the hand: {line:?}"
    );
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_keyboard_when_space_is_pressed_then_the_focused_task_stops_and_goes_on(
    #[case] style: Keys,
) {
    let mut app = app_with(2, style);
    let id = app.queue.focus().expect("nothing is focused");
    app.handle_key(key(KeyCode::Char(' ')));
    let paused = app.queue.get(id).expect("the task left the queue");
    assert!(
        paused.state == pearl_core::NodeState::Queued && paused.held,
        "{style:?} left space unbound or paused the wrong task"
    );
    app.handle_key(key(KeyCode::Char(' ')));
    assert!(
        !app.queue.get(id).expect("the task left the queue").held,
        "{style:?} could stop a task and not start it again"
    );
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_keyboard_when_rewrite_is_pressed_then_the_focused_words_open_for_editing(
    #[case] style: Keys,
) {
    let mut app = app_with(2, style);
    let words = focused(&app);
    app.handle_key(key(KeyCode::Char('r')));
    let line = app.prompt_line();
    assert!(
        line.starts_with(&format!("rewrite: {words}")),
        "{style:?} spent the rewrite key on something else: {line:?}"
    );
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_keyboard_when_a_is_pressed_with_an_empty_hand_then_it_opens_a_line(
    #[case] style: Keys,
) {
    let mut app = app_with(2, style);
    app.handle_key(key(KeyCode::Char('a')));
    assert!(
        app.is_prompting(),
        "{style:?} answered the add key with no line: {:?}",
        app.mode
    );
    let line = app.prompt_line();
    assert!(
        line.starts_with("append "),
        "{style:?} opened something other than the add line: {line:?}"
    );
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
#[test]
fn given_a_terminal_that_sends_shift_as_a_modifier_when_shift_slash_is_pressed_then_the_help_opens()
{
    let mut app = app_with(2, Keys::Emacs);
    app.handle_key(chord(KeyCode::Char('/'), KeyModifiers::SHIFT));
    assert!(app.help, "Shift+/ did not open the help it is spelled as");
}

#[test]
fn given_a_terminal_that_sends_shift_as_a_modifier_when_shift_s_is_pressed_then_a_save_is_asked_for()
 {
    let mut app = app_with(2, Keys::Vim);
    app.handle_key(chord(KeyCode::Char('s'), KeyModifiers::SHIFT));
    assert!(
        app.save_requested,
        "Shift+s did not ask for the save it is spelled as"
    );
}

#[test]
fn given_a_terminal_that_sends_shift_as_a_modifier_when_shift_g_is_pressed_then_the_queue_lists_its_last_task()
 {
    let mut app = app_with(6, Keys::Vim);
    app.handle_key(chord(KeyCode::Char('g'), KeyModifiers::SHIFT));
    let last = focused(&app);
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('g')));
    assert_ne!(focused(&app), last, "Shift+G did not reach the last task");
}

#[test]
fn given_a_terminal_that_sends_shift_as_a_modifier_when_the_emacs_page_back_is_pressed_then_the_report_pages()
 {
    let mut app = capable_app(Keys::Emacs);
    app.report_page.set(10);
    for _ in 0..12 {
        app.handle_key(alt(KeyCode::Char('p')));
    }
    assert_eq!(app.report_back, 12);
    app.handle_key(chord(
        KeyCode::Char('v'),
        KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT,
    ));
    assert_eq!(app.report_back, 22, "C-M-S-v did not page the report back");
}

#[test]
fn given_a_terminal_that_sends_shift_as_a_modifier_when_the_emacs_ends_are_pressed_then_the_report_shows_them()
 {
    let mut app = capable_app(Keys::Emacs);
    app.handle_key(chord(
        KeyCode::Char('.'),
        KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT,
    ));
    let oldest = app.report_back;
    app.handle_key(chord(
        KeyCode::Char(','),
        KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT,
    ));
    assert!(
        app.report_back > oldest,
        "C-M-< did not reach the oldest line"
    );
}

/// A screen that is a list names the motions in the style the human chose,
/// not the arrows alone: a first line that teaches keys the hand does not use
/// is a line about another keyboard.
#[rstest]
fn given_a_style_when_a_list_screen_opens_then_its_first_line_speaks_that_style() {
    for (style, motion) in [
        (Keys::Plain, "⇧⇩"),
        (Keys::Vim, "j|k"),
        (Keys::Emacs, "C-n|C-p"),
    ] {
        let mut app = app_with(1, style);
        app.handle_key(key(KeyCode::Char('M')));
        let drawn = screen(&app, 100, 20);
        assert!(
            drawn.contains(&format!("{motion} move")),
            "the {:?} list opened with another keyboard's keys:\n{drawn}",
            style
        );
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('?')));
        let help = screen(&app, 100, 30);
        assert!(
            help.contains(motion.split('|').next().unwrap()),
            "the {:?} help screen opened with another keyboard's keys:\n{help}",
            style
        );
    }
}

/// The read screen follows the style like every other screen that scrolls:
/// an emacs hand has C-n and C-v here, not only j and k.
#[rstest]
fn given_emacs_keys_when_the_read_screen_is_open_then_its_own_keys_scroll_it() {
    let mut app = app_with(1, Keys::Emacs);
    app.read = true;
    app.read_text = Some((0..200).map(|i| format!("line {i}\n")).collect());
    app.handle_key(ctrl('n'));
    assert_eq!(app.read_at, 1, "C-n did not move the read screen");
    app.handle_key(chord(KeyCode::Char('v'), KeyModifiers::CONTROL));
    assert_eq!(app.read_at, 11, "C-v did not page the read screen");
    let drawn = screen(&app, 80, 20);
    assert!(
        drawn.contains("C-n|C-p|C-v|M-v scroll"),
        "the read screen did not name its own keys:\n{drawn}"
    );
}

/// Under vim `f` is the queue's page key. The files key needs a spelling the
/// hand can actually press, and the key the hand presses is the key the row
/// and the help have to name.
#[rstest]
fn given_vim_keys_when_capital_f_is_pressed_then_the_loop_is_asked_for_the_files() {
    let mut app = app_with(1, Keys::Vim);
    let id = app.queue.view()[0].id;

    app.handle_key(key(KeyCode::Char('F')));

    assert_eq!(app.files_requested, Some(id), "F did not ask for the files");
}

#[rstest]
fn given_vim_keys_when_the_help_is_read_then_files_names_capital_f() {
    let mut app = app_with(1, Keys::Vim);
    app.handle_key(key(KeyCode::Char('?')));

    let drawn = screen(&app, 100, 60);
    let inside = |line: &str| {
        line.trim_start()
            .trim_start_matches('│')
            .trim_start()
            .to_string()
    };
    assert!(
        drawn.lines().any(|line| inside(line).starts_with("F ")),
        "the vim help did not name F:\n{drawn}"
    );
    assert!(
        !drawn.lines().any(|line| inside(line).starts_with("f ")),
        "the vim help still offers the page key for files:\n{drawn}"
    );
}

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

/// A files screen is a read screen with different words. Once it is closed the
/// next `v` owes the human the task's request, not the last file list they
/// happened to ask for: `read_text` is the words, `read` is only the door.
#[rstest]
fn given_a_closed_files_screen_when_the_request_key_is_pressed_then_the_request_is_shown() {
    let mut app = reading_app(Keys::Plain);
    app.read_text = Some(String::from("what this task touched\n\nsrc/lib.rs"));
    app.read = true;

    app.handle_key(key(KeyCode::Esc));
    assert!(!app.read, "Escape did not close the files screen");

    app.handle_key(key(KeyCode::Char('v')));

    assert!(app.read, "v did not open the request screen");
    assert_eq!(
        app.read_text, None,
        "the old file list is still in the screen"
    );
    let drawn = screen(&app, 80, 20);
    assert!(
        drawn.contains("a long answer") && !drawn.contains("src/lib.rs"),
        "the request screen still shows the last file list:\n{drawn}"
    );
}

/// Every style's read screen names the keys that actually move it, and every
/// key it names moves it. A hint that promised `PgUp|PgDn` to a vim hand would
/// leave out `f`|`b`, and a hint that promised `f`|`b` to a plain hand would
/// teach a key that closes the screen.
#[rstest]
#[case(Keys::Plain, "⇧⇩|PgUp|PgDn scroll", &[KeyCode::PageDown, KeyCode::PageUp])]
#[case(Keys::Vim, "j|k|f|b scroll", &[KeyCode::Char('f'), KeyCode::Char('b')])]
fn given_a_style_when_the_read_screen_is_open_then_the_hint_names_its_paging_keys(
    #[case] style: Keys,
    #[case] hint: &str,
    #[case] paging: &[KeyCode],
) {
    // The screen is set up rather than reached by a key: `f` only asks the
    // surface for the files and the caller answers with the words, and under
    // vim `f` is the queue's page key before it is anything else. What this
    // story is about is the line drawn at the top, not the way in.
    let mut app = reading_app(style);
    app.read = true;
    app.read_text = Some((0..200).map(|i| format!("line {i}\n")).collect());
    let drawn = screen(&app, 80, 20);
    assert!(
        drawn.contains(hint),
        "the read screen did not name {hint:?} in {style:?}:\n{drawn}"
    );
    // Named keys must move: a hint is a promise, and one that closes the
    // screen instead of paging it is worse than no hint at all.
    let mut app = reading_app(style);
    app.read = true;
    app.read_text = Some((0..200).map(|i| format!("line {i}\n")).collect());
    for code in paging {
        let before = app.read_at;
        app.handle_key(key(*code));
        assert!(app.read, "{code:?} closed the read screen in {style:?}");
        assert_ne!(app.read_at, before, "{code:?} did not page in {style:?}");
    }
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
fn given_a_task_when_it_settles_above_a_topic_then_the_cursor_stands_on_the_topic_s_first_part() {
    // A topic in the way is a place, not work: it names a line and runs none
    // of it, so a cursor left on it reads an empty page -- and the parts
    // finishing under it move nothing, because a topic's own state turns once,
    // when its last part is done. The row that continues is the first part
    // inside it.
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    let (line, _) = queue.append("a line of work");
    queue.promote(line).unwrap();
    let (part, _) = queue.add_child(line, "part one").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(first).unwrap();
    app.follow();
    app.queue.start(first).unwrap();
    app.follow();
    // Stopped without an answer: that is the settle that leaves nothing to
    // read, so it is the one that hands the cursor on.
    app.queue.cancel(first).unwrap();
    app.follow();
    assert_eq!(
        app.queue.focus(),
        Some(part),
        "the cursor stood on the topic rather than the work inside it"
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

#[rstest]
fn given_a_held_part_when_the_cursor_carries_then_it_does_not_stop_on_the_pause() {
    // Held is the pause made plain: the scheduler skips the row, so a cursor
    // parked on it waits for a key nobody presses. The first row inside the
    // topic that can still move is the one after it.
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    let (line, _) = queue.append("a line of work");
    queue.promote(line).unwrap();
    let (stopped, _) = queue.add_child(line, "stopped part").unwrap();
    queue.hold(stopped, "waiting on me").unwrap();
    let (goon, _) = queue.add_child(line, "the part after").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(first).unwrap();
    app.follow();
    app.queue.start(first).unwrap();
    app.follow();
    app.queue.cancel(first).unwrap();
    app.follow();
    assert_eq!(
        app.queue.focus(),
        Some(goon),
        "the cursor stopped on a held part"
    );
}

#[rstest]
fn given_a_row_written_by_a_human_when_the_screen_is_drawn_then_it_says_the_row_is_theirs_to_start()
{
    // Composing a list is the moment the human is not ready to pay for it, so
    // the row they wrote stands still. Three places answer with one voice: the
    // badge that means "waits for you", the legend's key, and the line that
    // reports the landing.
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    for c in "write the lexer".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));

    let drawn = screen(&app, 100, 24);
    assert!(
        drawn.contains("⋄"),
        "the row does not say it is the human's to start:\n{drawn}"
    );
    // The legend is fitted from its end, so a hundred columns keeps the keys
    // that act on the row and yields the one that reshapes the screen: the
    // landing line names `␠`, and the row has to still name it after the line
    // is gone.
    let row = drawn.lines().last().unwrap_or_default();
    assert!(
        row.contains("␠ run"),
        "a hundred columns dropped the key that starts the row: {row}"
    );
    assert!(
        !row.contains("1|2|3"),
        "the panes key outlived the row's own keys: {row}"
    );
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("␠ runs it"),
        "the landing was reported without the key that follows it: {said:?}"
    );
}

#[rstest]
fn given_three_rows_just_written_when_resume_is_pressed_then_the_held_diamonds_stay_put() {
    // A written row waits for its own `␠`: `⋄` is the human's unstarted work.
    // `!` resumes work that had already stopped, and must not spend a whole
    // batch of rows nobody asked to start.
    let mut app = App::new(Queue::new());
    for title in ["first", "second", "third"] {
        app.handle_key(key(KeyCode::Char('a')));
        for c in title.chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
    }
    assert_eq!(
        app.queue.next_queued(),
        None,
        "the list began before it was finished being written"
    );

    let first = app.queue.view()[0].id;
    app.queue.focus_on(first).unwrap();
    app.handle_key(key(KeyCode::Char('!')));

    assert_eq!(
        app.queue.next_queued(),
        None,
        "resume started rows that had not begun"
    );
    assert!(
        app.queue.view().iter().all(|n| n.held),
        "resume took a held row out of the human's hand"
    );
}

#[rstest]
fn given_a_row_whose_answer_has_a_chinese_next_block_when_the_cursor_moves_to_it_then_the_screen_draws_without_panicking()
 {
    let queue = Queue::new();
    let (above, _) = queue.append("the row above");
    queue.start(above).unwrap();
    queue
        .complete(
            above,
            "done\n\n```next\n工作区里还有未提交的修改\n1. fix: 提交\n```\n",
        )
        .unwrap();
    let (below, _) = queue.append("the row below");
    queue.start(below).unwrap();
    queue.focus_on(below).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Up));

    assert!(!app.quit, "moving up quit the surface");
    assert_eq!(app.queue.focus(), Some(above));
    let drawn = screen(&app, 100, 24);
    assert!(
        drawn.contains("the row above") || drawn.contains("the row"),
        "the screen did not draw after the move:\n{drawn}"
    );
}
