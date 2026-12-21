//! Stories for the interactive surface. Each drives the pure key handler with
//! synthetic keys and asserts on the queue, the mode, or the hand. The story is
//! the specification: it has to fail without the feature it names.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeState, Queue};
use pearl_tui::{App, Mode, key};
use rstest::{fixture, rstest};

/// Given a surface over an empty queue.
#[fixture]
fn surface() -> App {
    App::new(Queue::new())
}

/// Given a surface with one queued task focused.
#[fixture]
fn one_queued() -> App {
    let q = Queue::new();
    q.append("write the parser");
    App::new(q)
}

#[rstest]
fn given_a_task_waiting_on_a_question_when_the_row_is_read_then_the_question_is_on_it(
    one_queued: App,
) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.queue.ask(id, "which crate?").unwrap();

    let row = pearl_tui::screen(&one_queued, 120, 20);

    assert!(row.contains("? which crate?"), "{row}");
}

#[rstest]
fn given_a_task_that_stops_to_ask_when_the_surface_takes_its_turn_then_the_row_is_named_without_taking_the_line()
 {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let _ = q.ask(id, "which file?");
    let mut app = App::new(q);

    app.offer_question();

    // News, not a modal: the question never takes the cursor or the line.
    assert!(!app.is_prompting(), "the line was taken from the human");
    assert!(matches!(app.mode, Mode::Normal));
    let said = app.notice.clone().unwrap_or_default();
    assert!(said.contains("write the parser"), "{said}");
    assert!(said.contains("which file?"), "{said}");
    assert!(said.contains("s answers"), "{said}");
}

#[rstest]
fn given_a_question_on_another_row_when_offered_then_the_cursor_stays_where_the_human_left_it() {
    let q = Queue::new();
    let (first, _) = q.append("write the parser");
    let (second, _) = q.append("write the printer");
    q.start(first).unwrap();
    let _ = q.ask(first, "which file?");
    q.focus_on(second).unwrap();
    let mut app = App::new(q);
    let before = app.queue.focus();

    app.offer_question();

    assert_eq!(
        app.queue.focus(),
        before,
        "a question on another row pulled the cursor to it"
    );
    assert!(matches!(app.mode, Mode::Normal));
    let said = app.notice.clone().unwrap_or_default();
    assert!(said.contains("which file?"), "{said}");
}
