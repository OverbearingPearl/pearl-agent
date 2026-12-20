//! Stories for the moves on the screen: the model writes them at the end of its
//! answer, the report draws each one on its key, and the human presses that key
//! to have the sentence in the line they send from.
//!
//! The offer is not a send. A key that sent would take the one decision the
//! human asked to keep -- send, edit, or drop -- so what these stories check is
//! that the sentence lands in the draft and nowhere else.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{App, InputKind, Mode, Panes, report_lines, screen};
use rstest::rstest;

fn alt(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn enter() -> KeyEvent {
    KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)
}

fn escape() -> KeyEvent {
    KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)
}

/// The kinds the stories give the moves they offer, in the order they are
/// written: one of each, so a story that draws three moves draws all three
/// columns.
const KINDS: [&str; 3] = ["fix", "check", "read"];

/// An answer as the model writes it: the words a human reads, then the block --
/// which opens with the gap it is filling, because a block that names no gap
/// is no offer and no key takes it.
fn answer(said: &str, moves: &[&str]) -> String {
    if moves.is_empty() {
        // A finished row names no moves and writes no block at all.
        return format!("{said}\n");
    }
    let mut text = format!("{said}\n\n```next\nleft: the rest of the message is unwritten\n");
    for (i, mv) in moves.iter().enumerate() {
        text.push_str(&format!("{}. {}: {mv}\n", i + 1, KINDS[i % KINDS.len()]));
    }
    text.push_str("```\n");
    text
}

/// A queue holding one finished task whose answer ended with `moves`.
fn finished(said: &str, moves: &[&str]) -> App {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    queue.complete(id, answer(said, moves)).unwrap();
    App::new(queue)
}

/// The line the human would send from, if one is open: its kind, its words, and
/// whether the caret is in it.
fn draft(app: &App) -> Option<(InputKind, String, bool)> {
    match &app.mode {
        Mode::Input(input) => Some((
            input.kind.clone(),
            input.draft.text().to_string(),
            input.focused,
        )),
        Mode::Normal => None,
    }
}

#[rstest]
fn given_an_answer_that_offered_three_moves_and_no_line_open_when_the_human_presses_m_2_then_the_second_move_is_the_line_waiting_to_be_sent()
 {
    let mut app = finished(
        "the loop ran once",
        &["apply the fix", "run the tests", "show the diff"],
    );
    app.handle_key(alt('2'));
    let (kind, text, focused) = draft(&app).expect("M-2 opened no line");
    assert_eq!(kind, InputKind::Append);
    assert_eq!(text, "run the tests");
    assert!(focused, "the move arrived with the keys somewhere else");
}

#[rstest]
fn given_a_move_taken_into_the_line_when_the_human_presses_enter_then_the_move_is_the_next_request()
{
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    let before = app.queue.len();
    app.handle_key(alt('1'));
    app.handle_key(enter());
    assert_eq!(app.queue.len(), before + 1, "the move was not sent");
}

#[rstest]
fn given_a_move_taken_into_the_line_when_the_human_presses_escape_twice_then_the_line_is_dropped_and_nothing_is_sent()
 {
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    let before = app.queue.len();
    app.handle_key(alt('1'));
    // One `Esc` gives the keys back to the work and keeps the line: a draft is
    // put down far more often than it is thrown away, and dropping it by
    // accident costs the human the words they had written.
    app.handle_key(escape());
    assert!(
        draft(&app).is_some_and(|(_, _, focused)| !focused),
        "the first Esc threw the line away"
    );
    app.handle_key(escape());
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(app.queue.len(), before, "dropping the line sent it");
}

#[rstest]
fn given_words_already_in_the_line_when_the_human_presses_m_1_then_the_move_follows_them_on_a_line_of_its_own()
 {
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    app.handle_key(key('a'));
    for c in "the parser".chars() {
        app.handle_key(key(c));
    }
    app.handle_key(alt('1'));
    let (_, text, _) = draft(&app).expect("M-1 closed the line");
    // Two sentences joined by a space become one request, and the human
    // would be sending both.
    assert_eq!(text, "the parser\napply the fix");
}

#[rstest]
fn given_an_answer_that_ended_without_moves_when_the_human_presses_m_1_then_no_line_opens_and_the_surface_says_why()
 {
    let mut app = finished("nothing left to do", &[]);
    app.handle_key(alt('1'));
    assert_eq!(app.mode, Mode::Normal);
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("without naming any moves")),
        "the key pressed in silence: notice was {:?}",
        app.notice
    );
}

