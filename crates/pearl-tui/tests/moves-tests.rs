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

