//! Stories for writing into the surface: a draft of many lines, the two
//! editors, and the way back to the queue without losing the words.
//!
//! The draft is the one thing on the screen nobody can rebuild: the queue is
//! written before it is lost and the report is already on disk, but a paragraph
//! half thought out exists only in the row it sits in. So the draft takes its
//! rows before the panes do, keeps them while the keys go elsewhere, and is
//! given up only when the human says so.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{App, caret, cell_style, screen};
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn emacs_app() -> App {
    let settings = pearl_core::Settings::new("m");
    settings.apply("keys emacs").unwrap();
    App::new(Queue::new()).with_settings(settings)
}

fn text(app: &App) -> String {
    match &app.mode {
        pearl_tui::Mode::Input(input) => input.draft.text().to_string(),
        other => panic!("no draft is open: {other:?}"),
    }
}

fn typing(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

fn rows(app: &App, width: u16, height: u16) -> Option<usize> {
    app.draft_placed(width as usize - 2, app.draft_cap(height as usize))
        .map(|placed| placed.lines.len())
}

fn finished(reply: &str) -> Queue {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    queue.complete(id, reply).unwrap();
    queue
}

#[test]
fn given_a_long_draft_when_emacs_c_l_repeats_then_the_caret_row_cycles_mid_top_bottom() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    let words = (1..=30)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    app.paste(&words);
    // A caret at the very end could not be centred: there are no rows after
    // it. Put the hand in the middle of the long draft instead.
    let into = words.split('\n').take(15).map(|line| line.len() + 1).sum();
    match &mut app.mode {
        pearl_tui::Mode::Input(input) => input.draft.set_caret(into),
        other => panic!("no draft is open: {other:?}"),
    }

    let width = 78;
    let rows = app.draft_cap(24);
    let first = app.draft_placed(width, rows).unwrap().caret.0;
    assert_eq!(first, rows - 1, "writing follows the caret");

    let ctrl_l = with(KeyCode::Char('l'), KeyModifiers::CONTROL);
    app.handle_key(ctrl_l);
    let middle = app.draft_placed(width, rows).unwrap().caret.0;
    assert_eq!(middle, rows / 2, "the first C-l did not center");
    app.handle_key(ctrl_l);
    let top = app.draft_placed(width, rows).unwrap().caret.0;
    assert_eq!(top, 0, "the second C-l did not go to the top");
    app.handle_key(ctrl_l);
    let bottom = app.draft_placed(width, rows).unwrap().caret.0;
    assert_eq!(bottom, rows - 1, "the third C-l did not go to the bottom");
    assert_eq!(text(&app), words, "recentering changed the draft");
}

#[test]
fn given_emacs_keys_when_a_number_follows_c_u_then_the_delete_repeats() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("abcdef");
    for _ in 0..6 {
        app.handle_key(with(KeyCode::Char('b'), KeyModifiers::CONTROL));
    }
    for event in [
        with(KeyCode::Char('u'), KeyModifiers::CONTROL),
        key(KeyCode::Char('3')),
        with(KeyCode::Char('d'), KeyModifiers::CONTROL),
    ] {
        app.handle_key(event);
    }
    assert_eq!(text(&app), "def", "the surface lost the numeric argument");
}

#[test]
fn given_a_draft_of_five_lines_when_the_screen_is_read_then_the_draft_has_five_rows() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("one\ntwo\nthree\nfour\nfive");

    assert_eq!(
        rows(&app, 80, 24),
        Some(5),
        "the draft did not take its rows"
    );

    let drawn = screen(&app, 80, 24);
    for line in ["one", "two", "three", "four", "five"] {
        assert!(
            drawn.contains(line),
            "line {line:?} is not on the screen:\n{drawn}"
        );
    }
    assert!(
        drawn.contains(" queue "),
        "the queue's rule was cut:\n{drawn}"
    );
}

