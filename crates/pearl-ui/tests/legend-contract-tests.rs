//! The row is a keyboard: a key is printed on it only where pressing it would
//! be taken. These stories are the contract for the keys whose permission is
//! decided by more than the focused row's state -- the new-topic key, the
//! and the way out. A row that offers a key the surface would
//! refuse is a row that lies, and one that hides a key the surface would take
//! is a row that makes the hand guess.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_ui::{App, key};
use rstest::rstest;

fn legend(app: &App) -> String {
    app.key_items().join("  ")
}
#[rstest]
fn given_a_running_task_in_the_hand_when_the_row_is_read_then_it_hides_a_topic() {
    // A running row keeps running while it is carried, and `promote` refuses
    // work in flight. The hand's keyboard used to say `A topic` anyway.
    let queue = Queue::new();
    let (id, _) = queue.append("a task");
    queue.start(id).unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(id).unwrap();
    app.handle_key(key(KeyCode::Char('t')));

    assert!(
        !legend(&app).contains("A topic"),
        "a running row in the hand was offered a key that refuses it: {}",
        legend(&app)
    );
}

#[rstest]
fn given_an_awaiting_task_in_the_hand_when_the_row_is_read_then_it_hides_a_topic() {
    let queue = Queue::new();
    let (id, _) = queue.append("a task");
    queue.start(id).unwrap();
    let _ = queue.ask(id, "which file?");
    let mut app = App::new(queue);
    app.queue.focus_on(id).unwrap();
    app.handle_key(key(KeyCode::Char('t')));

    assert!(
        !legend(&app).contains("A topic"),
        "an awaiting row in the hand was offered a key that refuses it: {}",
        legend(&app)
    );
}
#[rstest]
fn given_nothing_running_when_q_is_pressed_then_it_quits() {
    let queue = Queue::new();
    queue.append("a task");
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('q')));

    assert!(app.quit, "the way out was refused with nothing running");
}

#[rstest]
fn given_a_task_under_the_cursor_when_the_row_is_read_then_no_removed_key_is_offered() {
    let queue = Queue::new();
    queue.append("a task");
    let app = App::new(queue);
    let row = legend(&app);

    for gone in ["A topic", "t take", "put back", "⏎ in", "u out", "z undo"] {
        assert!(
            !row.contains(gone),
            "the row still offers the removed key `{gone}`: {row}"
        );
    }
}

// --- q: quit -------------------------------------------------------------
