//! The row is a keyboard: a key is printed on it only where pressing it would
//! be taken. These stories are the contract for the keys whose permission is
//! decided by more than the focused row's state -- the new-topic key, the
//! worktree pair and the way out. A row that offers a key the surface would
//! refuse is a row that lies, and one that hides a key the surface would take
//! is a row that makes the hand guess.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_tui::{App, key};
use rstest::rstest;

fn legend(app: &App) -> String {
    app.key_items().join("  ")
}

// --- A: make a topic ------------------------------------------------------

#[rstest]
fn given_a_root_task_under_the_cursor_when_the_row_is_read_then_it_offers_a_topic() {
    let queue = Queue::new();
    queue.append("a task");
    let app = App::new(queue);

    assert!(
        legend(&app).contains("A topic"),
        "a root task was not offered the key that makes a topic: {}",
        legend(&app)
    );
}

#[rstest]
fn given_the_cursor_inside_a_topic_when_the_row_is_read_then_it_hides_a_topic() {
    // `A` makes a root, and a row already under a topic is not a place for
    // one: the key would answer "a topic is a root: t lifts this row out".
    // The row must not print a key it would turn down.
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    let (part, _) = queue.add_child(topic, "the lexer").unwrap();
    queue.narrow(topic).unwrap();
    queue.focus_on(part).unwrap();
    let app = App::new(queue);

    assert!(
        !legend(&app).contains("A topic"),
        "a topic part was offered a key that only makes roots: {}",
        legend(&app)
    );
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
fn given_a_queued_task_in_the_hand_when_the_row_is_read_then_it_offers_a_topic() {
    let queue = Queue::new();
    let (id, _) = queue.append("a task");
    let mut app = App::new(queue);
    app.queue.focus_on(id).unwrap();
    app.handle_key(key(KeyCode::Char('t')));

    assert!(
        legend(&app).contains("A topic"),
        "a row that can become a topic lost the key: {}",
        legend(&app)
    );
}

// --- q: quit -------------------------------------------------------------

#[rstest]
fn given_a_topic_part_running_under_a_scrolled_topic_when_the_row_is_read_then_it_hides_quit() {
    // The view unfolds a topic and all its parts depth first, so a part out of
    // the visible window still counts. This pins that down: the way out must
    // not disappear or appear with the scroll position. The row and the key
    // both read the same count, so they cannot disagree about `q`.
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    let (part, _) = queue.add_child(topic, "the lexer").unwrap();
    queue.start(part).unwrap();
    queue.focus_on(topic).unwrap();
    let app = App::new(queue);

    assert!(
        !legend(&app).contains("q quit"),
        "a running part out of view was not counted: {}",
        legend(&app)
    );
}

#[rstest]
fn given_a_topic_part_running_under_a_scrolled_topic_when_q_is_pressed_then_it_refuses() {
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    let (part, _) = queue.add_child(topic, "the lexer").unwrap();
    queue.start(part).unwrap();
    queue.focus_on(topic).unwrap();
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('q')));

    assert!(
        !app.quit,
        "quit walked over a running part that was out of view"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("still running")),
        "the refusal did not say why: {:?}",
        app.notice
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