#[test]
fn given_a_draft_longer_than_the_cap_when_it_is_drawn_then_the_prompt_stops_at_the_cap() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    let text: String = (0..30).map(|i| format!("l{i:02}\n")).collect();
    app.paste(&text);

    let height: u16 = 40;
    let cap = app.draft_cap(height as usize);
    assert_eq!(
        rows(&app, 80, height),
        Some(cap),
        "the draft outgrew its cap"
    );

    let drawn = screen(&app, 80, height);
    assert!(
        drawn.contains("l29"),
        "the line being written is not on the screen"
    );
    assert!(
        !drawn.contains("l00"),
        "the draft shows its first line, not the caret's"
    );
}

#[test]
fn given_a_draft_open_when_tab_is_pressed_then_the_keys_work_the_queue_and_tab_brings_it_back() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "half a thought");

    app.handle_key(key(KeyCode::Tab));
    assert!(
        app.prompt_line().contains("half a thought"),
        "Tab dropped the words: {:?}",
        app.prompt_line()
    );

    // The keys work the queue now, and a second draft would be a second set of
    // words: the surface says where the first one is instead.
    app.handle_key(key(KeyCode::Char('i')));
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("a draft is open"),
        "the surface opened a second draft: {notice:?}"
    );
    assert!(
        app.prompt_line().contains("half a thought"),
        "the words were replaced"
    );

    app.handle_key(key(KeyCode::Tab));
    typing(&mut app, " more");
    assert!(
        app.prompt_line().contains("half a thought more"),
        "the caret did not come back: {:?}",
        app.prompt_line()
    );
    assert!(caret(&app, 80, 24).is_some(), "the caret did not come back");
}

#[test]
fn given_nothing_being_written_when_tab_is_pressed_then_it_says_so() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.notice.as_deref(), Some("tab: nothing is being written"));
}

#[test]
fn given_a_plain_draft_when_shift_enter_arrives_then_the_line_breaks_and_enter_places_it() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "first");
    app.handle_key(with(KeyCode::Enter, KeyModifiers::SHIFT));
    typing(&mut app, "second");

    assert_eq!(
        rows(&app, 80, 24),
        Some(2),
        "the break did not make a second row"
    );

    app.handle_key(key(KeyCode::Enter));
    let node = app.queue.view()[0].clone();
    assert_eq!(
        node.title, "first\nsecond",
        "the break was lost in the queue"
    );
}

#[test]
fn given_emacs_keys_when_c_j_arrives_then_the_line_breaks() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys emacs").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(with(KeyCode::Char('j'), KeyModifiers::CONTROL));
    typing(&mut app, "two");
    assert_eq!(app.prompt_line(), "append at the root: one\ntwo");
}

#[test]
fn given_emacs_keys_when_the_line_is_moved_and_killed_then_the_words_come_back() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys emacs").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "abc");

    app.handle_key(with(KeyCode::Char('a'), KeyModifiers::CONTROL));
    typing(&mut app, "X");
    assert_eq!(
        app.prompt_line(),
        "append at the root: Xabc",
        "C-a did not reach the line's start"
    );
    app.handle_key(with(KeyCode::Char('k'), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('y'), KeyModifiers::CONTROL));
    assert_eq!(
        app.prompt_line(),
        "append at the root: Xabc",
        "C-k then C-y lost the words"
    );
}

#[test]
fn given_vim_keys_when_the_caret_is_moved_and_the_letter_killed_then_undo_brings_it_back() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "abc");

    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('0')));
    app.handle_key(key(KeyCode::Char('x')));
    assert_eq!(
        app.prompt_line(),
        "append at the root: bc",
        "0 then x did not delete the first letter"
    );
    app.handle_key(key(KeyCode::Char('u')));
    assert_eq!(
        app.prompt_line(),
        "append at the root: abc",
        "u did not put the letter back"
    );
}