#[rstest]
fn given_an_answer_that_offered_two_moves_when_the_human_presses_m_3_then_the_surface_says_how_many_there_were()
 {
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    app.handle_key(alt('3'));
    assert_eq!(app.mode, Mode::Normal);
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains('2') && said.contains("Alt-2")),
        "the refusal did not count the moves: notice was {:?}",
        app.notice
    );
}

#[rstest]
fn given_the_queue_in_one_pane_when_the_human_presses_m_1_then_the_panes_are_left_where_they_were()
{
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    app.handle_key(key('1'));
    assert_eq!(app.panes, Panes::Queue);
    app.handle_key(alt('1'));
    assert_eq!(
        app.panes,
        Panes::Queue,
        "M-1 chose a pane instead of a move"
    );
}

#[rstest]
fn given_a_line_open_for_a_knob_rather_than_for_the_model_when_the_human_presses_m_1_then_the_knob_is_left_as_it_was_and_the_surface_says_why()
 {
    let mut app = finished("the loop ran once", &["apply the fix"]);
    app.handle_key(key(':'));
    app.handle_key(alt('1'));
    let (_, text, _) = draft(&app).expect("the knob's line closed");
    assert_eq!(text, "", "a request was pasted into a knob");
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("not the model")),
        "the refusal said nothing: notice was {:?}",
        app.notice
    );
}

#[rstest]
fn given_an_answer_that_ended_with_three_moves_when_the_report_is_drawn_then_the_block_is_gone_and_each_move_wears_its_key()
 {
    let app = finished(
        "the loop ran once",
        &["apply the fix", "run the tests", "show the diff"],
    );
    let drawn = screen(&app, 60, 40);
    assert!(drawn.contains("the loop ran once"));
    assert!(
        !drawn.contains("```next"),
        "the block was drawn as words:\n{drawn}"
    );
    for (n, mv) in ["apply the fix", "run the tests", "show the diff"]
        .iter()
        .enumerate()
    {
        assert!(drawn.contains(mv), "move {mv} was not offered:\n{drawn}");
        assert!(
            drawn.contains(&format!("Alt-{}", n + 1)),
            "move {mv} was offered with no key:\n{drawn}"
        );
    }
}

#[rstest]
fn given_a_task_still_running_when_the_report_is_drawn_then_no_move_is_offered_because_there_is_no_answer_yet()
 {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    let app = App::new(queue);
    let lines = report_lines(&app, 60);
    let said: Vec<String> = lines.iter().map(|line| format!("{line}")).collect();
    assert!(
        !said.iter().any(|line| line.contains("Alt-1")),
        "a running task offered moves: {said:?}"
    );
}

#[rstest]
fn given_a_move_too_long_for_the_pane_when_the_report_is_drawn_then_it_wraps_under_itself_rather_than_under_the_key()
 {
    let long = "read the three files the parser touches and say which one owns the loop";
    let app = finished("the loop ran once", &[long]);
    let drawn = screen(&app, 40, 40);
    let lines: Vec<&str> = drawn.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.contains("Alt-1"))
        .expect("no move on the screen");
    let next = lines[at + 1];
    // As deep as the key is wide, and no deeper: a second line at the
    // margin would read as a second move.
    let hang = lines[at]
        .find("read")
        .expect("the move's words left the screen");
    assert!(
        next.starts_with(&" ".repeat(hang)) && !next.starts_with(&" ".repeat(hang + 1)),
        "the continuation did not hang under the key: {:?}",
        &lines[at..at + 2]
    );
}

#[rstest]
fn given_an_answer_with_a_move_when_the_report_is_drawn_then_the_move_is_chrome_not_words_of_the_answer()
 {
    let app = finished("the loop ran once", &["apply the fix"]);
    let lines = report_lines(&app, 60);
    let line = lines
        .iter()
        .find(|line| format!("{line}").contains("Alt-1"))
        .expect("no move on the screen");
    assert_eq!(
        line.style.add_modifier,
        ratatui::style::Modifier::DIM,
        "the moves were drawn as loud as the answer"
    );
}

#[rstest]
fn given_an_answer_with_moves_when_the_task_is_copied_then_the_block_is_not_in_the_document() {
    // What leaves this program goes somewhere with no keys to press: three
    // lines in a fence would be read there as the model's own words.
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    app.handle_key(key('y'));
    let doc = app.pending_copy.clone().expect("nothing was copied");
    assert!(
        doc.contains("the loop ran once"),
        "the answer left the copy: {doc:?}"
    );
    assert!(
        !doc.contains("apply the fix"),
        "the moves left in the copy: {doc:?}"
    );
    assert!(
        !doc.contains("```next"),
        "the block left in the copy: {doc:?}"
    );
}

