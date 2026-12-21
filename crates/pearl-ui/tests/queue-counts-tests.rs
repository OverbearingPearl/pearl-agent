//! Stories for the queue's header: where the eye is and what the list is
//! doing right now.

use pearl_core::{NodeState, Position, Queue, Request};
use pearl_ui::{App, screen};

fn header(app: &App) -> String {
    let frame = screen(app, 120, 20);
    frame
        .lines()
        .find(|line| line.contains("queue ") && line.contains(" of "))
        .unwrap_or_else(|| panic!("no queue header in:\n{frame}"))
        .to_string()
}

#[test]
fn a_still_list_says_nothing_about_work() {
    let queue = Queue::new();
    queue
        .place_held(Request::task("one"), Position::Last)
        .unwrap();
    queue
        .place_held(Request::task("two"), Position::Last)
        .unwrap();
    let app = App::new(queue);
    let header = header(&app);
    assert!(header.contains("queue 1-2 of 2"), "{header}");
    assert!(
        !header.contains("running") && !header.contains("waiting"),
        "{header}"
    );
}

#[test]
fn a_running_row_and_a_waiting_row_are_counted_beside_the_window() {
    let queue = Queue::new();
    let (running, _) = queue.append("running now");
    queue.start(running).unwrap();
    // An unheld queued row is one the runner will pick up: it is waiting for
    // the runner, not for the human.
    queue.append("waiting its turn");
    let app = App::new(queue);
    let header = header(&app);
    assert!(header.contains("1 running"), "{header}");
    assert!(header.contains("1 waiting"), "{header}");
}

#[test]
fn a_held_row_the_human_wrote_is_not_counted_as_waiting() {
    let queue = Queue::new();
    queue
        .place_held(Request::task("typed, not released"), Position::Last)
        .unwrap();
    let app = App::new(queue);
    let header = header(&app);
    assert!(!header.contains("waiting"), "{header}");
    assert!(!header.contains("running"), "{header}");
}

#[test]
fn a_running_row_off_the_visible_window_is_still_counted() {
    let queue = Queue::new();
    let (first, _) = queue.append("first, running");
    queue.start(first).unwrap();
    for i in 0..40 {
        queue.append(format!("row {i}"));
    }
    let app = App::new(queue);
    assert_eq!(app.queue.get(first).unwrap().state, NodeState::Running);
    let header = header(&app);
    assert!(header.contains("1 running"), "{header}");
}