#[test]
fn given_vim_keys_when_escape_arrives_then_the_hint_names_the_way_back_to_typing() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    // Which key breaks the line depends on what the terminal can send apart
    // from `⏎`; that the hint names one is what this story is about.
    assert!(
        app.draft_hint()
            .is_some_and(|hint| hint.ends_with("newline")),
        "the draft does not say how to break the line: {:?}",
        app.draft_hint()
    );

    app.handle_key(key(KeyCode::Esc));
    assert_eq!(
        app.draft_hint().as_deref(),
        Some("i insert"),
        "Normal mode looks exactly like Insert mode"
    );
    app.handle_key(key(KeyCode::Char('i')));
    typing(&mut app, "x");
    assert!(
        app.prompt_line().ends_with('x'),
        "i did not go back to typing"
    );
}

#[test]
fn given_a_finished_task_when_y_is_pressed_then_its_document_is_handed_over() {
    let mut app = App::new(finished("the parser is done"));
    app.handle_key(key(KeyCode::Char('y')));
    let doc = app.pending_copy.clone().expect("nothing was copied");
    assert!(
        doc.contains("write the parser"),
        "the words are not in the copy: {doc:?}"
    );
    assert!(
        doc.contains("the parser is done"),
        "the answer is not in the copy: {doc:?}"
    );
    assert!(
        !doc.contains("round "),
        "the copy carries the bills: {doc:?}"
    );
}

#[test]
fn given_the_text_copied_when_it_is_wrapped_then_it_asks_the_terminal_in_base64() {
    assert_eq!(
        pearl_tui::terminal_copy::osc52("hi"),
        "\u{1b}]52;c;aGk=\u{7}"
    );
}

#[test]
fn given_a_draft_put_down_when_escape_arrives_then_the_words_are_dropped() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "words");
    app.handle_key(key(KeyCode::Esc));
    assert!(
        app.is_prompting(),
        "Escape threw the draft away at the first press"
    );
    app.handle_key(key(KeyCode::Esc));
    assert!(!app.is_prompting(), "Escape did not let the draft go");
}

#[test]
fn given_a_line_nobody_wrote_in_when_escape_arrives_then_it_closes_and_nothing_is_kept() {
    // A line opened and left holds no words at all. Putting it down would
    // promise `Tab` back to a blank row and say the draft was kept, which is
    // two sentences about nothing: it closes, and the keys come back.
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(key(KeyCode::Esc));

    assert!(!app.is_prompting(), "a blank line was put down, not closed");
    assert_eq!(app.mode, pearl_tui::Mode::Normal);
    assert_eq!(app.notice, None, "a blank line was reported as kept");
    let screen = screen(&app, 80, 20);
    assert!(
        !screen.contains("append "),
        "the blank line is still drawn:\n{screen}"
    );
    assert!(
        !screen.contains("Tab to return"),
        "the frame offers a way back to nothing:\n{screen}"
    );
}

#[test]
fn given_a_line_holding_only_spaces_when_escape_arrives_then_it_closes_as_an_empty_one() {
    // Spaces are not words: the queue refuses a title of spaces as no title,
    // and a draft that called them kept words would be arguing with it.
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "   ");
    app.handle_key(key(KeyCode::Esc));

    assert!(
        !app.is_prompting(),
        "a line of spaces was put down as words"
    );
    assert_eq!(app.notice, None, "spaces were reported as kept words");
}

#[test]
fn given_words_taken_back_out_one_by_one_when_escape_arrives_then_the_line_closes_too() {
    // The same line, arrived at the other way: written and then taken back
    // out. What is left is the same nothing, and it is answered the same way.
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "wip");
    for _ in 0..3 {
        app.handle_key(key(KeyCode::Backspace));
    }
    app.handle_key(key(KeyCode::Esc));

    assert!(!app.is_prompting(), "an emptied line was kept");
    assert_eq!(app.notice, None, "an emptied line was reported as kept");
}