#[rstest]
#[case::plain("plain", "Alt-")]
#[case::vim("vim", "M-")]
#[case::emacs("emacs", "M-")]
fn given_a_style_when_the_report_is_drawn_then_the_key_is_spelled_the_way_that_style_writes_meta(
    #[case] style: &str,
    #[case] prefix: &str,
) {
    // One key, two spellings: vim and emacs hands read `M-`, a plain keyboard
    // says `Alt`. What is pressed is the same code either way, so this is the
    // drawing's business and not the binding's.
    let app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    app.settings.apply(&format!("keys {style}")).unwrap();
    let drawn = screen(&app, 60, 40);
    assert!(
        drawn.contains(&format!("{prefix}1 fix    apply the fix")),
        "{style} spelled the key another way:\n{drawn}"
    );
}

#[rstest]
#[case::plain("plain")]
#[case::vim("vim")]
#[case::emacs("emacs")]
fn given_a_style_when_the_human_presses_alt_2_then_the_move_lands_whatever_the_spelling(
    #[case] style: &str,
) {
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    app.settings.apply(&format!("keys {style}")).unwrap();
    app.handle_key(alt('2'));
    let (_, text, _) = draft(&app).unwrap_or_else(|| panic!("{style}: Alt-2 opened no line"));
    assert_eq!(
        text, "run the tests",
        "{style} read Alt-2 as something else"
    );
}

#[rstest]
fn given_the_keys_drawn_one_way_when_the_style_changes_then_the_pane_redraws_them_the_new_way() {
    // The report's rows are laid out once and kept until something they were
    // made of moves. The spelling of the key is one of those things: an emacs
    // hand that chose its editor would otherwise keep reading `Alt-1`.
    let app = finished("the loop ran once", &["apply the fix"]);
    let before = screen(&app, 60, 40);
    assert!(
        before.contains("Alt-1"),
        "the plain hand did not see Alt-1:\n{before}"
    );
    app.settings.apply("keys emacs").unwrap();
    let after = screen(&app, 60, 40);
    assert!(
        after.contains("M-1 fix    apply the fix"),
        "the emacs hand kept the old spelling:\n{after}"
    );
    assert!(
        !after.contains("Alt-1"),
        "both spellings on one screen:\n{after}"
    );
}

#[rstest]
fn given_a_task_with_no_answer_yet_when_m1_is_pressed_then_the_notice_says_that_rather_than_nothing()
 {
    // A running row and an answer that offered nothing are two different
    // silences, and the one thing a refusal must not do is leave the human
    // guessing which one they are in.
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    let mut app = App::new(queue);
    app.handle_key(alt('1'));
    assert_eq!(app.mode, Mode::Normal);
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("no answer yet")),
        "the key pressed into a silence: notice was {:?}",
        app.notice
    );
}

#[rstest]
fn given_a_move_taken_into_an_empty_line_when_the_human_types_then_the_words_come_after_it() {
    // The sentence is the thing about to be sent, not a prefix to write first:
    // a hand that adds a clause to it should find the caret at its end.
    let mut app = finished("the loop ran once", &["apply the fix"]);
    app.handle_key(alt('1'));
    app.handle_key(key(' '));
    for c in "and rerun".chars() {
        app.handle_key(key(c));
    }
    let (_, text, _) = draft(&app).expect("the line closed");
    assert_eq!(text, "apply the fix and rerun");
}

#[rstest]
fn given_a_draft_left_for_the_work_when_m1_is_pressed_then_the_move_is_added_and_the_keys_stay_with_the_work()
 {
    // Tab gives the keys back to the queue on purpose; a move taken while
    // reading is no cue to take them away again.
    let mut app = finished("the loop ran once", &["apply the fix", "run the tests"]);
    app.handle_key(alt('1'));
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    let (_, text, focused) = draft(&app).expect("Tab dropped the line");
    assert!(
        !focused && text == "apply the fix",
        "the draft was {text:?}, focused {focused}"
    );
    app.handle_key(alt('2'));
    let (_, text, focused) = draft(&app).expect("M-2 closed the line");
    assert_eq!(text, "apply the fix\nrun the tests");
    assert!(!focused, "the keys were taken back to the draft");
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("Tab back to it")),
        "the human was not told where the line went: {:?}",
        app.notice
    );
}
