//! Stories for where the cursor stands after `c` drops a settled row.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeId, Queue};
use pearl_ui::App;
use rstest::rstest;

fn done(queue: &Queue, title: &str) -> NodeId {
    let (id, _) = queue.append(title);
    queue.start(id).unwrap();
    queue.complete(id, "done").unwrap();
    id
}

fn press(app: &mut App, c: char) {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
}

#[rstest]
fn given_three_settled_rows_and_the_middle_focused_when_it_is_dropped_then_the_cursor_takes_the_next_row()
 {
    let queue = Queue::new();
    let first = done(&queue, "first");
    let middle = done(&queue, "middle");
    let last = done(&queue, "last");
    queue.focus_on(middle).unwrap();
    let mut app = App::new(queue);
    press(&mut app, 'c');
    assert_eq!(app.queue.focus(), Some(last));
    assert!(app.queue.shows(first));
    assert!(!app.queue.shows(middle));
}

#[rstest]
fn given_three_settled_rows_and_the_last_focused_when_it_is_dropped_then_the_cursor_takes_the_row_above()
 {
    let queue = Queue::new();
    let first = done(&queue, "first");
    let middle = done(&queue, "middle");
    let last = done(&queue, "last");
    queue.focus_on(last).unwrap();
    let mut app = App::new(queue);
    press(&mut app, 'c');
    assert_eq!(app.queue.focus(), Some(middle));
    assert!(app.queue.shows(first));
}

#[rstest]
fn given_three_settled_rows_and_the_first_focused_when_it_is_dropped_then_the_cursor_takes_the_next_row()
 {
    let queue = Queue::new();
    let first = done(&queue, "first");
    let middle = done(&queue, "middle");
    let last = done(&queue, "last");
    queue.focus_on(first).unwrap();
    let mut app = App::new(queue);
    press(&mut app, 'c');
    assert_eq!(app.queue.focus(), Some(middle));
    assert!(!app.queue.shows(first));
    assert!(app.queue.shows(last));
}

#[rstest]
fn given_one_settled_row_when_it_is_dropped_then_the_list_is_empty_and_nothing_is_focused() {
    let queue = Queue::new();
    let only = done(&queue, "only");
    queue.focus_on(only).unwrap();
    let mut app = App::new(queue);
    press(&mut app, 'c');
    assert_eq!(app.queue.focus(), None);
    assert_eq!(app.queue.view_len(), 0);
}

#[rstest]
fn given_a_finished_row_below_the_cursor_when_it_is_dropped_then_the_cursor_does_not_move() {
    let queue = Queue::new();
    let top = done(&queue, "top");
    let below = done(&queue, "below");
    queue.focus_on(top).unwrap();
    queue.withdraw(below).unwrap();
    assert_eq!(queue.focus(), Some(top));
    assert!(!queue.shows(below));
    assert!(queue.shows(top));
}