#[test]
fn given_a_line_nobody_wrote_in_when_tab_is_pressed_then_it_closes_instead_of_waiting() {
    // `Tab` takes the keys to the queue and leaves the draft behind it. A
    // draft with nothing in it has nothing to wait there: it closes, and the
    // hint that would say `Tab to return` is never drawn over a blank row.
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(key(KeyCode::Tab));

    assert!(
        !app.is_prompting(),
        "a blank line went to the background instead of closing"
    );
    assert_eq!(app.notice, None, "a line with no words was remarked on");
}

#[test]
fn given_a_draft_with_nothing_in_it_when_enter_arrives_then_it_says_a_task_needs_a_word() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    assert_eq!(text(&app), "", "the line did not open empty");

    app.handle_key(key(KeyCode::Enter));

    // An empty draft is not a task. Nothing was typed, so nothing is lost, and
    // the line closes -- but it says which word was missing instead of
    // answering as though a task had been placed.
    assert!(
        app.queue.view().is_empty(),
        "an empty draft put a row on the queue"
    );
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("needs a word"),
        "the refusal does not say what is missing: {notice:?}"
    );
}

#[rstest]
fn given_emacs_keys_when_the_caret_is_mid_line_then_control_k_kills_the_rest_and_control_y_puts_it_back()
 {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two");
    app.handle_key(with(KeyCode::Char('b'), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('b'), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('b'), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('k'), KeyModifiers::CONTROL));
    assert_eq!(
        text(&app),
        "one ",
        "C-k did not kill from the caret to the end of the line"
    );
    app.handle_key(with(KeyCode::Char('y'), KeyModifiers::CONTROL));
    assert_eq!(
        text(&app),
        "one two",
        "C-y did not put the killed words back"
    );
}

#[rstest]
fn given_emacs_keys_when_control_d_and_meta_shifted_angle_arrive_then_they_edit_and_jump() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two");
    app.handle_key(with(KeyCode::Char('a'), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('d'), KeyModifiers::CONTROL));
    assert_eq!(
        text(&app),
        "ne two",
        "C-d did not delete the character under the caret"
    );
    let shifted = KeyModifiers::ALT | KeyModifiers::SHIFT;
    app.handle_key(with(KeyCode::Char('>'), shifted));
    let placed = app
        .draft_placed(78, app.draft_cap(24))
        .expect("no draft is placed");
    // The row is the margin, the label and the words; the hint sits at the
    // far end and the caret belongs before it.
    let end = " append at the root: ne two".chars().count();
    assert_eq!(
        placed.caret,
        (0, end),
        "M-> did not reach the end of the draft"
    );
}

#[rstest]
fn given_a_terminal_that_cannot_tell_control_j_apart_when_a_draft_opens_then_the_hint_names_meta_return()
 {
    let mut app = emacs_app();
    app.keys_capable = false;
    app.handle_key(key(KeyCode::Char('a')));
    let placed = app.draft_placed(78, 4).expect("no draft is placed");
    let line = &placed.lines[0];
    assert!(
        line.contains("M-⏎ newline"),
        "the hint still promises C-j:\n{line}"
    );
    assert!(
        !line.contains("C-j newline"),
        "the hint names a key the terminal folds:\n{line}"
    );
    assert!(
        app.draft_note().contains("C-j arrives as ⏎"),
        "the note does not say what arrives: {}",
        app.draft_note()
    );
}

#[rstest]
fn given_a_terminal_that_tells_control_j_apart_when_a_draft_opens_then_the_hint_names_it_and_nothing_is_reported()
 {
    let mut app = emacs_app();
    app.keys_capable = true;
    app.handle_key(key(KeyCode::Char('a')));
    let placed = app.draft_placed(78, 4).expect("no draft is placed");
    assert!(
        placed.lines[0].contains("C-j newline"),
        "the hint does not name C-j on a terminal that can send it:\n{}",
        placed.lines[0]
    );
    assert!(
        app.draft_note().is_empty(),
        "a reachable key was reported: {}",
        app.draft_note()
    );
}

#[test]
fn given_vim_keys_when_a_range_is_marked_then_the_screen_names_the_marked_letters() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('0')));
    app.handle_key(key(KeyCode::Char('v')));
    app.handle_key(key(KeyCode::Char('l')));

    let (at, row) = caret(&app, 60, 14).expect("a caret in the draft");
    let (_, marked) = cell_style(&app, 60, 14, (at - 1, row));
    assert!(
        marked.contains(ratatui::style::Modifier::REVERSED),
        "the marked letter is drawn like the words around it: {marked:?}"
    );
    // The caret stands on the cell after the mark and is drawn in reverse
    // itself -- that is the caret, not the mark. What must not be reversed is
    // the cell after it.
    let (_, next) = cell_style(&app, 60, 14, (at + 1, row));
    assert!(
        !next.contains(ratatui::style::Modifier::REVERSED),
        "the mark ran past the character it was moved to"
    );
}

/// The rows a mark is drawn on, as the surface's frame has them: the row the
/// caret is on and the rows above it, each one a line of the draft.
fn drawn_marked_rows(app: &App, width: u16, height: u16, rows: &[u16]) -> Vec<bool> {
    // The surface draws its own caret, and it is reversed too, so the caret's
    // own cell cannot be what a story about a mark reads as one.
    let caret = caret(app, width, height);
    rows.iter()
        .map(|row| {
            (0..width).any(|x| {
                caret != Some((x, *row))
                    && cell_style(app, width, height, (x, *row))
                        .1
                        .contains(ratatui::style::Modifier::REVERSED)
            })
        })
        .collect()
}

#[test]
fn given_vim_keys_when_two_lines_are_marked_then_the_screen_names_both_and_d_takes_them_whole() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('o')));
    typing(&mut app, "two");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('V')));
    app.handle_key(key(KeyCode::Char('k')));

    let (_, row) = caret(&app, 60, 14).expect("a caret in the draft");
    let marked = drawn_marked_rows(&app, 60, 14, &[row.saturating_sub(1), row]);
    assert_eq!(
        marked,
        vec![true, true],
        "the two marked lines are not drawn apart from the words around them:\n{}",
        screen(&app, 60, 14)
    );

    app.handle_key(key(KeyCode::Char('d')));
    assert_eq!(
        app.prompt_line(),
        "append at the root: ",
        "the marked lines were not taken whole"
    );
}

#[test]
fn given_vim_keys_when_a_line_is_copied_and_put_back_then_the_screen_shows_it_twice() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    // The caret at the end of the line is where a line put back inside the
    // line would show: the words would join instead of opening a line.
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('$')));
    app.handle_key(key(KeyCode::Char('y')));
    app.handle_key(key(KeyCode::Char('y')));
    let before = one_lines(&app);
    assert_eq!(before, 1, "the draft did not start with one line");

    app.handle_key(key(KeyCode::Char('p')));
    assert_eq!(
        one_lines(&app),
        2,
        "the copied line was not drawn on a line of its own:\n{}",
        screen(&app, 60, 14)
    );
}

/// How many rows of the draft say `one`.
fn one_lines(app: &App) -> usize {
    screen(app, 60, 14)
        .lines()
        .filter(|line| line.contains("one"))
        .count()
}

#[rstest]
fn given_emacs_keys_when_a_macro_is_recorded_and_played_then_the_screen_shows_the_words_twice() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys emacs").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    // C-x ( : begin.  ! : the key worth repeating.  C-x ) : end.
    for key in [
        with(KeyCode::Char('x'), KeyModifiers::CONTROL),
        key(KeyCode::Char('(')),
        key(KeyCode::Char('!')),
        with(KeyCode::Char('x'), KeyModifiers::CONTROL),
        key(KeyCode::Char(')')),
        with(KeyCode::Char('x'), KeyModifiers::CONTROL),
        key(KeyCode::Char('e')),
    ] {
        app.handle_key(key);
    }
    assert_eq!(
        text(&app),
        "one!!",
        "the draft did not show what the macro wrote: {}",
        screen(&app, 60, 14)
    );
}

#[rstest]
fn given_emacs_keys_when_a_second_kill_is_popped_then_the_screen_shows_the_older_one() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys emacs").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("one\ntwo");
    // C-k kills "two" from the second line, C-p moves up, C-k kills "one".
    // C-y puts the newest kill back and M-y walks to the one before it.
    for key in [
        with(KeyCode::Char('a'), KeyModifiers::CONTROL),
        with(KeyCode::Char('k'), KeyModifiers::CONTROL),
        with(KeyCode::Char('p'), KeyModifiers::CONTROL),
        with(KeyCode::Char('k'), KeyModifiers::CONTROL),
        with(KeyCode::Char('y'), KeyModifiers::CONTROL),
        with(KeyCode::Char('y'), KeyModifiers::ALT),
    ] {
        app.handle_key(key);
    }
    assert_eq!(
        text(&app),
        "two\n",
        "the screen did not put the older kill in place: {}",
        screen(&app, 60, 14)
    );
}

#[rstest]
fn given_emacs_keys_when_a_capital_is_asked_for_then_the_screen_shows_the_word_turned() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys emacs").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("one two");
    // C-a goes to the line's start, M-c capitalises the word there.
    app.handle_key(with(KeyCode::Char('a'), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('c'), KeyModifiers::ALT));
    assert_eq!(
        text(&app),
        "One two",
        "the screen did not show the word turned: {}",
        screen(&app, 60, 14)
    );
}

/// A directory with one path in it, under the machine's own scratch space.
fn room_with(names: &[&str]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pearl-completion-{}-{}",
        std::process::id(),
        names.len()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    for name in names {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    dir
}

/// Completion is the surface's: the draft is a buffer of words, and the tree a
/// word can name is the host's knowledge. The person sees which path was put
/// there and which word it replaced.
#[rstest]
fn given_a_draft_when_tab_is_pressed_after_a_prefix_then_the_screen_offers_the_path() {
    let dir = room_with(&["crates/main.rs"]);
    let mut app = App::new(Queue::new());
    app.workspace = dir.clone();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("look at crates/ma");

    app.handle_key(key(KeyCode::Tab));

    assert_eq!(
        text(&app),
        "look at crates/main.rs",
        "the word under the caret was not completed: {}",
        screen(&app, 60, 14)
    );
    let shown = screen(&app, 60, 14);
    assert!(
        shown.contains("path 1 of 1: crates/main.rs"),
        "the screen did not say what it offered: {shown}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A list read from a word belongs to that word. The next key that is not a
/// further press types over the candidate, and the list that was read from
/// what is no longer there must not answer for it.
#[rstest]
fn given_a_completion_that_is_open_when_a_letter_arrives_then_the_list_closes_and_the_word_is_kept()
{
    let dir = room_with(&["crates/main.rs", "crates/map.rs"]);
    let mut app = App::new(Queue::new());
    app.workspace = dir.clone();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("crates/ma");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(
        text(&app),
        "crates/main.rs",
        "the first press offered nothing"
    );

    app.handle_key(key(KeyCode::Char('x')));
    app.handle_key(key(KeyCode::Tab));

    assert_eq!(
        text(&app),
        "crates/main.rsx",
        "a stale list answered for a word it was not read from: {}",
        screen(&app, 60, 14)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn given_emacs_keys_when_a_query_is_typed_then_the_hint_shows_the_query() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two one");

    app.handle_key(with(KeyCode::Char('s'), KeyModifiers::CONTROL));

    typing(&mut app, "one");
    assert_eq!(
        app.draft_hint().as_deref(),
        Some("I-search: one [1/2]"),
        "the query is where the hand is looking"
    );
    assert_eq!(
        text(&app),
        "one two one",
        "the query never wrote to the draft"
    );
}

#[test]
fn given_an_emacs_query_when_it_is_confirmed_then_the_hint_is_ordinary_again() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two");
    app.handle_key(with(KeyCode::Char('s'), KeyModifiers::CONTROL));
    typing(&mut app, "two");
    assert!(
        app.draft_hint()
            .as_deref()
            .is_some_and(|h| h.starts_with("I-search"))
    );
    app.handle_key(key(KeyCode::Enter));
    assert!(
        !app.draft_hint()
            .as_deref()
            .is_some_and(|h| h.starts_with("I-search")),
        "a confirmed query is no longer a query"
    );
}

#[test]
fn given_vim_keys_when_a_query_is_typed_then_the_hint_shows_the_query() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('/')));
    typing(&mut app, "two");
    assert_eq!(
        app.draft_hint().as_deref(),
        Some("/two [1/1]"),
        "vim's query prompt is its own"
    );
    assert_eq!(text(&app), "one two", "the query never wrote to the draft");
}

#[test]
fn given_emacs_query_replace_when_both_halves_are_typed_then_the_hint_shows_both() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two");
    app.handle_key(with(KeyCode::Char('%'), KeyModifiers::ALT));
    typing(&mut app, "one/two");
    assert_eq!(
        app.draft_hint().as_deref(),
        Some("Query replace: one/two [1/1]"),
        "the host draws both halves of a query the editor owns"
    );
    assert_eq!(
        text(&app),
        "one two",
        "the substitution never wrote to the draft"
    );
}

#[test]
fn given_vim_substitution_when_both_halves_are_typed_then_the_hint_shows_both() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two");
    app.handle_key(key(KeyCode::Esc));
    typing(&mut app, ":s/one/two");
    assert_eq!(
        app.draft_hint().as_deref(),
        Some(":s/one/two [1/1]"),
        "vim draws its own command line"
    );
    assert_eq!(
        text(&app),
        "one two",
        "the substitution never wrote to the draft"
    );
}

#[test]
fn given_vim_block_mark_when_the_draft_is_placed_then_only_its_columns_are_marked() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("one\ntwo");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(with(KeyCode::Char('v'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('j')));
    app.handle_key(key(KeyCode::Char('l')));
    let placed = app.draft_placed(60, 4).expect("no draft is placed");
    assert_eq!(placed.marked.len(), 2, "the block marks two rows");
    for (row, from, to) in &placed.marked {
        assert!(*row < 2, "a row outside the block was marked");
        assert_eq!(to - from, 2, "the mark should cover the block's columns");
    }
}

#[test]
fn given_a_vim_pending_operator_when_the_hint_is_read_then_it_names_the_prefix() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('d')));
    assert_eq!(app.draft_hint().as_deref(), Some("d…"));
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char(':')));
    assert_eq!(app.draft_hint().as_deref(), Some(":"));
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.draft_hint().as_deref(), Some(":2"));
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(app.draft_hint().as_deref(), Some(":"));
}

#[test]
fn given_a_vim_search_when_the_draft_is_placed_then_every_match_is_found_and_a_bad_pattern_is_said()
{
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one two one");
    app.handle_key(key(KeyCode::Esc));
    for c in "/one".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    let placed = app.draft_placed(60, 4).expect("no draft is placed");
    assert_eq!(
        placed.found.len(),
        2,
        "both matches should be marked for the search"
    );
    app.handle_key(key(KeyCode::Esc));
    for c in "/\\v(".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    let hint = app.draft_hint().unwrap_or_default();
    assert!(
        hint.contains("open group") || hint.contains("unclosed"),
        "the bad pattern was not named: {hint}"
    );
}

#[test]
fn given_vim_normal_mode_when_tab_is_pressed_then_it_walks_the_jump_list_instead_of_completing() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("one\ntwo\nthree");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('G')));
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(with(KeyCode::Char('o'), KeyModifiers::CONTROL));
    let jumped = match &app.mode {
        pearl_tui::Mode::Input(input) => input.draft.caret(),
        other => panic!("no draft is open: {other:?}"),
    };
    assert!(jumped > 0, "C-o did not walk back to the later jump");
    app.handle_key(key(KeyCode::Tab));
    let back = match &app.mode {
        pearl_tui::Mode::Input(input) => input.draft.caret(),
        other => panic!("no draft is open: {other:?}"),
    };
    assert_eq!(
        back, 0,
        "Tab should be vim's C-i jump forward in Normal mode"
    );
    assert_eq!(text(&app), "one\ntwo\nthree");
}

#[test]
fn given_a_vim_visual_mark_when_escape_arrives_then_the_draft_stays_focused_and_normal() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('v')));
    app.handle_key(key(KeyCode::Esc));
    assert_eq!(app.vim.mode(), pearl_vim::Mode::Normal);
    assert!(
        matches!(&app.mode, pearl_tui::Mode::Input(input) if input.focused),
        "escape left the draft instead of only leaving visual mode"
    );
}

#[test]
fn given_emacs_when_a_chord_is_half_typed_then_the_hint_shows_it() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(with(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert_eq!(app.draft_hint().as_deref(), Some("C-x…"));
    app.handle_key(with(KeyCode::Char('g'), KeyModifiers::CONTROL));
    assert_eq!(text(&app), "");
}

#[test]
fn given_vim_visual_mode_when_the_hint_is_read_then_it_names_the_mode() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('v')));
    assert_eq!(app.draft_hint().as_deref(), Some("-- VISUAL --"));
}

#[test]
fn given_vim_recording_when_the_hint_is_read_then_it_names_the_register() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Char('q')));
    app.handle_key(key(KeyCode::Char('a')));
    assert_eq!(app.draft_hint().as_deref(), Some("recording @a"));
}

#[test]
fn given_an_emacs_mark_when_the_hint_is_read_then_it_says_mark_set() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(with(KeyCode::Char(' '), KeyModifiers::CONTROL));
    assert_eq!(app.draft_hint().as_deref(), Some("Mark set"));
}

#[test]
fn given_an_emacs_rectangle_prompt_when_it_is_typed_then_the_hint_shows_it() {
    let mut app = emacs_app();
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("one\ntwo");
    app.handle_key(with(KeyCode::Char(' '), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('p'), KeyModifiers::CONTROL));
    app.handle_key(with(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('r')));
    app.handle_key(key(KeyCode::Char('t')));
    assert_eq!(app.draft_hint().as_deref(), Some("String rectangle: "));
    app.handle_key(key(KeyCode::Char('x')));
    assert_eq!(app.draft_hint().as_deref(), Some("String rectangle: x"));
}

#[test]
fn given_vim_s_flags_when_the_query_is_drawn_then_the_flags_are_shown() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    app.handle_key(key(KeyCode::Char('a')));
    typing(&mut app, "one");
    app.handle_key(key(KeyCode::Esc));
    for c in ":s/one/two/ci".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    let hint = app.draft_hint().unwrap_or_default();
    assert!(hint.contains("/ci"), "the flags are not drawn: {hint}");
    assert!(
        hint.contains("[1/1]"),
        "the match count is not drawn: {hint}"
    );
}

#[test]
fn given_the_help_screen_when_it_is_read_then_it_carries_the_live_editor_keys() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    let groups = app.help_groups();
    let editor = groups
        .iter()
        .find(|(en, _, _)| *en == "editor")
        .expect("the help has no editor card");
    assert!(editor.2.iter().any(|row| row.keys == "i|a|I|A"));
}
